//! OpenCode shell adapter: service discovery, persistent session file, HTTP
//! calls, and the SSE bridge. Protocol translation rules live in
//! [`crate::core::opencode`].

use std::path::{Path, PathBuf};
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

pub(crate) fn workspace_dir() -> PathBuf {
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

/// Overall timeout for one read-aloud normalization round trip (prompt, wait,
/// and message fetch). On expiry the caller receives an upstream error; session
/// deletion is detached so it does not extend this budget.
pub const SPEECH_NORMALIZE_TIMEOUT: Duration = Duration::from_secs(15);

/// Normalize read-aloud text through the project-local `speech-normalizer`
/// OpenCode agent (which selects the free `opencode-go/beam-contributor` model
/// from its frontmatter). Returns `Err` when OpenCode is not discoverable,
/// errors, times out, or produces no assistant text; callers surface an
/// upstream error and synthesize no audio.
pub async fn normalize_speech(text: &str) -> Result<String, String> {
    let input = text.trim();
    if input.is_empty() {
        return Err("speech text is empty".to_owned());
    }
    let cfg = discover()?;
    normalize_speech_with_opencode(
        &cfg.url,
        &cfg.password,
        &workspace_dir(),
        input,
        SPEECH_NORMALIZE_TIMEOUT,
    )
    .await
}

/// Call OpenCode with explicit connection details (no environment access) to
/// rewrite `text` into spoken words using a throwaway `speech-normalizer`
/// session. The session is always deleted best-effort, including on errors,
/// timeouts, and cancellation while waiting.
pub(crate) async fn normalize_speech_with_opencode(
    base_url: &str,
    password: &str,
    workspace: &Path,
    text: &str,
    timeout: Duration,
) -> Result<String, String> {
    let input = text.trim();
    if input.is_empty() {
        return Err("speech text is empty".to_owned());
    }
    let base = base_url.trim_end_matches('/');
    // Per-call cap sits just above the overall budget so the outer deadline
    // decides timeouts deterministically (and cleanup still gets to run).
    let client = http_client(timeout.saturating_add(Duration::from_secs(1)))?;
    let deadline = tokio::time::Instant::now() + timeout;
    let session_id = match tokio::time::timeout(
        deadline.saturating_duration_since(tokio::time::Instant::now()),
        create_speech_session(&client, base, password, workspace),
    )
    .await
    {
        Ok(result) => result?,
        Err(_) => return Err("OpenCode speech normalizer timed out".to_owned()),
    };
    let mut cleanup = SessionCleanup::new(
        client.clone(),
        base.to_owned(),
        password.to_owned(),
        session_id.clone(),
    );
    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
    let result = tokio::time::timeout(
        remaining,
        run_speech_session(&client, base, password, &session_id, input),
    )
    .await;
    match result {
        Ok(Ok(normalized)) => {
            // Success path may await the quick cleanup so the session is gone
            // before the response is returned.
            cleanup.delete_now().await;
            Ok(normalized)
        }
        Ok(Err(error)) => {
            // Do not spend the caller's error-response budget on cleanup:
            // dropping the armed guard spawns a detached best-effort DELETE.
            drop(cleanup);
            Err(error)
        }
        Err(_) => {
            // Timeout: hand cleanup to the drop guard's detached task so the
            // caller gets the upstream error right at the deadline.
            drop(cleanup);
            Err("OpenCode speech normalizer timed out".to_owned())
        }
    }
}

async fn create_speech_session(
    client: &reqwest::Client,
    base: &str,
    password: &str,
    workspace: &Path,
) -> Result<String, String> {
    let body = rules::speech_session_body(workspace);
    let response = client
        .post(format!("{base}/api/session"))
        .basic_auth(OPENCODE_USERNAME, Some(password))
        .json(&body)
        .send()
        .await
        .map_err(|error| request_error("session create", &error))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("OpenCode speech session create failed ({status})"));
    }
    let raw = response
        .text()
        .await
        .map_err(|error| request_error("session create", &error))?;
    let value: Value = serde_json::from_str(&raw)
        .map_err(|_| "OpenCode speech session create returned invalid JSON".to_owned())?;
    rules::parse_created_session_id(&value)
        .filter(|id| !id.trim().is_empty())
        .ok_or_else(|| "OpenCode speech session create returned no id".to_owned())
}

async fn run_speech_session(
    client: &reqwest::Client,
    base: &str,
    password: &str,
    session_id: &str,
    input: &str,
) -> Result<String, String> {
    let response = client
        .post(format!("{base}/api/session/{session_id}/prompt"))
        .basic_auth(OPENCODE_USERNAME, Some(password))
        .json(&serde_json::json!({ "text": input }))
        .send()
        .await
        .map_err(|error| request_error("prompt", &error))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("OpenCode speech prompt failed ({status})"));
    }
    let _ = response.bytes().await;

    let response = client
        .post(format!("{base}/api/experimental/session/{session_id}/wait"))
        .basic_auth(OPENCODE_USERNAME, Some(password))
        .json(&serde_json::json!({}))
        .send()
        .await
        .map_err(|error| request_error("wait", &error))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("OpenCode speech wait failed ({status})"));
    }
    let _ = response.bytes().await;

    let response = client
        .get(format!(
            "{base}/api/session/{session_id}/message?order=asc&limit=50"
        ))
        .basic_auth(OPENCODE_USERNAME, Some(password))
        .send()
        .await
        .map_err(|error| request_error("messages", &error))?;
    let status = response.status();
    let raw = response
        .text()
        .await
        .map_err(|error| request_error("messages", &error))?;
    if !status.is_success() {
        return Err(format!("OpenCode speech messages failed ({status})"));
    }
    rules::parse_last_assistant_text(&raw)
        .ok_or_else(|| "OpenCode speech normalizer returned no assistant text".to_owned())
}

fn request_error(stage: &str, error: &reqwest::Error) -> String {
    if error.is_timeout() {
        format!("OpenCode speech {stage} timed out")
    } else if error.is_connect() {
        format!("OpenCode speech {stage}: could not connect")
    } else {
        format!("OpenCode speech {stage} request failed")
    }
}

/// Best-effort session cleanup that also runs on cancellation: if the request
/// future is dropped mid-flight, `Drop` spawns a detached delete.
struct SessionCleanup {
    client: reqwest::Client,
    base: String,
    password: String,
    session_id: Option<String>,
}

impl SessionCleanup {
    fn new(client: reqwest::Client, base: String, password: String, session_id: String) -> Self {
        Self {
            client,
            base,
            password,
            session_id: Some(session_id),
        }
    }

    async fn delete_now(&mut self) {
        let Some(session_id) = self.session_id.clone() else {
            return;
        };
        let _ =
            delete_session_best_effort(&self.client, &self.base, &self.password, &session_id).await;
        self.session_id = None;
    }
}

impl Drop for SessionCleanup {
    fn drop(&mut self) {
        let Some(session_id) = self.session_id.take() else {
            return;
        };
        let client = self.client.clone();
        let base = self.base.clone();
        let password = self.password.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let _ = delete_session_best_effort(&client, &base, &password, &session_id).await;
            });
        }
    }
}

async fn delete_session_best_effort(
    client: &reqwest::Client,
    base: &str,
    password: &str,
    session_id: &str,
) -> Result<(), String> {
    let response = client
        .delete(format!("{base}/api/session/{session_id}"))
        .basic_auth(OPENCODE_USERNAME, Some(password))
        .timeout(Duration::from_secs(2))
        .send()
        .await
        .map_err(|error| request_error("session delete", &error))?;
    let status = response.status();
    if !status.is_success() && status != reqwest::StatusCode::NOT_FOUND {
        return Err(format!("OpenCode speech session delete failed ({status})"));
    }
    Ok(())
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

#[cfg(test)]
mod speech_tests {
    use std::sync::Mutex;
    use std::time::Instant;

    use axum::Json;
    use axum::Router;
    use axum::extract::{Path as AxumPath, State};
    use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
    use axum::http::{HeaderMap, StatusCode, Uri};
    use axum::response::{IntoResponse, Response};
    use axum::routing::{delete, get, post};
    use base64::Engine as _;
    use serde_json::{Value, json};
    use tokio::net::TcpListener;

    use super::*;

    const MOCK_ASSISTANT_TEXT: &str = "Great job! It's fifty percent done.";
    const MOCK_MESSAGES: &str = r#"{
      "data": [
        {"id":"m1","type":"user","text":"Great job! 🎉 It's 50% done."},
        {"id":"m2","type":"assistant","content":[
          {"type":"reasoning","text":"private chain of thought"},
          {"type":"text","text":"  Great job! It's fifty percent done.  "}
        ]},
        {"id":"m3","type":"idle","outcome":"succeeded"}
      ]
    }"#;

    #[derive(Debug, Clone)]
    struct MockCall {
        method: String,
        target: String,
        authorization: Option<String>,
        body: Option<Value>,
    }

    #[derive(Clone)]
    struct MockOpencode {
        calls: Arc<Mutex<Vec<MockCall>>>,
        create_status: StatusCode,
        create_body: &'static str,
        prompt_status: StatusCode,
        wait_status: StatusCode,
        wait_delay: Duration,
        messages_status: StatusCode,
        messages_body: &'static str,
        delete_status: StatusCode,
        delete_delay: Duration,
    }

    impl MockOpencode {
        fn new() -> Self {
            Self {
                calls: Arc::new(Mutex::new(Vec::new())),
                create_status: StatusCode::OK,
                create_body: r#"{"data":{"id":"ses_speech_mock"}}"#,
                prompt_status: StatusCode::OK,
                wait_status: StatusCode::NO_CONTENT,
                wait_delay: Duration::ZERO,
                messages_status: StatusCode::OK,
                messages_body: MOCK_MESSAGES,
                delete_status: StatusCode::NO_CONTENT,
                delete_delay: Duration::ZERO,
            }
        }

        fn calls(&self) -> Vec<MockCall> {
            self.calls.lock().unwrap().clone()
        }

        fn record(&self, method: &str, target: String, headers: &HeaderMap, body: Option<Value>) {
            let authorization = headers
                .get(AUTHORIZATION)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            self.calls.lock().unwrap().push(MockCall {
                method: method.to_owned(),
                target,
                authorization,
                body,
            });
        }
    }

    async fn mock_create(
        State(state): State<MockOpencode>,
        headers: HeaderMap,
        Json(body): Json<Value>,
    ) -> Response {
        state.record("POST", "/api/session".into(), &headers, Some(body));
        (
            state.create_status,
            [(CONTENT_TYPE, "application/json")],
            state.create_body,
        )
            .into_response()
    }

    async fn mock_prompt(
        State(state): State<MockOpencode>,
        AxumPath(id): AxumPath<String>,
        headers: HeaderMap,
        Json(body): Json<Value>,
    ) -> Response {
        state.record(
            "POST",
            format!("/api/session/{id}/prompt"),
            &headers,
            Some(body),
        );
        state.prompt_status.into_response()
    }

    async fn mock_wait(
        State(state): State<MockOpencode>,
        AxumPath(id): AxumPath<String>,
        headers: HeaderMap,
        Json(body): Json<Value>,
    ) -> Response {
        state.record(
            "POST",
            format!("/api/experimental/session/{id}/wait"),
            &headers,
            Some(body),
        );
        if !state.wait_delay.is_zero() {
            tokio::time::sleep(state.wait_delay).await;
        }
        state.wait_status.into_response()
    }

    async fn mock_messages(
        State(state): State<MockOpencode>,
        AxumPath(_id): AxumPath<String>,
        headers: HeaderMap,
        uri: Uri,
    ) -> Response {
        let target = uri
            .path_and_query()
            .map(|pq| pq.as_str().to_owned())
            .unwrap_or_default();
        state.record("GET", target, &headers, None);
        (
            state.messages_status,
            [(CONTENT_TYPE, "application/json")],
            state.messages_body,
        )
            .into_response()
    }

    async fn mock_delete(
        State(state): State<MockOpencode>,
        AxumPath(id): AxumPath<String>,
        headers: HeaderMap,
    ) -> Response {
        state.record("DELETE", format!("/api/session/{id}"), &headers, None);
        if !state.delete_delay.is_zero() {
            tokio::time::sleep(state.delete_delay).await;
        }
        state.delete_status.into_response()
    }

    async fn spawn_mock_opencode(state: MockOpencode) -> String {
        let app = Router::new()
            .route("/api/session", post(mock_create))
            .route("/api/session/{id}/prompt", post(mock_prompt))
            .route("/api/experimental/session/{id}/wait", post(mock_wait))
            .route("/api/session/{id}/message", get(mock_messages))
            .route("/api/session/{id}", delete(mock_delete))
            .with_state(state);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://{addr}")
    }

    fn basic_auth_header(password: &str) -> String {
        let encoded = base64::engine::general_purpose::STANDARD
            .encode(format!("{OPENCODE_USERNAME}:{password}"));
        format!("Basic {encoded}")
    }

    fn assert_all_authenticated(calls: &[MockCall], password: &str) {
        let expected = basic_auth_header(password);
        for call in calls {
            assert_eq!(
                call.authorization.as_deref(),
                Some(expected.as_str()),
                "missing/mismatched auth on {call:?}"
            );
        }
    }

    async fn wait_for_call(mock: &MockOpencode, predicate: impl Fn(&MockCall) -> bool) {
        for _ in 0..400 {
            if mock.calls().iter().any(&predicate) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("timed out waiting for mock call; saw {:?}", mock.calls());
    }

    #[tokio::test]
    async fn normalizes_speech_through_agent_session_and_cleans_up() {
        let mock = MockOpencode::new();
        let base = spawn_mock_opencode(mock.clone()).await;
        let input = "Great job! 🎉 It's 50% done.";

        let output = normalize_speech_with_opencode(
            &base,
            "pw",
            Path::new("/tmp/hippocompass-workspace"),
            input,
            Duration::from_secs(5),
        )
        .await
        .expect("normalization succeeds");

        assert_eq!(output, MOCK_ASSISTANT_TEXT);
        let calls = mock.calls();
        let targets: Vec<(&str, &str)> = calls
            .iter()
            .map(|call| (call.method.as_str(), call.target.as_str()))
            .collect();
        assert_eq!(
            targets,
            vec![
                ("POST", "/api/session"),
                ("POST", "/api/session/ses_speech_mock/prompt"),
                ("POST", "/api/experimental/session/ses_speech_mock/wait"),
                (
                    "GET",
                    "/api/session/ses_speech_mock/message?order=asc&limit=50"
                ),
                ("DELETE", "/api/session/ses_speech_mock"),
            ]
        );
        assert_all_authenticated(&calls, "pw");
        let create_body = calls[0].body.as_ref().unwrap();
        assert_eq!(create_body["title"], "Hippocompass speech");
        assert_eq!(create_body["agent"], "speech-normalizer");
        assert_eq!(
            create_body["location"]["directory"],
            "/tmp/hippocompass-workspace"
        );
        assert!(create_body.get("model").is_none());
        assert_eq!(calls[1].body, Some(json!({"text": input})));
        assert_eq!(calls[2].body, Some(json!({})));
    }

    #[tokio::test]
    async fn prompt_error_returns_err_and_still_deletes_session() {
        let mut mock = MockOpencode::new();
        mock.prompt_status = StatusCode::INTERNAL_SERVER_ERROR;
        let base = spawn_mock_opencode(mock.clone()).await;

        let error = normalize_speech_with_opencode(
            &base,
            "pw",
            Path::new("/tmp/ws"),
            "Hello",
            Duration::from_secs(5),
        )
        .await
        .expect_err("prompt failure must error");

        assert_eq!(
            error,
            "OpenCode speech prompt failed (500 Internal Server Error)"
        );
        // Error paths hand cleanup to the detached drop guard.
        wait_for_call(&mock, |call| call.method == "DELETE").await;
        let calls = mock.calls();
        let delete = calls.iter().find(|call| call.method == "DELETE").unwrap();
        assert_eq!(delete.target, "/api/session/ses_speech_mock");
        assert_all_authenticated(&calls, "pw");
    }

    #[tokio::test]
    async fn messages_error_returns_err_and_still_deletes_session() {
        let mut mock = MockOpencode::new();
        mock.messages_status = StatusCode::BAD_GATEWAY;
        let base = spawn_mock_opencode(mock.clone()).await;

        let error = normalize_speech_with_opencode(
            &base,
            "pw",
            Path::new("/tmp/ws"),
            "Hello",
            Duration::from_secs(5),
        )
        .await
        .expect_err("messages failure must error");

        assert_eq!(error, "OpenCode speech messages failed (502 Bad Gateway)");
        wait_for_call(&mock, |call| call.method == "DELETE").await;
        let calls = mock.calls();
        let delete = calls.iter().find(|call| call.method == "DELETE").unwrap();
        assert_eq!(delete.target, "/api/session/ses_speech_mock");
        assert_all_authenticated(&calls, "pw");
    }

    #[tokio::test]
    async fn create_failure_returns_err_without_delete() {
        let mut mock = MockOpencode::new();
        mock.create_status = StatusCode::INTERNAL_SERVER_ERROR;
        let base = spawn_mock_opencode(mock.clone()).await;

        let error = normalize_speech_with_opencode(
            &base,
            "pw",
            Path::new("/tmp/ws"),
            "Hello",
            Duration::from_secs(5),
        )
        .await
        .expect_err("create failure must error");

        assert_eq!(
            error,
            "OpenCode speech session create failed (500 Internal Server Error)"
        );
        let calls = mock.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].method, "POST");
        assert_eq!(calls[0].target, "/api/session");
        assert_all_authenticated(&calls, "pw");
    }

    #[tokio::test]
    async fn no_assistant_text_returns_err_and_deletes_session() {
        let mut mock = MockOpencode::new();
        mock.messages_body = r#"{"data":[
          {"id":"m1","type":"user","text":"hi"},
          {"id":"m2","type":"assistant","content":[{"type":"reasoning","text":"only thinking"}]},
          {"id":"m3","type":"idle"}
        ]}"#;
        let base = spawn_mock_opencode(mock.clone()).await;

        let error = normalize_speech_with_opencode(
            &base,
            "pw",
            Path::new("/tmp/ws"),
            "Hello",
            Duration::from_secs(5),
        )
        .await
        .expect_err("missing assistant text must error");

        assert_eq!(
            error,
            "OpenCode speech normalizer returned no assistant text"
        );
        wait_for_call(&mock, |call| call.method == "DELETE").await;
        let calls = mock.calls();
        let delete = calls.iter().find(|call| call.method == "DELETE").unwrap();
        assert_eq!(delete.target, "/api/session/ses_speech_mock");
    }

    #[tokio::test]
    async fn slow_wait_times_out_within_budget_even_when_delete_hangs() {
        let mut mock = MockOpencode::new();
        mock.wait_delay = Duration::from_secs(3);
        mock.delete_delay = Duration::from_secs(3);
        let base = spawn_mock_opencode(mock.clone()).await;

        let started = Instant::now();
        let error = normalize_speech_with_opencode(
            &base,
            "pw",
            Path::new("/tmp/ws"),
            "Hello",
            Duration::from_millis(150),
        )
        .await
        .expect_err("slow agent must time out");
        let elapsed = started.elapsed();

        assert_eq!(error, "OpenCode speech normalizer timed out");
        assert!(
            elapsed < Duration::from_secs(1),
            "timeout took too long (hung delete must be detached): {elapsed:?}"
        );
        wait_for_call(&mock, |call| call.method == "DELETE").await;
        let calls = mock.calls();
        let delete = calls.iter().find(|call| call.method == "DELETE").unwrap();
        assert_eq!(delete.target, "/api/session/ses_speech_mock");
        assert_all_authenticated(&calls, "pw");
    }

    #[tokio::test]
    async fn unreachable_server_returns_err() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let base = format!("http://{addr}");

        let started = Instant::now();
        let error = normalize_speech_with_opencode(
            &base,
            "pw",
            Path::new("/tmp/ws"),
            "Hello",
            Duration::from_millis(500),
        )
        .await
        .expect_err("unreachable server must error");

        assert!(
            error.starts_with("OpenCode speech session create"),
            "unexpected error: {error}"
        );
        assert!(started.elapsed() < Duration::from_millis(400));
    }

    #[tokio::test]
    async fn cancelled_request_still_deletes_session_via_drop_guard() {
        let mut mock = MockOpencode::new();
        mock.wait_delay = Duration::from_secs(3);
        let base = spawn_mock_opencode(mock.clone()).await;

        let handle = tokio::spawn({
            let base = base.clone();
            async move {
                normalize_speech_with_opencode(
                    &base,
                    "pw",
                    Path::new("/tmp/ws"),
                    "Hello",
                    Duration::from_secs(5),
                )
                .await
            }
        });
        wait_for_call(&mock, |call| call.target.ends_with("/wait")).await;
        handle.abort();
        let _ = handle.await;

        wait_for_call(&mock, |call| call.method == "DELETE").await;
        let calls = mock.calls();
        let delete = calls.iter().find(|call| call.method == "DELETE").unwrap();
        assert_eq!(delete.target, "/api/session/ses_speech_mock");
        assert_all_authenticated(&calls, "pw");
    }
}
