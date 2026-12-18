//! Proxy to the local OpenCode server (LLM backend).
//!
//! The Rune/web clients only talk to Hippocompass; this module talks to OpenCode:
//! - discovers the running service from `<state>/opencode/service.json`
//! - creates/reuses one persistent OpenCode session in the Hippocompass workspace
//!   using the project-local `hippocompass` agent and free OpenCode Go model
//! - relays chat prompts and translates OpenCode SSE events into our own
//!   [`ChatEvent`] stream

use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use hippocompass_core::{ChatEvent, ChatHistoryMessage};
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::AppState;
use crate::auth;

/// Free model on the OpenCode Go provider; shared by the main agent and subagents.
pub const OPENCODE_AGENT: &str = "hippocompass";
pub const OPENCODE_MODEL_PROVIDER: &str = "opencode-go";
pub const OPENCODE_MODEL_ID: &str = "beam-contributor";
const OPENCODE_USERNAME: &str = "opencode";
const SESSION_FILE: &str = "chat_session_id";

#[derive(Debug, Clone)]
pub struct OpencodeConfig {
    pub url: String,
    pub password: String,
}

#[derive(Clone)]
pub struct ChatBridge {
    pub events: broadcast::Sender<ChatEvent>,
    pub session: Arc<RwLock<Option<String>>>,
}

impl ChatBridge {
    pub fn new() -> Self {
        let (events, _) = broadcast::channel(512);
        Self {
            events,
            session: Arc::new(RwLock::new(None)),
        }
    }

    pub fn broadcast(&self, event: ChatEvent) {
        let _ = self.events.send(event);
    }

    /// Current session id, loading the persisted one from the data dir if needed.
    pub fn current_session(&self) -> Option<String> {
        if let Ok(guard) = self.session.read()
            && let Some(id) = guard.as_ref()
        {
            return Some(id.clone());
        }
        let path = auth::data_dir().join(SESSION_FILE);
        let id = std::fs::read_to_string(path).ok()?.trim().to_owned();
        if id.is_empty() {
            return None;
        }
        self.set_session_in_memory(id.clone());
        Some(id)
    }

    pub fn set_session(&self, id: String) {
        let path = auth::data_dir().join(SESSION_FILE);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&path, format!("{id}\n"));
        self.set_session_in_memory(id);
    }

    fn set_session_in_memory(&self, id: String) {
        if let Ok(mut guard) = self.session.write() {
            *guard = Some(id);
        }
    }
}

impl Default for ChatBridge {
    fn default() -> Self {
        Self::new()
    }
}

/// Discover the local OpenCode server URL and password.
pub fn discover() -> Result<OpencodeConfig, String> {
    if let (Ok(url), Ok(password)) = (
        std::env::var("HIPPOCOMPASS_OPENCODE_URL"),
        std::env::var("HIPPOCOMPASS_OPENCODE_PASSWORD"),
    ) && !url.trim().is_empty()
        && !password.is_empty()
    {
        return Ok(OpencodeConfig {
            url: url.trim_end_matches('/').to_owned(),
            password,
        });
    }
    let state_home = std::env::var("XDG_STATE_HOME")
        .ok()
        .filter(|dir| !dir.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|home| PathBuf::from(home).join(".local/state"))
        })
        .ok_or_else(|| "cannot determine state directory for OpenCode discovery".to_owned())?;
    let path = state_home.join("opencode").join("service.json");
    let raw = std::fs::read_to_string(&path).map_err(|error| {
        format!(
            "could not read OpenCode service registration at {}: {error}. Is OpenCode running?",
            path.display()
        )
    })?;
    let value: Value = serde_json::from_str(&raw)
        .map_err(|error| format!("invalid OpenCode service.json: {error}"))?;
    let url = value
        .get("url")
        .and_then(Value::as_str)
        .ok_or_else(|| "OpenCode service.json has no url".to_owned())?;
    let password = value
        .get("password")
        .and_then(Value::as_str)
        .ok_or_else(|| "OpenCode service.json has no password".to_owned())?;
    Ok(OpencodeConfig {
        url: url.trim_end_matches('/').to_owned(),
        password: password.to_owned(),
    })
}

fn http_client(timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|error| format!("HTTP client error: {error}"))
}

fn workspace_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("HIPPOCOMPASS_WORKSPACE")
        && !dir.trim().is_empty()
    {
        return PathBuf::from(dir);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .unwrap_or_else(|_| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("..")
        })
}

async fn get_session(
    client: &reqwest::Client,
    cfg: &OpencodeConfig,
    id: &str,
) -> Result<bool, String> {
    let response = client
        .get(format!("{}/api/session/{id}", cfg.url))
        .basic_auth(OPENCODE_USERNAME, Some(&cfg.password))
        .send()
        .await
        .map_err(|error| format!("OpenCode request failed: {error}"))?;
    Ok(response.status().is_success())
}

/// Ensure a persistent OpenCode session exists for Hippocompass, creating it if needed.
pub async fn ensure_session(state: &AppState) -> Result<String, String> {
    if let Some(id) = state.chat.current_session() {
        let cfg = discover()?;
        let client = http_client(Duration::from_secs(10))?;
        if get_session(&client, &cfg, &id).await? {
            return Ok(id);
        }
    }

    let cfg = discover()?;
    let client = http_client(Duration::from_secs(30))?;
    let workspace = workspace_dir();
    let body = json!({
        "title": "Hippocompass",
        "agent": OPENCODE_AGENT,
        "model": { "id": OPENCODE_MODEL_ID, "providerID": OPENCODE_MODEL_PROVIDER },
        "location": { "directory": workspace.to_string_lossy() }
    });
    let response = client
        .post(format!("{}/api/session", cfg.url))
        .basic_auth(OPENCODE_USERNAME, Some(&cfg.password))
        .json(&body)
        .send()
        .await
        .map_err(|error| format!("OpenCode request failed: {error}"))?;
    let status = response.status();
    let raw = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("OpenCode session.create failed ({status}): {raw}"));
    }
    let value: Value = serde_json::from_str(&raw)
        .map_err(|error| format!("invalid OpenCode session response: {error}"))?;
    let id = value
        .pointer("/data/id")
        .and_then(Value::as_str)
        .ok_or_else(|| "OpenCode session response had no id".to_owned())?
        .to_owned();
    state.chat.set_session(id.clone());
    Ok(id)
}

/// Load the current conversation from OpenCode and adapt it to our simple history shape.
pub async fn history(state: &AppState) -> Result<Vec<ChatHistoryMessage>, String> {
    let session_id = ensure_session(state).await?;
    let cfg = discover()?;
    let client = http_client(Duration::from_secs(20))?;
    let response = client
        .get(format!(
            "{}/api/session/{session_id}/message?order=asc&limit=200",
            cfg.url
        ))
        .basic_auth(OPENCODE_USERNAME, Some(&cfg.password))
        .send()
        .await
        .map_err(|error| format!("OpenCode request failed: {error}"))?;
    let status = response.status();
    let raw = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("OpenCode message list failed ({status}): {raw}"));
    }
    let value: Value = serde_json::from_str(&raw)
        .map_err(|error| format!("invalid OpenCode messages response: {error}"))?;
    let mut messages = Vec::new();
    for item in value
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
        let id = item
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        match kind {
            "user" => {
                if let Some(text) = item.get("text").and_then(Value::as_str)
                    && !text.trim().is_empty()
                {
                    messages.push(ChatHistoryMessage {
                        id,
                        role: "user".to_owned(),
                        text: text.to_owned(),
                    });
                }
            }
            "assistant" => {
                let mut parts = Vec::new();
                for content in item
                    .get("content")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    if content.get("type").and_then(Value::as_str) == Some("text")
                        && let Some(text) = content.get("text").and_then(Value::as_str)
                        && !text.trim().is_empty()
                    {
                        parts.push(text.to_owned());
                    }
                }
                if !parts.is_empty() {
                    messages.push(ChatHistoryMessage {
                        id,
                        role: "assistant".to_owned(),
                        text: parts.join("\n"),
                    });
                }
            }
            _ => {}
        }
    }
    Ok(messages)
}

/// Send a user message to the current OpenCode session.
pub async fn send(state: &AppState, text: &str) -> Result<(), String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("message text must not be empty".to_owned());
    }
    let session_id = ensure_session(state).await?;
    let cfg = discover()?;
    let client = http_client(Duration::from_secs(20))?;
    let response = client
        .post(format!("{}/api/session/{session_id}/prompt", cfg.url))
        .basic_auth(OPENCODE_USERNAME, Some(&cfg.password))
        .json(&json!({ "text": text }))
        .send()
        .await
        .map_err(|error| format!("OpenCode request failed: {error}"))?;
    let status = response.status();
    let raw = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("OpenCode prompt failed ({status}): {raw}"));
    }
    state.chat.broadcast(ChatEvent::User {
        text: text.to_owned(),
    });
    Ok(())
}

/// Background task: subscribe to OpenCode's global SSE feed and relay events for
/// Hippocompass' session as our own [`ChatEvent`]s. Reconnects forever.
pub async fn run_event_bridge(state: AppState) {
    loop {
        if let Err(error) = bridge_once(&state).await {
            eprintln!("Hippocompass chat bridge: {error}; reconnecting");
        }
        tokio::time::sleep(Duration::from_millis(800)).await;
    }
}

async fn bridge_once(state: &AppState) -> Result<(), String> {
    let cfg = discover()?;
    let client = reqwest::Client::builder()
        .build()
        .map_err(|error| format!("HTTP client error: {error}"))?;
    let mut response = client
        .get(format!("{}/api/event", cfg.url))
        .basic_auth(OPENCODE_USERNAME, Some(&cfg.password))
        .header("Accept", "text/event-stream")
        .send()
        .await
        .map_err(|error| format!("OpenCode event connect failed: {error}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "OpenCode event stream returned {}",
            response.status()
        ));
    }

    let mut buffer: Vec<u8> = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| format!("event stream read failed: {error}"))?
    {
        buffer.extend_from_slice(&chunk);
        while let Some(index) = find_event_separator(&buffer) {
            let block: Vec<u8> = buffer.drain(..index.0 + index.1).collect();
            let block = &block[..index.0];
            if let Some(event) = parse_sse_data(block)
                && let Ok(value) = serde_json::from_str::<Value>(&event)
            {
                relay_event(state, &value);
            }
        }
    }
    Err("OpenCode event stream closed".to_owned())
}

fn find_event_separator(buffer: &[u8]) -> Option<(usize, usize)> {
    // Accept both LF LF and CRLF CRLF.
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

fn relay_event(state: &AppState, value: &Value) {
    let kind = value.get("type").and_then(Value::as_str).unwrap_or("");
    if kind.is_empty() || kind == "server.connected" {
        return;
    }
    let data = value.get("data").unwrap_or(&Value::Null);
    let session_id = data.get("sessionID").and_then(Value::as_str);
    let Some(current) = state.chat.current_session() else {
        return;
    };
    if session_id != Some(current.as_str()) {
        return;
    }

    match kind {
        "session.step.started" => {
            if let Some(message_id) = data.get("assistantMessageID").and_then(Value::as_str) {
                state.chat.broadcast(ChatEvent::TurnStarted {
                    message_id: message_id.to_owned(),
                });
            }
        }
        "session.text.delta" => {
            if let (Some(message_id), Some(delta)) = (
                data.get("assistantMessageID").and_then(Value::as_str),
                data.get("delta").and_then(Value::as_str),
            ) {
                state.chat.broadcast(ChatEvent::TextDelta {
                    message_id: message_id.to_owned(),
                    delta: delta.to_owned(),
                });
            }
        }
        "session.tool.called" => {
            if let Some(call_id) = data.get("id").and_then(Value::as_str) {
                let name = data
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("tool")
                    .to_owned();
                let input = data.get("input").cloned().unwrap_or(Value::Null);
                state.chat.broadcast(ChatEvent::ToolStarted {
                    call_id: call_id.to_owned(),
                    name,
                    input,
                });
            }
        }
        "session.tool.success" => {
            if let Some(call_id) = data.get("id").and_then(Value::as_str) {
                let summary = tool_content_summary(data.get("content"));
                state.chat.broadcast(ChatEvent::ToolFinished {
                    call_id: call_id.to_owned(),
                    name: None,
                    ok: true,
                    summary,
                });
            }
        }
        "session.tool.failed" => {
            if let Some(call_id) = data.get("id").and_then(Value::as_str) {
                let summary = data
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .map(|text| truncate(text, 240));
                state.chat.broadcast(ChatEvent::ToolFinished {
                    call_id: call_id.to_owned(),
                    name: None,
                    ok: false,
                    summary,
                });
            }
        }
        "session.step.failed" => {
            if let Some(message) = data.pointer("/error/message").and_then(Value::as_str) {
                state.chat.broadcast(ChatEvent::Error {
                    message: message.to_owned(),
                });
            }
        }
        "session.execution.succeeded" => {
            state.chat.broadcast(ChatEvent::TurnFinished {
                outcome: "succeeded".to_owned(),
            });
        }
        "session.execution.failed" => {
            if let Some(message) = data.pointer("/error/message").and_then(Value::as_str) {
                state.chat.broadcast(ChatEvent::Error {
                    message: message.to_owned(),
                });
            }
            state.chat.broadcast(ChatEvent::TurnFinished {
                outcome: "failed".to_owned(),
            });
        }
        "session.execution.interrupted" => {
            state.chat.broadcast(ChatEvent::TurnFinished {
                outcome: "interrupted".to_owned(),
            });
        }
        _ => {}
    }
}

fn tool_content_summary(content: Option<&Value>) -> Option<String> {
    let content = content?;
    let texts: Vec<String> = content
        .as_array()?
        .iter()
        .filter_map(|item| {
            (item.get("type").and_then(Value::as_str) == Some("text"))
                .then(|| item.get("text").and_then(Value::as_str))
                .flatten()
                .map(str::to_owned)
        })
        .collect();
    if texts.is_empty() {
        None
    } else {
        Some(truncate(&texts.join("\n"), 240))
    }
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}
