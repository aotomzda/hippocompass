//! Background networking for the Rune client.
//!
//! The UI client talks **only** to the Hippocompass server (Basic auth with the
//! local password): graph/history/chat/SSE, undo, and voice transcription. The
//! Hippocompass server talks to OpenCode, Voxtype, and other services.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use hippocompass_core::voice::{DEFAULT_SPEECH_VOICE, VoiceCatalog};
use hippocompass_core::{
    ChatEvent, ChatHistoryMessage, GraphResponse, TranscriptResponse, UndoRequest,
};
use hippocompass_services::{DEFAULT_SERVER_URL, ENV_SERVER_URL};
use rune::Waker;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;

use crate::core::state::{MicState, ServerMsg, SpeechState};
use crate::core::voice;
use crate::shell::config::ClientConfigStore;
use crate::shell::preview_cache::{self, PreviewCache};

const USERNAME: &str = "hippocompass";
const VOICES_TIMEOUT: Duration = Duration::from_secs(15);
const PREVIEW_TIMEOUT: Duration = Duration::from_secs(15);
const PREVIEW_VERSION_HEADER: &str = "x-hippocompass-preview-version";

/// In-memory capture state for one live recording. Raw s16le mono 16 kHz PCM
/// lives only in `pcm` (fed by the reader thread from `pw-record` stdout) until
/// [`Recorder::stop`] moves it out; no temp files are written.
struct Recorder {
    child: Child,
    pcm: Arc<Mutex<Vec<u8>>>,
    reader: JoinHandle<()>,
    limit_reached: Arc<AtomicBool>,
}

impl Recorder {
    /// Kill `pw-record`, reap it, join the stdout reader thread (it sees EOF
    /// after the kill), and move the captured PCM out of the shared buffer
    /// without copying. Dropping `self` releases the child, pipe, reader
    /// handle, mutex, empty buffer, and limit flag.
    fn stop(mut self) -> Vec<u8> {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = self.reader.join();
        let mut buffer = lock_pcm(&self.pcm);
        std::mem::take(&mut *buffer)
    }
}

fn lock_pcm(pcm: &Mutex<Vec<u8>>) -> MutexGuard<'_, Vec<u8>> {
    pcm.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackendCommand {
    SendChat(String),
    Undo {
        kind: String,
        id: i64,
    },
    ToggleMic,
    Speak {
        text: String,
        generation: u64,
    },
    StopSpeech,
    /// Fetch `GET /api/voice/voices` (catalog + preview version sync). Only the
    /// response for the latest generation may sync the cache or reach the core.
    FetchVoices {
        generation: u64,
    },
    /// Synthesize/hit-cache and play a voice preview, replacing any prior one.
    PreviewVoice {
        voice: String,
        generation: u64,
    },
    /// Cancel and reap any active preview request/playback.
    StopPreview,
    /// Stop background work, kill/reap active children, signal the shutdown
    /// ack, and exit the runtime loop.
    Shutdown,
    FetchGraph,
    /// Internal: the background upload finished; reset the mic state.
    MicUploadFinished,
}

pub fn channels() -> (
    UnboundedSender<BackendCommand>,
    UnboundedReceiver<BackendCommand>,
    Sender<ServerMsg>,
    Receiver<ServerMsg>,
) {
    let (cmd_tx, cmd_rx) = unbounded_channel();
    let (msg_tx, msg_rx) = std::sync::mpsc::channel();
    (cmd_tx, cmd_rx, msg_tx, msg_rx)
}

/// Shared acknowledgement signalled by the background runtime after
/// shutdown cleanup has killed and reaped any child processes.
pub type ShutdownAck = Arc<(Mutex<bool>, Condvar)>;

pub fn shutdown_ack() -> ShutdownAck {
    Arc::new((Mutex::new(false), Condvar::new()))
}

pub(crate) fn signal_shutdown(ack: &ShutdownAck) {
    let (lock, ready) = &**ack;
    let mut done = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    *done = true;
    ready.notify_all();
}

/// Wait up to `timeout` for the backend shutdown acknowledgement.
pub fn wait_shutdown(ack: &ShutdownAck, timeout: Duration) -> bool {
    let (lock, ready) = &**ack;
    let done = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match ready.wait_timeout_while(done, timeout, |done| !*done) {
        Ok((done, _)) => *done,
        Err(poisoned) => *poisoned.into_inner().0,
    }
}

/// Spawn the background runtime thread. It wakes the UI through `wake` whenever
/// a [`ServerMsg`] is queued.
pub fn spawn_runtime(
    cmd_rx: UnboundedReceiver<BackendCommand>,
    cmd_tx: UnboundedSender<BackendCommand>,
    msg_tx: Sender<ServerMsg>,
    wake: Waker,
    shutdown_ack: ShutdownAck,
    config: ClientConfigStore,
) {
    // Resolve the preview cache path here (lazy: no disk I/O until first use).
    let preview_cache = PreviewCache::from_env();
    let _ = std::thread::Builder::new()
        .name("hippocompass-net".to_owned())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("create tokio runtime");
            runtime.block_on(run(
                cmd_rx,
                cmd_tx,
                msg_tx,
                wake,
                shutdown_ack,
                config,
                preview_cache,
            ));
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

#[allow(clippy::too_many_arguments)]
async fn run(
    mut cmd_rx: UnboundedReceiver<BackendCommand>,
    cmd_tx: UnboundedSender<BackendCommand>,
    msg_tx: Sender<ServerMsg>,
    wake: Waker,
    shutdown_ack: ShutdownAck,
    config: ClientConfigStore,
    preview_cache: PreviewCache,
) {
    // Auto-create the default device config best-effort at startup (never
    // clobbers an existing file, valid or invalid).
    config.ensure_default_file_best_effort();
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
    let mut recorder: Option<Recorder> = None;
    let mut speech_cancel: Option<oneshot::Sender<()>> = None;
    let mut speech_task: Option<tokio::task::JoinHandle<()>> = None;
    let mut preview_cancel: Option<oneshot::Sender<()>> = None;
    let mut preview_task: Option<tokio::task::JoinHandle<()>> = None;
    // Latest catalog-fetch request id; stale responses are dropped before they
    // can sync the preview cache or reach the core.
    let fetch_generation = Arc::new(AtomicU64::new(0));

    loop {
        let command = if mic == MicState::Recording {
            tokio::select! {
                biased;
                command = cmd_rx.recv() => match command {
                    Some(command) => command,
                    None => break,
                },
                _ = tokio::time::sleep(Duration::from_millis(100)) => {
                    let Some(active) = recorder.as_ref() else {
                        continue;
                    };
                    // The reader caps PCM at MAX_RECORDING_BYTES (10 minutes)
                    // and flags the limit. Auto-stop through the normal
                    // stop/transcribe path so the captured audio still uploads.
                    if active.limit_reached.load(Ordering::Acquire) {
                        BackendCommand::ToggleMic
                    } else {
                        let (duration_ms, waveform) = {
                            let buffer = lock_pcm(&active.pcm);
                            (
                                voice::duration_ms(&buffer),
                                voice::waveform_levels(&buffer, voice::MATRIX_COLS),
                            )
                        };
                        emit(
                            &msg_tx,
                            &wake,
                            ServerMsg::VoicePreview { duration_ms, waveform },
                        );
                        continue;
                    }
                }
            }
        } else {
            match cmd_rx.recv().await {
                Some(command) => command,
                None => break,
            }
        };
        match command {
            BackendCommand::FetchGraph => {
                spawn_fetch_graph(
                    http.clone(),
                    base.clone(),
                    password.clone(),
                    msg_tx.clone(),
                    wake.clone(),
                );
            }
            BackendCommand::SendChat(text) => {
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
            BackendCommand::Undo { kind, id } => {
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
            BackendCommand::ToggleMic => match mic {
                MicState::Idle => match start_recording() {
                    Ok(active) => {
                        recorder = Some(active);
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
                    let Some(active) = recorder.take() else {
                        mic = MicState::Idle;
                        emit(&msg_tx, &wake, ServerMsg::MicState(mic));
                        continue;
                    };
                    let pcm = active.stop();
                    if pcm.len() < 2 {
                        mic = MicState::Idle;
                        emit(
                            &msg_tx,
                            &wake,
                            ServerMsg::MicError(
                                "Recording was empty — try holding the mic longer.".to_owned(),
                            ),
                        );
                        emit(&msg_tx, &wake, ServerMsg::MicState(mic));
                        continue;
                    }
                    let duration_ms = voice::duration_ms(&pcm);
                    let waveform = voice::waveform_levels(&pcm, voice::MATRIX_COLS);
                    let wav = voice::wav_from_pcm16(&pcm);
                    drop(pcm);
                    mic = MicState::Transcribing;
                    emit(&msg_tx, &wake, ServerMsg::MicState(mic));
                    emit(
                        &msg_tx,
                        &wake,
                        ServerMsg::VoiceClip {
                            duration_ms,
                            waveform,
                        },
                    );
                    let http = http.clone();
                    let base = base.clone();
                    let password = password.clone();
                    let msg_tx = msg_tx.clone();
                    let wake = wake.clone();
                    let cmd_tx = cmd_tx.clone();
                    tokio::spawn(async move {
                        match upload_recording(&http, &base, &password, wav).await {
                            Ok(text) => emit(&msg_tx, &wake, ServerMsg::Transcript(text)),
                            Err(error) => emit(&msg_tx, &wake, ServerMsg::MicError(error)),
                        }
                        let _ = cmd_tx.send(BackendCommand::MicUploadFinished);
                    });
                }
                MicState::Transcribing => {
                    // Wait for the current transcription to finish.
                }
            },
            BackendCommand::MicUploadFinished => {
                mic = MicState::Idle;
                emit(&msg_tx, &wake, ServerMsg::MicState(mic));
            }
            BackendCommand::Speak { text, generation } => {
                // Cancel and await any prior speech task so its pw-play child
                // is killed and reaped before a new request starts.
                stop_speech_task(&mut speech_cancel, &mut speech_task).await;
                // Read the device config per request; invalid/missing values
                // warn and fall back to the default voice.
                let voice = resolve_speech_voice(&config);
                let (cancel_tx, cancel_rx) = oneshot::channel();
                let http = http.clone();
                let base = base.clone();
                let password = password.clone();
                let msg_tx = msg_tx.clone();
                let wake = wake.clone();
                speech_cancel = Some(cancel_tx);
                speech_task = Some(tokio::spawn(async move {
                    run_speech(
                        http, base, password, text, voice, generation, msg_tx, wake, cancel_rx,
                    )
                    .await;
                }));
            }
            BackendCommand::StopSpeech => {
                stop_speech_task(&mut speech_cancel, &mut speech_task).await;
            }
            BackendCommand::FetchVoices { generation } => {
                fetch_generation.store(generation, Ordering::SeqCst);
                let latest = Arc::clone(&fetch_generation);
                let http = http.clone();
                let base = base.clone();
                let password = password.clone();
                let msg_tx = msg_tx.clone();
                let wake = wake.clone();
                let cache = preview_cache.clone();
                tokio::spawn(async move {
                    fetch_voices(
                        http, base, password, msg_tx, wake, cache, generation, latest,
                    )
                    .await;
                });
            }
            BackendCommand::PreviewVoice { voice, generation } => {
                // Each new preview cancels and awaits the previous one so its
                // request/pw-play child is killed and reaped first.
                stop_speech_task(&mut preview_cancel, &mut preview_task).await;
                let catalog_version = preview_cache
                    .version()
                    .filter(|version| !version.trim().is_empty())
                    .unwrap_or_else(|| "0".to_owned());
                let (cancel_tx, cancel_rx) = oneshot::channel();
                let http = http.clone();
                let base = base.clone();
                let password = password.clone();
                let msg_tx = msg_tx.clone();
                let wake = wake.clone();
                let cache = preview_cache.clone();
                preview_cancel = Some(cancel_tx);
                preview_task = Some(tokio::spawn(async move {
                    run_preview(
                        http,
                        base,
                        password,
                        voice,
                        catalog_version,
                        generation,
                        msg_tx,
                        wake,
                        cache,
                        cancel_rx,
                    )
                    .await;
                }));
            }
            BackendCommand::StopPreview => {
                stop_speech_task(&mut preview_cancel, &mut preview_task).await;
            }
            BackendCommand::Shutdown => {
                break;
            }
        }
    }
    // Shutdown (or channel close): cancel/reap active speech, preview, and
    // recording children before acknowledging the quit hook.
    stop_speech_task(&mut speech_cancel, &mut speech_task).await;
    stop_speech_task(&mut preview_cancel, &mut preview_task).await;
    if let Some(active) = recorder.take() {
        // Kill/reap pw-record, join the reader, and drop the captured PCM with
        // no temp files left behind.
        drop(active.stop());
    }
    signal_shutdown(&shutdown_ack);
}

/// Read the configured speech voice for one request, warning and falling back
/// to the default when the config is missing/invalid/omitted.
fn resolve_speech_voice(config: &ClientConfigStore) -> String {
    match config.configured_voice() {
        Some(voice) => voice,
        None => {
            eprintln!(
                "hippocompass: no usable speech voice configured; using default voice {DEFAULT_SPEECH_VOICE}"
            );
            DEFAULT_SPEECH_VOICE.to_owned()
        }
    }
}

/// JSON body for `POST /api/voice/speech`: the server is stateless, so every
/// request carries its voice explicitly.
fn speech_request_body(text: &str, voice: &str) -> serde_json::Value {
    serde_json::json!({ "text": text, "voice": voice })
}

/// Retry once with the default voice only for a 400 response whose error
/// message names an unknown voice, and only when the configured voice was not
/// already the default.
fn should_retry_unknown_voice(status: u16, body: &str, voice: &str) -> bool {
    status == 400
        && voice != DEFAULT_SPEECH_VOICE
        && body.to_ascii_lowercase().contains("unknown voice")
}

/// Cancel the active speech task (if any) and wait for it to finish so any
/// pw-play child is killed and reaped before continuing or shutting down.
async fn stop_speech_task(
    cancel: &mut Option<oneshot::Sender<()>>,
    task: &mut Option<tokio::task::JoinHandle<()>>,
) {
    if let Some(cancel) = cancel.take() {
        let _ = cancel.send(());
    }
    if let Some(task) = task.take() {
        let _ = task.await;
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_speech(
    http: reqwest::Client,
    base: String,
    password: String,
    text: String,
    voice: String,
    generation: u64,
    msg_tx: Sender<ServerMsg>,
    wake: Waker,
    mut cancel: oneshot::Receiver<()>,
) {
    // The server is stateless: carry the configured voice on every request.
    // A syntactically valid voice the server rejects as unknown gets exactly
    // one retry with the explicit default voice (the config value is kept).
    let mut active_voice = voice;
    let mut retried_unknown_voice = false;
    let response = loop {
        let request = http
            .post(format!("{base}/api/voice/speech"))
            .basic_auth(USERNAME, Some(&password))
            .json(&speech_request_body(&text, &active_voice))
            .send();
        let response = tokio::select! {
            biased;
            _ = &mut cancel => return,
            result = request => result,
        };
        match response {
            Ok(resp) if resp.status().is_success() => break resp,
            Ok(resp) => {
                let status = resp.status();
                let body = tokio::select! {
                    biased;
                    _ = &mut cancel => return,
                    result = resp.text() => result.unwrap_or_default(),
                };
                if !retried_unknown_voice
                    && should_retry_unknown_voice(status.as_u16(), &body, &active_voice)
                {
                    eprintln!(
                        "hippocompass: server rejected speech voice {active_voice:?} as unknown; retrying once with {DEFAULT_SPEECH_VOICE}"
                    );
                    retried_unknown_voice = true;
                    active_voice = DEFAULT_SPEECH_VOICE.to_owned();
                    continue;
                }
                emit(
                    &msg_tx,
                    &wake,
                    ServerMsg::SpeechError {
                        generation,
                        message: format!(
                            "Hippocompass speech failed ({status}): {}",
                            compact_body(&body)
                        ),
                    },
                );
                return;
            }
            Err(error) => {
                emit(
                    &msg_tx,
                    &wake,
                    ServerMsg::SpeechError {
                        generation,
                        message: format!("Could not reach Hippocompass server: {error}"),
                    },
                );
                return;
            }
        }
    };

    // Read the whole WAV response into memory; no temp files are written.
    let bytes = tokio::select! {
        biased;
        _ = &mut cancel => return,
        result = response.bytes() => result,
    };
    let bytes = match bytes {
        Ok(bytes) => {
            if bytes.is_empty() {
                emit(
                    &msg_tx,
                    &wake,
                    ServerMsg::SpeechError {
                        generation,
                        message: "Hippocompass speech returned no audio".to_owned(),
                    },
                );
                return;
            }
            bytes
        }
        Err(error) => {
            emit(
                &msg_tx,
                &wake,
                ServerMsg::SpeechError {
                    generation,
                    message: format!("Could not read speech audio: {error}"),
                },
            );
            return;
        }
    };

    let outcome = play_wav(bytes.to_vec(), &mut cancel, || {
        emit(
            &msg_tx,
            &wake,
            ServerMsg::SpeechState {
                generation,
                state: SpeechState::Speaking,
            },
        );
    })
    .await;
    match outcome {
        PlaybackOutcome::Finished => emit(
            &msg_tx,
            &wake,
            ServerMsg::SpeechState {
                generation,
                state: SpeechState::Idle,
            },
        ),
        PlaybackOutcome::Failed(message) => emit(
            &msg_tx,
            &wake,
            ServerMsg::SpeechError {
                generation,
                message,
            },
        ),
        PlaybackOutcome::Cancelled => {}
    }
}

/// Result of piping one in-memory WAV buffer to `pw-play -`.
enum PlaybackOutcome {
    Finished,
    Cancelled,
    Failed(String),
}

/// Pipe `bytes` to `pw-play -` via stdin (never a temp playback file).
///
/// `on_started` runs once the child is spawned and before any audio is
/// written (used by read-aloud to emit `SpeechState::Speaking`). Cancellation
/// at any await kills and reaps the child and drops the buffer; the caller's
/// `cancel` receiver is left completed so no stale error is emitted.
async fn play_wav(
    bytes: Vec<u8>,
    cancel: &mut oneshot::Receiver<()>,
    on_started: impl FnOnce(),
) -> PlaybackOutcome {
    let mut child = match tokio::process::Command::new("pw-play")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            return PlaybackOutcome::Failed(format!(
                "Could not start audio playback with pw-play: {error}"
            ));
        }
    };

    on_started();

    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill().await;
        let _ = child.wait().await;
        return PlaybackOutcome::Failed(
            "Audio playback failed: pw-play stdin was not piped".to_owned(),
        );
    };

    let write_result = tokio::select! {
        biased;
        _ = &mut *cancel => None,
        result = stdin.write_all(&bytes) => Some(result),
    };
    let Some(write_result) = write_result else {
        // Close stdin, release the WAV buffer, and reap pw-play.
        drop(stdin);
        drop(bytes);
        let _ = child.kill().await;
        let _ = child.wait().await;
        return PlaybackOutcome::Cancelled;
    };
    // Close stdin so pw-play sees EOF, then drop the audio buffer promptly
    // while playback continues.
    drop(stdin);
    drop(bytes);
    if let Err(error) = write_result {
        let _ = child.kill().await;
        let _ = child.wait().await;
        return PlaybackOutcome::Failed(format!(
            "Audio playback failed: could not write to pw-play: {error}"
        ));
    }

    let wait_result = tokio::select! {
        biased;
        _ = &mut *cancel => None,
        result = child.wait() => Some(result),
    };
    let Some(status) = wait_result else {
        let _ = child.kill().await;
        let _ = child.wait().await;
        return PlaybackOutcome::Cancelled;
    };
    match status {
        Ok(status) if status.success() => PlaybackOutcome::Finished,
        Ok(status) => PlaybackOutcome::Failed(format!(
            "Audio playback failed (pw-play exited with {status})"
        )),
        Err(error) => PlaybackOutcome::Failed(format!("Audio playback failed: {error}")),
    }
}

/// Whether `generation` is still the latest catalog-fetch request.
fn is_current_fetch(latest: &AtomicU64, generation: u64) -> bool {
    latest.load(Ordering::SeqCst) == generation
}

/// Fetch the voice catalog; when the catalog's `preview_version` differs from
/// the device preview cache version, clear stale cached previews/files and
/// update the cache version before emitting the catalog to the core.
///
/// A response (success or failure) from a superseded `generation` is dropped
/// before it can sync the device cache or emit a message, so late responses
/// can never overwrite a newer catalog, clear newer previews, or raise a false
/// refresh error.
#[allow(clippy::too_many_arguments)]
async fn fetch_voices(
    http: reqwest::Client,
    base: String,
    password: String,
    msg_tx: Sender<ServerMsg>,
    wake: Waker,
    cache: PreviewCache,
    generation: u64,
    latest: Arc<AtomicU64>,
) {
    if !is_current_fetch(&latest, generation) {
        return;
    }
    let response = http
        .get(format!("{base}/api/voice/voices"))
        .basic_auth(USERNAME, Some(&password))
        .timeout(VOICES_TIMEOUT)
        .send()
        .await;
    match response {
        Ok(resp) if resp.status().is_success() => match resp.json::<VoiceCatalog>().await {
            Ok(catalog) => {
                if !is_current_fetch(&latest, generation) {
                    return;
                }
                cache.sync_catalog_version(&catalog.preview_version);
                emit(
                    &msg_tx,
                    &wake,
                    ServerMsg::VoiceCatalog {
                        generation,
                        catalog,
                    },
                );
            }
            Err(error) => {
                if !is_current_fetch(&latest, generation) {
                    return;
                }
                emit(
                    &msg_tx,
                    &wake,
                    ServerMsg::VoiceLoadError {
                        generation,
                        message: format!("Invalid voice catalog: {error}"),
                    },
                );
            }
        },
        Ok(resp) => {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            if !is_current_fetch(&latest, generation) {
                return;
            }
            emit(
                &msg_tx,
                &wake,
                ServerMsg::VoiceLoadError {
                    generation,
                    message: format!(
                        "Hippocompass voices failed ({status}): {}",
                        compact_body(&body)
                    ),
                },
            );
        }
        Err(error) => {
            if !is_current_fetch(&latest, generation) {
                return;
            }
            emit(
                &msg_tx,
                &wake,
                ServerMsg::VoiceLoadError {
                    generation,
                    message: format!("Could not reach Hippocompass server: {error}"),
                },
            );
        }
    }
}

/// Synthesize (or replay from the device cache) one voice preview and play it.
///
/// Device-cache hit: play directly with no HTTP request. Miss: POST
/// `/api/voice/preview`, validate the WAV, store it (bounded persisted cache),
/// then pipe the in-memory bytes to `pw-play -`. Every await is cancellable;
/// failures emit `PreviewError` and are never cached, and cached bytes that
/// fail playback are evicted. No temp playback files are ever created.
#[allow(clippy::too_many_arguments)]
async fn run_preview(
    http: reqwest::Client,
    base: String,
    password: String,
    voice: String,
    catalog_version: String,
    generation: u64,
    msg_tx: Sender<ServerMsg>,
    wake: Waker,
    cache: PreviewCache,
    mut cancel: oneshot::Receiver<()>,
) {
    // Device-cache hit: no HTTP request at all.
    if let Some(bytes) = cache.get(&voice, &catalog_version) {
        let outcome = play_wav(bytes, &mut cancel, || {}).await;
        match outcome {
            PlaybackOutcome::Finished | PlaybackOutcome::Cancelled => {}
            PlaybackOutcome::Failed(message) => {
                // Cached bytes that fail pw-play are evicted (memory + disk).
                cache.evict(&voice);
                emit(
                    &msg_tx,
                    &wake,
                    ServerMsg::PreviewError {
                        generation,
                        message,
                    },
                );
            }
        }
        return;
    }

    let request = http
        .post(format!("{base}/api/voice/preview"))
        .basic_auth(USERNAME, Some(&password))
        .timeout(PREVIEW_TIMEOUT)
        .json(&serde_json::json!({ "voice": voice }))
        .send();
    let response = tokio::select! {
        biased;
        _ = &mut cancel => return,
        result = request => result,
    };
    let response = match response {
        Ok(resp) if resp.status().is_success() => resp,
        Ok(resp) => {
            let status = resp.status();
            let body = tokio::select! {
                biased;
                _ = &mut cancel => return,
                result = resp.text() => result.unwrap_or_default(),
            };
            emit(
                &msg_tx,
                &wake,
                ServerMsg::PreviewError {
                    generation,
                    message: format!(
                        "Hippocompass preview failed ({status}): {}",
                        compact_body(&body)
                    ),
                },
            );
            return;
        }
        Err(error) => {
            emit(
                &msg_tx,
                &wake,
                ServerMsg::PreviewError {
                    generation,
                    message: format!("Could not reach Hippocompass server: {error}"),
                },
            );
            return;
        }
    };
    let response_version = response
        .headers()
        .get(PREVIEW_VERSION_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let bytes = tokio::select! {
        biased;
        _ = &mut cancel => return,
        result = response.bytes() => result,
    };
    let bytes = match bytes {
        Ok(bytes) => {
            if bytes.is_empty() {
                emit(
                    &msg_tx,
                    &wake,
                    ServerMsg::PreviewError {
                        generation,
                        message: "Hippocompass preview returned no audio".to_owned(),
                    },
                );
                return;
            }
            if !preview_cache::is_valid_wav(&bytes) {
                emit(
                    &msg_tx,
                    &wake,
                    ServerMsg::PreviewError {
                        generation,
                        message: "Hippocompass preview returned invalid audio".to_owned(),
                    },
                );
                return;
            }
            bytes
        }
        Err(error) => {
            emit(
                &msg_tx,
                &wake,
                ServerMsg::PreviewError {
                    generation,
                    message: format!("Could not read preview audio: {error}"),
                },
            );
            return;
        }
    };
    let store_version = response_version
        .filter(|version| preview_cache::is_safe_version(version))
        .unwrap_or_else(|| {
            let fallback = catalog_version.trim();
            if fallback.is_empty() {
                "0".to_owned()
            } else {
                fallback.to_owned()
            }
        });
    let stored = cache.put(&voice, &store_version, &bytes);
    let outcome = play_wav(bytes.to_vec(), &mut cancel, || {}).await;
    match outcome {
        PlaybackOutcome::Finished | PlaybackOutcome::Cancelled => {}
        PlaybackOutcome::Failed(message) => {
            if stored {
                cache.evict(&voice);
            }
            emit(
                &msg_tx,
                &wake,
                ServerMsg::PreviewError {
                    generation,
                    message,
                },
            );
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

/// Start `pw-record` writing raw s16le mono 16 kHz PCM to stdout (`-`) and
/// drain it into a bounded in-memory buffer on a reader thread.
fn start_recording() -> std::io::Result<Recorder> {
    let mut child = Command::new("pw-record")
        .args([
            "--raw",
            "--format",
            "s16",
            "--rate",
            "16000",
            "--channels",
            "1",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut stdout = match child.stdout.take() {
        Some(stdout) => stdout,
        None => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::Error::other("pw-record stdout was not piped"));
        }
    };
    let pcm = Arc::new(Mutex::new(Vec::new()));
    let limit_reached = Arc::new(AtomicBool::new(false));
    let reader_pcm = Arc::clone(&pcm);
    let reader_limit = Arc::clone(&limit_reached);
    let reader = std::thread::Builder::new()
        .name("hippocompass-pw-record".to_owned())
        .spawn(move || {
            let mut chunk = [0u8; 8192];
            loop {
                match stdout.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(read) => {
                        let mut buffer = lock_pcm(&reader_pcm);
                        // Past the cap, keep draining and discarding bytes so
                        // pw-record never blocks on a full pipe.
                        if voice::append_pcm_capped(
                            &mut buffer,
                            &chunk[..read],
                            voice::MAX_RECORDING_BYTES,
                        ) {
                            reader_limit.store(true, Ordering::Release);
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            // Dropping `stdout` closes the read end of the pipe.
        })
        .map_err(|error| {
            let _ = child.kill();
            let _ = child.wait();
            error
        })?;
    Ok(Recorder {
        child,
        pcm,
        reader,
        limit_reached,
    })
}

async fn upload_recording(
    http: &reqwest::Client,
    base: &str,
    password: &str,
    bytes: Vec<u8>,
) -> Result<String, String> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn shutdown_ack_round_trip_and_timeout() {
        let ack = shutdown_ack();
        assert!(!wait_shutdown(&ack, Duration::from_millis(5)));
        signal_shutdown(&ack);
        assert!(wait_shutdown(&ack, Duration::ZERO));
    }

    #[tokio::test]
    async fn stop_speech_task_cancels_and_awaits_cleanup() {
        let (cancel_tx, mut cancel_rx) = oneshot::channel::<()>();
        let finished = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&finished);
        let task = tokio::spawn(async move {
            let _ = (&mut cancel_rx).await;
            tokio::time::sleep(Duration::from_millis(20)).await;
            flag.store(true, Ordering::SeqCst);
        });
        let mut cancel = Some(cancel_tx);
        let mut handle = Some(task);
        stop_speech_task(&mut cancel, &mut handle).await;
        assert!(cancel.is_none());
        assert!(handle.is_none());
        assert!(finished.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn run_shutdown_breaks_loop_and_signals_ack() {
        let (cmd_tx, cmd_rx, msg_tx, _msg_rx) = channels();
        let ack = shutdown_ack();
        let dir = temp_dir("run-shutdown");
        let config = ClientConfigStore::at(dir.join("config.json"));
        let cache = PreviewCache::at(dir.join("previews"));
        cmd_tx.send(BackendCommand::Shutdown).unwrap();
        let wake: Waker = Arc::new(|| {});
        run(
            cmd_rx,
            cmd_tx,
            msg_tx,
            wake,
            ack.clone(),
            config.clone(),
            cache,
        )
        .await;
        assert!(wait_shutdown(&ack, Duration::ZERO));
        // Startup auto-created the default config in the temp location.
        assert_eq!(
            std::fs::read_to_string(config.path()).unwrap(),
            crate::core::config::DEFAULT_CONFIG_JSON
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    static TEST_DIR_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "hippocompass-backend-test-{tag}-{}-{}",
            std::process::id(),
            TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn speech_request_body_always_carries_text_and_voice() {
        let body = speech_request_body("Hello there", "jf_alpha");
        assert_eq!(body["text"], "Hello there");
        assert_eq!(body["voice"], "jf_alpha");
        let body = speech_request_body("Hi", DEFAULT_SPEECH_VOICE);
        assert_eq!(body["voice"], "bf_emma");
        assert_eq!(body.as_object().unwrap().len(), 2);
    }

    #[test]
    fn unknown_voice_retry_only_for_400_unknown_voice_and_non_default() {
        // Server JSON error body naming an unknown voice -> retry once.
        assert!(should_retry_unknown_voice(
            400,
            "{\"error\":\"unknown voice: jf_ghost\"}",
            "jf_ghost"
        ));
        assert!(should_retry_unknown_voice(
            400,
            "Unknown Voice 'zz_unknown'",
            "zz_unknown"
        ));
        // Other 400s, other statuses, default voice, or unrelated text -> no retry.
        assert!(!should_retry_unknown_voice(
            400,
            "{\"error\":\"speech text is empty\"}",
            "jf_alpha"
        ));
        assert!(!should_retry_unknown_voice(
            500,
            "unknown voice: jf_ghost",
            "jf_ghost"
        ));
        assert!(!should_retry_unknown_voice(
            502,
            "{\"error\":\"unknown voice\"}",
            "jf_ghost"
        ));
        assert!(!should_retry_unknown_voice(
            400,
            "{\"error\":\"unknown voice\"}",
            DEFAULT_SPEECH_VOICE
        ));
        assert!(!should_retry_unknown_voice(400, "", "jf_alpha"));
        assert!(!should_retry_unknown_voice(
            200,
            "unknown voice",
            "jf_alpha"
        ));
    }

    #[test]
    fn resolve_speech_voice_reads_config_and_falls_back_to_default() {
        let dir = temp_dir("resolve-voice");
        let path = dir.join("config.json");
        let store = ClientConfigStore::at(&path);
        // Missing file -> default voice.
        assert_eq!(resolve_speech_voice(&store), DEFAULT_SPEECH_VOICE);
        // Valid configured voice is sent as-is.
        std::fs::write(&path, "{\"speech\": {\"voice\": \"jf_alpha\"}}").unwrap();
        assert_eq!(resolve_speech_voice(&store), "jf_alpha");
        // Hand edit applies live on the next request.
        std::fs::write(&path, "{\"speech\": {\"voice\": \"bf_alice\"}}").unwrap();
        assert_eq!(resolve_speech_voice(&store), "bf_alice");
        // Syntactically invalid voice -> default.
        std::fs::write(&path, "{\"speech\": {\"voice\": \"Bad Voice!\"}}").unwrap();
        assert_eq!(resolve_speech_voice(&store), DEFAULT_SPEECH_VOICE);
        // Invalid JSON / wrong shape -> default.
        for bad in [
            "{ broken",
            "[]",
            "{\"speech\": 1}",
            "{\"speech\": {\"voice\": 5}}",
        ] {
            std::fs::write(&path, bad).unwrap();
            assert_eq!(resolve_speech_voice(&store), DEFAULT_SPEECH_VOICE, "{bad}");
        }
        // Omitted / blank voice -> default.
        std::fs::write(&path, "{\"speech\": {}}").unwrap();
        assert_eq!(resolve_speech_voice(&store), DEFAULT_SPEECH_VOICE);
        std::fs::write(&path, "{\"speech\": {\"voice\": \"  \"}}").unwrap();
        assert_eq!(resolve_speech_voice(&store), DEFAULT_SPEECH_VOICE);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn stale_fetch_responses_drop_without_syncing_cache_or_emitting() {
        use hippocompass_core::voice::build_voice_catalog;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let dir = temp_dir("fetch-generation");
        let cache = PreviewCache::at(dir.join("previews"));
        let old_catalog = build_voice_catalog(
            "bf_emma",
            "pv-old",
            &["bf_emma".to_owned(), "jf_alpha".to_owned()],
        );
        let new_catalog = build_voice_catalog("bf_emma", "pv-new", &["bf_emma".to_owned()]);
        let old_body = serde_json::to_string(&old_catalog).unwrap();
        let new_body = serde_json::to_string(&new_catalog).unwrap();
        let error_body = "{\"error\":\"boom\"}".to_owned();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (in_flight_started_tx, in_flight_started_rx) = oneshot::channel::<()>();
        let (release_in_flight_tx, release_in_flight_rx) = oneshot::channel::<()>();
        let server = tokio::spawn(async move {
            let respond = |mut socket: tokio::net::TcpStream, status: u16, body: String| async move {
                let reason = if status == 200 {
                    "OK"
                } else {
                    "Internal Server Error"
                };
                let response = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(response.as_bytes()).await.unwrap();
                let _ = socket.shutdown().await;
            };
            // 1. Fresh success (generation 2): old catalog.
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = vec![0u8; 8192];
            let _ = socket.read(&mut buffer).await.unwrap();
            respond(socket, 200, old_body).await;
            // 2. Fresh failure (generation 2): HTTP 500 error.
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = vec![0u8; 8192];
            let _ = socket.read(&mut buffer).await.unwrap();
            respond(socket, 500, error_body).await;
            // 3. In-flight response whose generation is superseded before the
            //    response arrives: newer catalog (pv-new).
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = vec![0u8; 8192];
            let _ = socket.read(&mut buffer).await.unwrap();
            let _ = in_flight_started_tx.send(());
            let _ = release_in_flight_rx.await;
            respond(socket, 200, new_body).await;
        });

        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let base = format!("http://{addr}");
        let password = "test".to_owned();
        let wake: Waker = Arc::new(|| {});
        let (msg_tx, msg_rx) = std::sync::mpsc::channel();
        let latest = Arc::new(AtomicU64::new(2));
        assert!(is_current_fetch(&latest, 2));
        assert!(!is_current_fetch(&latest, 1));

        // Stale request id (gen 1 while latest is 2): dropped before any HTTP
        // request, cache sync, or message.
        fetch_voices(
            http.clone(),
            base.clone(),
            password.clone(),
            msg_tx.clone(),
            wake.clone(),
            cache.clone(),
            1,
            Arc::clone(&latest),
        )
        .await;
        assert!(msg_rx.try_recv().is_err());
        assert_eq!(
            cache.version(),
            None,
            "stale success must not sync the cache version"
        );

        // Fresh success (gen 2): syncs cache version and emits with gen 2.
        fetch_voices(
            http.clone(),
            base.clone(),
            password.clone(),
            msg_tx.clone(),
            wake.clone(),
            cache.clone(),
            2,
            Arc::clone(&latest),
        )
        .await;
        match msg_rx.try_recv() {
            Ok(ServerMsg::VoiceCatalog {
                generation,
                catalog,
            }) => {
                assert_eq!(generation, 2);
                assert_eq!(catalog.preview_version, "pv-old");
                assert_eq!(catalog.voices.len(), 2);
            }
            other => panic!("expected VoiceCatalog, got {other:?}"),
        }
        assert_eq!(cache.version().as_deref(), Some("pv-old"));

        // Fresh failure (gen 2): emits VoiceLoadError carrying its generation
        // and leaves the cache version untouched.
        fetch_voices(
            http.clone(),
            base.clone(),
            password.clone(),
            msg_tx.clone(),
            wake.clone(),
            cache.clone(),
            2,
            Arc::clone(&latest),
        )
        .await;
        match msg_rx.try_recv() {
            Ok(ServerMsg::VoiceLoadError {
                generation,
                message,
            }) => {
                assert_eq!(generation, 2);
                assert!(message.contains("Hippocompass voices failed"));
                assert!(message.contains("boom"));
            }
            other => panic!("expected VoiceLoadError, got {other:?}"),
        }
        assert_eq!(cache.version().as_deref(), Some("pv-old"));

        // In-flight stale success: started as generation 1 (latest == 1), then
        // generation 2 is requested before the response arrives. The late
        // response (preview_version pv-new) must not sync/clear the cache or
        // emit a catalog message.
        let in_flight_latest = Arc::new(AtomicU64::new(1));
        let task = tokio::spawn({
            let http = http.clone();
            let base = base.clone();
            let password = password.clone();
            let msg_tx = msg_tx.clone();
            let wake = wake.clone();
            let cache = cache.clone();
            let latest = Arc::clone(&in_flight_latest);
            async move {
                fetch_voices(http, base, password, msg_tx, wake, cache, 1, latest).await;
            }
        });
        in_flight_started_rx.await.unwrap();
        // Newer fetch requested while generation 1's response is in flight.
        in_flight_latest.store(2, Ordering::SeqCst);
        release_in_flight_tx.send(()).unwrap();
        task.await.unwrap();
        assert!(
            msg_rx.try_recv().is_err(),
            "late stale success must not emit a catalog"
        );
        assert_eq!(
            cache.version().as_deref(),
            Some("pv-old"),
            "late stale catalog must not sync the newer cache version"
        );

        server.await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
