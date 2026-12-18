//! Background networking for the Rune client.
//!
//! The UI client talks **only** to the Hippocompass server (Basic auth with the
//! local password): graph/history/chat/SSE, undo, and voice transcription. The
//! Hippocompass server talks to OpenCode, Voxtype, and other services.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

use hippocompass_core::{
    ChatEvent, ChatHistoryMessage, GraphResponse, TranscriptResponse, UndoRequest,
};
use hippocompass_services::{DEFAULT_SERVER_URL, ENV_SERVER_URL};
use rune::Waker;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use uuid::Uuid;

const USERNAME: &str = "hippocompass";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicState {
    Idle,
    Recording,
    Transcribing,
}

pub enum UiCommand {
    SendChat(String),
    Undo {
        kind: String,
        id: i64,
    },
    ToggleMic,
    FetchGraph,
    /// Internal: the background upload finished; reset the mic state.
    MicUploadFinished,
}

pub enum ServerMsg {
    Graph(GraphResponse),
    History(Vec<ChatHistoryMessage>),
    ChatEvent(ChatEvent),
    ChatError(String),
    UndoDone {
        kind: String,
        id: i64,
    },
    UndoError {
        kind: String,
        id: i64,
        message: String,
    },
    MicState(MicState),
    Transcript(String),
    MicError(String),
}

pub fn channels() -> (
    UnboundedSender<UiCommand>,
    UnboundedReceiver<UiCommand>,
    Sender<ServerMsg>,
    Receiver<ServerMsg>,
) {
    let (cmd_tx, cmd_rx) = unbounded_channel();
    let (msg_tx, msg_rx) = std::sync::mpsc::channel();
    (cmd_tx, cmd_rx, msg_tx, msg_rx)
}

/// Spawn the background runtime thread. It wakes the UI through `wake` whenever
/// a [`ServerMsg`] is queued.
pub fn spawn_runtime(
    cmd_rx: UnboundedReceiver<UiCommand>,
    cmd_tx: UnboundedSender<UiCommand>,
    msg_tx: Sender<ServerMsg>,
    wake: Waker,
) {
    let _ = std::thread::Builder::new()
        .name("hippocompass-net".to_owned())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("create tokio runtime");
            runtime.block_on(run(cmd_rx, cmd_tx, msg_tx, wake));
        });
}

fn emit(tx: &Sender<ServerMsg>, wake: &Waker, msg: ServerMsg) {
    let _ = tx.send(msg);
    wake();
}

fn server_url() -> String {
    std::env::var(ENV_SERVER_URL)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_SERVER_URL.to_owned())
        .trim_end_matches('/')
        .to_owned()
}

fn data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("HIPPOCOMPASS_DATA_DIR")
        && !dir.trim().is_empty()
    {
        return PathBuf::from(dir);
    }
    if let Ok(dir) = std::env::var("XDG_DATA_HOME")
        && !dir.trim().is_empty()
    {
        return PathBuf::from(dir).join("hippocompass");
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_owned());
    PathBuf::from(home).join(".local/share/hippocompass")
}

fn load_password() -> String {
    if let Ok(password) = std::env::var("HIPPOCOMPASS_PASSWORD")
        && !password.is_empty()
    {
        return password;
    }
    std::fs::read_to_string(data_dir().join("password"))
        .map(|value| value.trim().to_owned())
        .unwrap_or_default()
}

async fn run(
    mut cmd_rx: UnboundedReceiver<UiCommand>,
    cmd_tx: UnboundedSender<UiCommand>,
    msg_tx: Sender<ServerMsg>,
    wake: Waker,
) {
    let base = server_url();
    let password = load_password();
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .expect("HTTP client");

    // Initial data.
    spawn_fetch_graph(
        http.clone(),
        base.clone(),
        password.clone(),
        msg_tx.clone(),
        wake.clone(),
    );
    spawn_fetch_history(
        http.clone(),
        base.clone(),
        password.clone(),
        msg_tx.clone(),
        wake.clone(),
    );

    // Live chat events from the Hippocompass chat proxy.
    {
        let http = http.clone();
        let base = base.clone();
        let password = password.clone();
        let msg_tx = msg_tx.clone();
        let wake = wake.clone();
        tokio::spawn(async move {
            chat_sse_loop(http, base, password, msg_tx, wake).await;
        });
    }

    let mut mic = MicState::Idle;
    let mut recorder: Option<(Child, PathBuf)> = None;

    while let Some(command) = cmd_rx.recv().await {
        match command {
            UiCommand::FetchGraph => {
                spawn_fetch_graph(
                    http.clone(),
                    base.clone(),
                    password.clone(),
                    msg_tx.clone(),
                    wake.clone(),
                );
            }
            UiCommand::SendChat(text) => {
                let http = http.clone();
                let base = base.clone();
                let password = password.clone();
                let msg_tx = msg_tx.clone();
                let wake = wake.clone();
                tokio::spawn(async move {
                    let response = http
                        .post(format!("{base}/api/chat"))
                        .basic_auth(USERNAME, Some(&password))
                        .json(&serde_json::json!({ "text": text }))
                        .send()
                        .await;
                    match response {
                        Ok(resp) if resp.status().is_success() => {}
                        Ok(resp) => {
                            let status = resp.status();
                            let body = resp.text().await.unwrap_or_default();
                            emit(
                                &msg_tx,
                                &wake,
                                ServerMsg::ChatError(format!(
                                    "Hippocompass chat failed ({status}): {}",
                                    compact_body(&body)
                                )),
                            );
                        }
                        Err(error) => emit(
                            &msg_tx,
                            &wake,
                            ServerMsg::ChatError(format!(
                                "Could not reach Hippocompass server: {error}"
                            )),
                        ),
                    }
                });
            }
            UiCommand::Undo { kind, id } => {
                let http = http.clone();
                let base = base.clone();
                let password = password.clone();
                let msg_tx = msg_tx.clone();
                let wake = wake.clone();
                tokio::spawn(async move {
                    let response = http
                        .post(format!("{base}/api/undo"))
                        .basic_auth(USERNAME, Some(&password))
                        .json(&UndoRequest {
                            kind: kind.clone(),
                            id,
                        })
                        .send()
                        .await;
                    match response {
                        Ok(resp) if resp.status().is_success() => {
                            emit(&msg_tx, &wake, ServerMsg::UndoDone { kind, id });
                            fetch_graph(&http, &base, &password, &msg_tx, &wake).await;
                        }
                        Ok(resp) => {
                            let status = resp.status();
                            let body = resp.text().await.unwrap_or_default();
                            emit(
                                &msg_tx,
                                &wake,
                                ServerMsg::UndoError {
                                    kind,
                                    id,
                                    message: format!(
                                        "Undo failed ({status}): {}",
                                        compact_body(&body)
                                    ),
                                },
                            );
                        }
                        Err(error) => emit(
                            &msg_tx,
                            &wake,
                            ServerMsg::UndoError {
                                kind,
                                id,
                                message: format!("Undo failed: {error}"),
                            },
                        ),
                    }
                });
            }
            UiCommand::ToggleMic => match mic {
                MicState::Idle => match start_recording() {
                    Ok((child, path)) => {
                        recorder = Some((child, path));
                        mic = MicState::Recording;
                        emit(&msg_tx, &wake, ServerMsg::MicState(mic));
                    }
                    Err(error) => {
                        emit(
                            &msg_tx,
                            &wake,
                            ServerMsg::MicError(format!(
                                "Could not start recording with pw-record: {error}"
                            )),
                        );
                    }
                },
                MicState::Recording => {
                    let Some((mut child, path)) = recorder.take() else {
                        mic = MicState::Idle;
                        emit(&msg_tx, &wake, ServerMsg::MicState(mic));
                        continue;
                    };
                    let _ = child.kill();
                    let _ = child.wait();
                    mic = MicState::Transcribing;
                    emit(&msg_tx, &wake, ServerMsg::MicState(mic));
                    let http = http.clone();
                    let base = base.clone();
                    let password = password.clone();
                    let msg_tx = msg_tx.clone();
                    let wake = wake.clone();
                    let cmd_tx = cmd_tx.clone();
                    tokio::spawn(async move {
                        match upload_recording(&http, &base, &password, &path).await {
                            Ok(text) => emit(&msg_tx, &wake, ServerMsg::Transcript(text)),
                            Err(error) => emit(&msg_tx, &wake, ServerMsg::MicError(error)),
                        }
                        let _ = std::fs::remove_file(&path);
                        let _ = cmd_tx.send(UiCommand::MicUploadFinished);
                    });
                }
                MicState::Transcribing => {
                    // Wait for the current transcription to finish.
                }
            },
            UiCommand::MicUploadFinished => {
                mic = MicState::Idle;
                emit(&msg_tx, &wake, ServerMsg::MicState(mic));
            }
        }
    }
}

fn spawn_fetch_graph(
    http: reqwest::Client,
    base: String,
    password: String,
    msg_tx: Sender<ServerMsg>,
    wake: Waker,
) {
    tokio::spawn(async move {
        fetch_graph(&http, &base, &password, &msg_tx, &wake).await;
    });
}

async fn fetch_graph(
    http: &reqwest::Client,
    base: &str,
    password: &str,
    msg_tx: &Sender<ServerMsg>,
    wake: &Waker,
) {
    let response = http
        .get(format!("{base}/api/graph"))
        .basic_auth(USERNAME, Some(password))
        .send()
        .await;
    match response {
        Ok(resp) if resp.status().is_success() => match resp.json::<GraphResponse>().await {
            Ok(graph) => emit(msg_tx, wake, ServerMsg::Graph(graph)),
            Err(error) => emit(
                msg_tx,
                wake,
                ServerMsg::ChatError(format!("Invalid graph response: {error}")),
            ),
        },
        Ok(resp) => emit(
            msg_tx,
            wake,
            ServerMsg::ChatError(format!("Graph request failed ({})", resp.status())),
        ),
        Err(error) => emit(
            msg_tx,
            wake,
            ServerMsg::ChatError(format!("Could not reach Hippocompass server: {error}")),
        ),
    }
}

fn spawn_fetch_history(
    http: reqwest::Client,
    base: String,
    password: String,
    msg_tx: Sender<ServerMsg>,
    wake: Waker,
) {
    tokio::spawn(async move {
        let response = http
            .get(format!("{base}/api/chat/history"))
            .basic_auth(USERNAME, Some(&password))
            .send()
            .await;
        match response {
            Ok(resp) if resp.status().is_success() => {
                match resp.json::<Vec<ChatHistoryMessage>>().await {
                    Ok(history) => emit(&msg_tx, &wake, ServerMsg::History(history)),
                    Err(error) => emit(
                        &msg_tx,
                        &wake,
                        ServerMsg::ChatError(format!("Invalid chat history: {error}")),
                    ),
                }
            }
            Ok(resp) => emit(
                &msg_tx,
                &wake,
                ServerMsg::ChatError(format!("Chat history failed ({})", resp.status())),
            ),
            Err(error) => emit(
                &msg_tx,
                &wake,
                ServerMsg::ChatError(format!("Could not reach Hippocompass server: {error}")),
            ),
        }
    });
}

async fn chat_sse_loop(
    http: reqwest::Client,
    base: String,
    password: String,
    msg_tx: Sender<ServerMsg>,
    wake: Waker,
) {
    loop {
        let _ = stream_chat_sse(&http, &base, &password, &msg_tx, &wake).await;
        tokio::time::sleep(Duration::from_millis(700)).await;
    }
}

async fn stream_chat_sse(
    http: &reqwest::Client,
    base: &str,
    password: &str,
    msg_tx: &Sender<ServerMsg>,
    wake: &Waker,
) -> Result<(), String> {
    let mut response = http
        .get(format!("{base}/api/chat/events"))
        .basic_auth(USERNAME, Some(password))
        .header("Accept", "text/event-stream")
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!("chat events status {}", response.status()));
    }
    let mut buffer: Vec<u8> = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
        buffer.extend_from_slice(&chunk);
        while let Some((index, sep)) = find_separator(&buffer) {
            let block: Vec<u8> = buffer.drain(..index + sep).collect();
            if let Some(data) = parse_sse_data(&block[..index])
                && let Ok(event) = serde_json::from_str::<ChatEvent>(&data)
            {
                emit(msg_tx, wake, ServerMsg::ChatEvent(event));
            }
        }
    }
    Ok(())
}

fn find_separator(buffer: &[u8]) -> Option<(usize, usize)> {
    let mut i = 0;
    while i + 1 < buffer.len() {
        if buffer[i] == b'\n' && buffer[i + 1] == b'\n' {
            return Some((i, 2));
        }
        if i + 3 < buffer.len()
            && buffer[i] == b'\r'
            && buffer[i + 1] == b'\n'
            && buffer[i + 2] == b'\r'
            && buffer[i + 3] == b'\n'
        {
            return Some((i, 4));
        }
        i += 1;
    }
    None
}

fn parse_sse_data(block: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(block);
    let mut data = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("data:") {
            data.push(rest.trim_start().to_owned());
        }
    }
    if data.is_empty() {
        None
    } else {
        Some(data.join("\n"))
    }
}

fn start_recording() -> std::io::Result<(Child, PathBuf)> {
    let dir = std::env::temp_dir().join("hippocompass-recordings");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("clip-{}.wav", Uuid::new_v4().simple()));
    let child = Command::new("pw-record")
        .args(["--rate", "16000", "--channels", "1", "--format", "s16"])
        .arg(&path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok((child, path))
}

async fn upload_recording(
    http: &reqwest::Client,
    base: &str,
    password: &str,
    path: &PathBuf,
) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("read recording failed: {error}"))?;
    if bytes.is_empty() {
        return Err("Recording was empty — try holding the mic longer.".to_owned());
    }
    let response = http
        .post(format!("{base}/api/voice/transcribe"))
        .basic_auth(USERNAME, Some(password))
        .header("content-type", "audio/wav")
        .body(bytes)
        .send()
        .await
        .map_err(|error| format!("Transcription request failed: {error}"))?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "Transcription failed ({status}): {}",
            compact_body(&body)
        ));
    }
    let parsed: TranscriptResponse = serde_json::from_str(&body)
        .map_err(|error| format!("Invalid transcription response: {error}"))?;
    Ok(parsed.text)
}

fn compact_body(body: &str) -> String {
    let text = body.trim();
    if text.is_empty() {
        return "(empty response)".to_owned();
    }
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(text)
        && let Some(message) = value.get("error").and_then(serde_json::Value::as_str)
    {
        return message.to_owned();
    }
    let single: String = text.chars().take(200).collect();
    single
}
