//! OpenCode shell adapter: service discovery, persistent session file, HTTP
//! calls, and the SSE bridge. Protocol translation rules live in
//! [`crate::core::opencode`].

use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use hippocompass_core::{ChatEvent, ChatHistoryMessage};
use serde_json::Value;
use tokio::sync::broadcast;

use crate::AppState;
use crate::core::opencode as rules;
use crate::shell::auth;

pub use crate::core::opencode::{
    OPENCODE_AGENT, OPENCODE_MODEL_ID, OPENCODE_MODEL_PROVIDER, OPENCODE_USERNAME,
};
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
    let (url, password) = rules::parse_service_registration(&raw)?;
    Ok(OpencodeConfig { url, password })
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
    let body = rules::create_session_body(&workspace_dir());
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
    let id = rules::parse_created_session_id(&value)
        .ok_or_else(|| "OpenCode session response had no id".to_owned())?;
    state.chat.set_session(id.clone());
    Ok(id)
}

/// Load the current conversation from OpenCode and adapt it to our history shape.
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
    rules::parse_history(&raw)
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
        .json(&serde_json::json!({ "text": text }))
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

/// Background task: subscribe to OpenCode's SSE feed and relay translated
/// events for Hippocompass' session. Reconnects forever.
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
        while let Some((index, separator)) = find_event_separator(&buffer) {
            let block: Vec<u8> = buffer.drain(..index + separator).collect();
            if let Some(data) = parse_sse_data(&block[..index])
                && let Ok(value) = serde_json::from_str::<Value>(&data)
            {
                let current = state.chat.current_session();
                for event in rules::translate_event(&value, current.as_deref()) {
                    state.chat.broadcast(event);
                }
            }
        }
    }
    Err("OpenCode event stream closed".to_owned())
}

fn find_event_separator(buffer: &[u8]) -> Option<(usize, usize)> {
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
