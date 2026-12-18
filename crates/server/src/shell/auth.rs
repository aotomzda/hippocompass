//! Imperative auth shell: password file/env loading, in-memory pairing-code
//! store, HTTP middleware/headers/cookies. Pure decisions live in
//! [`crate::core::auth`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::extract::{Path as AxumPath, Request, State};
use axum::http::header::{ACCEPT, AUTHORIZATION, COOKIE, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use uuid::Uuid;

use crate::AppState;
use crate::core::auth::{self as rules, PAIR_CODE_TTL_SECS, SESSION_TTL_SECS};

pub use crate::core::auth::{SESSION_COOKIE, USERNAME};
pub const ENV_PASSWORD: &str = "HIPPOCOMPASS_PASSWORD";
const PASSWORD_FILE: &str = "password";
const MAX_PAIR_CODES: usize = 1_000;

/// Runtime authentication state: password plus expiring pairing codes.
#[derive(Clone)]
pub struct AuthState {
    password: Arc<String>,
    pair_codes: Arc<Mutex<HashMap<String, Instant>>>,
}

impl AuthState {
    pub fn new(password: String) -> Self {
        Self {
            password: Arc::new(password),
            pair_codes: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn verify_password(&self, candidate: &str) -> bool {
        rules::verify_password(candidate, &self.password)
    }

    pub fn issue_session(&self) -> String {
        rules::issue_session(&self.password, rules::session_expiry(unix_now()))
    }

    pub fn verify_session(&self, token: &str) -> bool {
        rules::verify_session(&self.password, token, unix_now())
    }

    pub fn verify_secret(&self, secret: &str) -> bool {
        rules::verify_secret(&self.password, secret, unix_now())
    }

    /// Mint a one-time pairing code valid for [`PAIR_CODE_TTL_SECS`].
    pub fn issue_pair_code(&self) -> (String, u64) {
        let code = Uuid::new_v4().simple().to_string();
        let expires_at = Instant::now() + Duration::from_secs(PAIR_CODE_TTL_SECS);
        if let Ok(mut codes) = self.pair_codes.lock() {
            let now = Instant::now();
            codes.retain(|_, expiry| *expiry > now);
            if codes.len() >= MAX_PAIR_CODES
                && let Some(oldest) = codes
                    .iter()
                    .min_by_key(|(_, expiry)| **expiry)
                    .map(|(code, _)| code.clone())
            {
                codes.remove(&oldest);
            }
            codes.insert(code.clone(), expires_at);
        }
        (code, PAIR_CODE_TTL_SECS)
    }

    /// Consume a pairing code. Each code works once.
    pub fn consume_pair_code(&self, code: &str) -> bool {
        let Ok(mut codes) = self.pair_codes.lock() else {
            return false;
        };
        codes
            .remove(code)
            .is_some_and(|expiry| expiry > Instant::now())
    }
}

/// Resolve the server password: `HIPPOCOMPASS_PASSWORD` if set, else
/// `<data_dir>/password` (created with mode 0600 on first run).
pub fn resolve_password(data_dir: &Path) -> std::io::Result<String> {
    resolve_password_from_env(data_dir, std::env::var(ENV_PASSWORD).ok())
}

fn resolve_password_from_env(
    data_dir: &Path,
    env_password: Option<String>,
) -> std::io::Result<String> {
    if let Some(password) = env_password.filter(|p| !p.is_empty()) {
        return Ok(password);
    }
    let path = data_dir.join(PASSWORD_FILE);
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let trimmed = existing.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.to_owned());
        }
    }
    std::fs::create_dir_all(data_dir)?;
    let password = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    write_private_file(&path, format!("{password}\n").as_bytes())?;
    Ok(password)
}

fn write_private_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(path) {
        Ok(mut file) => file.write_all(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

/// Validate credentials from an Authorization header or session cookie.
pub fn is_authorized(auth: &AuthState, headers: &HeaderMap) -> bool {
    if let Some(cookie) = headers.get(COOKIE).and_then(|value| value.to_str().ok())
        && let Some(token) = rules::parse_cookie(cookie, SESSION_COOKIE)
        && auth.verify_session(&token)
    {
        return true;
    }
    if let Some(header) = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        && let Some((username, secret)) = rules::parse_basic_credentials(header)
        && username == USERNAME
    {
        return auth.verify_secret(&secret);
    }
    false
}

/// Axum middleware requiring auth for protected routes.
pub async fn require_auth(State(state): State<AppState>, request: Request, next: Next) -> Response {
    if is_authorized(&state.auth, request.headers()) {
        next.run(request).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Authentication required" })),
        )
            .into_response()
    }
}

#[derive(Deserialize)]
pub struct LoginRequest {
    password: String,
}

/// `POST /api/auth` — password sign-in for the web UI, sets a session cookie.
pub async fn login(State(state): State<AppState>, Json(payload): Json<LoginRequest>) -> Response {
    if !state.auth.verify_password(&payload.password) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "Invalid password" })),
        )
            .into_response();
    }
    session_cookie_response(state.auth.issue_session())
}

/// `POST /api/auth/logout` — clears the session cookie.
pub async fn logout() -> Response {
    let cookie = format!("{SESSION_COOKIE}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0");
    let mut response = StatusCode::NO_CONTENT.into_response();
    if let Ok(value) = HeaderValue::from_str(&cookie) {
        response.headers_mut().insert(SET_COOKIE, value);
    }
    response
}

#[derive(serde::Serialize)]
pub struct PairResponse {
    pub code: String,
    pub expires_in: u64,
}

/// `POST /api/pair` — mint a one-time pairing code (authenticated).
pub async fn issue_pair(State(state): State<AppState>) -> Json<PairResponse> {
    let (code, expires_in) = state.auth.issue_pair_code();
    Json(PairResponse { code, expires_in })
}

/// `GET /auth/connect/{code}` — redeem a pairing link.
pub async fn connect_code(
    State(state): State<AppState>,
    AxumPath(code): AxumPath<String>,
    headers: HeaderMap,
) -> Response {
    if !state.auth.consume_pair_code(&code) {
        if wants_json(&headers) {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": "Pairing link expired or already used" })),
            )
                .into_response();
        }
        return (
            StatusCode::UNAUTHORIZED,
            "Pairing link expired or already used. Run `hippocompass-server pair` to get a new one.\n",
        )
            .into_response();
    }
    let token = state.auth.issue_session();
    if wants_json(&headers) {
        return Json(serde_json::json!({ "token": token })).into_response();
    }
    let mut response = Redirect::to("/").into_response();
    if let Ok(value) = HeaderValue::from_str(&session_cookie(&token)) {
        response.headers_mut().insert(SET_COOKIE, value);
    }
    response
}

fn session_cookie_response(token: String) -> Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    if let Ok(value) = HeaderValue::from_str(&session_cookie(&token)) {
        response.headers_mut().insert(SET_COOKIE, value);
    }
    response
}

fn session_cookie(token: &str) -> String {
    format!("{SESSION_COOKIE}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={SESSION_TTL_SECS}")
}

fn wants_json(headers: &HeaderMap) -> bool {
    headers
        .get(ACCEPT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.contains("application/json"))
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

/// Default data directory (`HIPPOCOMPASS_DATA_DIR`, `$XDG_DATA_HOME/hippocompass`,
/// or `~/.local/share/hippocompass`).
pub fn data_dir() -> PathBuf {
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use base64::Engine as _;

    #[test]
    fn pairing_codes_are_single_use() {
        let auth = AuthState::new("pw".into());
        let (code, ttl) = auth.issue_pair_code();
        assert_eq!(ttl, 300);
        assert!(auth.consume_pair_code(&code));
        assert!(!auth.consume_pair_code(&code));
    }

    #[test]
    fn password_file_is_created_and_reused() {
        let dir = std::env::temp_dir().join(format!("hippocompass-auth-{}", Uuid::new_v4()));
        let first = resolve_password_from_env(&dir, None).unwrap();
        let second = resolve_password_from_env(&dir, None).unwrap();
        assert_eq!(first, second);
        assert!(first.len() >= 64);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join(PASSWORD_FILE))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn authorized_from_cookie_or_basic() {
        let auth = AuthState::new("test-password".into());
        assert!(!is_authorized(&auth, &HeaderMap::new()));
        let token = auth.issue_session();
        let mut headers = HeaderMap::new();
        headers.insert(
            COOKIE,
            HeaderValue::from_str(&format!("{SESSION_COOKIE}={token}")).unwrap(),
        );
        assert!(is_authorized(&auth, &headers));

        let mut basic = HeaderMap::new();
        let encoded =
            base64::engine::general_purpose::STANDARD.encode("hippocompass:test-password");
        basic.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&format!("Basic {encoded}")).unwrap(),
        );
        assert!(is_authorized(&auth, &basic));
    }
}
