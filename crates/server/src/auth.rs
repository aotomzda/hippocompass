//! Local authentication, signed sessions, and one-time pairing codes.
//!
//! Modeled on OpenCode's local daemon auth:
//! - a server password (from `HIPPOCOMPASS_PASSWORD` or `<data>/password`, 0600)
//! - HTTP Basic auth (`hippocompass:<password-or-session-token>`) for API clients
//! - HttpOnly session cookie for the web UI
//! - session tokens `<expiry>.<HMAC-SHA256>` signed with the password, so rotating
//!   the password revokes every paired session
//! - one-time pairing codes with a 5-minute TTL, redeemed at `/auth/connect/{code}`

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
use base64::Engine as _;
use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::AppState;

pub const USERNAME: &str = "hippocompass";
pub const SESSION_COOKIE: &str = "hippocompass_session";
pub const SESSION_TTL_SECS: i64 = 400 * 24 * 60 * 60;
pub const PAIR_CODE_TTL_SECS: u64 = 300;
pub const ENV_PASSWORD: &str = "HIPPOCOMPASS_PASSWORD";
const PASSWORD_FILE: &str = "password";
const MAX_PAIR_CODES: usize = 1_000;
const SESSION_CONTEXT: &[u8] = b"hippocompass-session-v1:";

type HmacSha256 = Hmac<Sha256>;

/// Shared authentication state kept in [`AppState`].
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

    /// Constant-time password check (compare SHA-256 digests).
    pub fn verify_password(&self, candidate: &str) -> bool {
        constant_time_eq(
            &Sha256::digest(candidate.as_bytes()),
            &Sha256::digest(self.password.as_bytes()),
        )
    }

    /// Create a session token `<expiry_unix>.<hex_hmac>` valid for 400 days.
    pub fn issue_session(&self) -> String {
        let expiry = unix_now() + SESSION_TTL_SECS;
        let payload = expiry.to_string();
        let signature = self.sign(&payload);
        format!("{expiry}.{signature}")
    }

    /// Accept either the server password itself or a valid session token.
    pub fn verify_secret(&self, secret: &str) -> bool {
        self.verify_password(secret) || self.verify_session(secret)
    }

    pub fn verify_session(&self, token: &str) -> bool {
        let Some((payload, signature)) = token.split_once('.') else {
            return false;
        };
        let Ok(expiry) = payload.parse::<i64>() else {
            return false;
        };
        if expiry < unix_now() {
            return false;
        }
        constant_time_eq(self.sign(payload).as_bytes(), signature.as_bytes())
    }

    fn sign(&self, payload: &str) -> String {
        let mut mac =
            HmacSha256::new_from_slice(self.password.as_bytes()).expect("HMAC accepts any key");
        mac.update(SESSION_CONTEXT);
        mac.update(payload.as_bytes());
        hex(&mac.finalize().into_bytes())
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
        // Another process created it concurrently; keep its value.
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

/// Extract and validate credentials from an Authorization header or session cookie.
pub fn is_authorized(auth: &AuthState, headers: &HeaderMap) -> bool {
    if let Some(token) = cookie_value(headers, SESSION_COOKIE)
        && auth.verify_session(&token)
    {
        return true;
    }
    if let Some((username, secret)) = basic_credentials(headers)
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
///
/// Browsers get a session cookie and are redirected to the web UI; clients that
/// ask for `Accept: application/json` receive `{ "token": ... }`.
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
    let cookie = session_cookie(&token);
    let mut response = Redirect::to("/").into_response();
    if let Ok(value) = HeaderValue::from_str(&cookie) {
        response.headers_mut().insert(SET_COOKIE, value);
    }
    response
}

fn session_cookie_response(token: String) -> Response {
    let cookie = session_cookie(&token);
    let mut response = StatusCode::NO_CONTENT.into_response();
    if let Ok(value) = HeaderValue::from_str(&cookie) {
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

fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let header = headers.get(COOKIE)?.to_str().ok()?;
    for part in header.split(';') {
        let part = part.trim();
        if let Some((key, value)) = part.split_once('=')
            && key.trim() == name
        {
            return Some(value.trim().to_owned());
        }
    }
    None
}

fn basic_credentials(headers: &HeaderMap) -> Option<(String, String)> {
    let header = headers.get(AUTHORIZATION)?.to_str().ok()?;
    let (scheme, encoded) = header.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("basic") {
        return None;
    }
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .ok()?;
    let text = String::from_utf8(decoded).ok()?;
    let (username, secret) = text.split_once(':')?;
    Some((username.to_owned(), secret.to_owned()))
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.iter()
        .zip(right.iter())
        .fold(0u8, |acc, (a, b)| acc | (a ^ b))
        == 0
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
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

    #[test]
    fn session_survives_until_expiry_and_password_rotation_revokes_it() {
        let auth = AuthState::new("correct horse".into());
        let token = auth.issue_session();
        assert!(auth.verify_session(&token));
        assert!(auth.verify_secret(&token));
        assert!(auth.verify_secret("correct horse"));
        assert!(!auth.verify_secret("wrong"));

        // Tampering is rejected.
        let mut parts = token.split('.');
        let expiry = parts.next().unwrap().to_owned();
        let forged = format!("{expiry}.deadbeef");
        assert!(!auth.verify_session(&forged));

        // Rotating the password invalidates existing sessions.
        let rotated = AuthState::new("new secret".into());
        assert!(!rotated.verify_session(&token));
    }

    #[test]
    fn pairing_codes_are_single_use() {
        let auth = AuthState::new("pw".into());
        let (code, ttl) = auth.issue_pair_code();
        assert_eq!(ttl, 300);
        assert!(auth.consume_pair_code(&code));
        assert!(!auth.consume_pair_code(&code));
    }

    #[test]
    fn basic_credentials_parse_username_and_secret() {
        let encoded = base64::engine::general_purpose::STANDARD.encode("hippocompass:secret");
        let mut headers = HeaderMap::new();
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&format!("Basic {encoded}")).unwrap(),
        );
        assert_eq!(
            basic_credentials(&headers),
            Some(("hippocompass".to_owned(), "secret".to_owned()))
        );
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
}
