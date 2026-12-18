//! Pure authentication decisions: password checks, signed session tokens, and
//! credential string parsing. Time is always passed in by the shell.

use base64::Engine as _;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

pub const USERNAME: &str = "hippocompass";
pub const SESSION_COOKIE: &str = "hippocompass_session";
pub const SESSION_TTL_SECS: i64 = 400 * 24 * 60 * 60;
pub const PAIR_CODE_TTL_SECS: u64 = 300;
const SESSION_CONTEXT: &[u8] = b"hippocompass-session-v1:";

type HmacSha256 = Hmac<Sha256>;

pub fn session_expiry(now_unix: i64) -> i64 {
    now_unix.saturating_add(SESSION_TTL_SECS)
}

/// Constant-time password comparison using SHA-256 digests.
pub fn verify_password(candidate: &str, expected: &str) -> bool {
    constant_time_eq(
        &Sha256::digest(candidate.as_bytes()),
        &Sha256::digest(expected.as_bytes()),
    )
}

/// Create `<expiry>.<hex HMAC-SHA256>` signed with the server password.
pub fn issue_session(password: &str, expiry_unix: i64) -> String {
    let payload = expiry_unix.to_string();
    format!("{expiry_unix}.{}", sign(password, &payload))
}

/// Verify a session token at `now_unix`.
pub fn verify_session(password: &str, token: &str, now_unix: i64) -> bool {
    let Some((payload, signature)) = token.split_once('.') else {
        return false;
    };
    let Ok(expiry) = payload.parse::<i64>() else {
        return false;
    };
    if expiry < now_unix {
        return false;
    }
    constant_time_eq(sign(password, payload).as_bytes(), signature.as_bytes())
}

/// Accept either the password itself or a valid session token.
pub fn verify_secret(password: &str, secret: &str, now_unix: i64) -> bool {
    verify_password(secret, password) || verify_session(password, secret, now_unix)
}

fn sign(password: &str, payload: &str) -> String {
    let mut mac = HmacSha256::new_from_slice(password.as_bytes()).expect("HMAC accepts any key");
    mac.update(SESSION_CONTEXT);
    mac.update(payload.as_bytes());
    hex(&mac.finalize().into_bytes())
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

/// Parse an `Authorization: Basic ...` header value.
pub fn parse_basic_credentials(header: &str) -> Option<(String, String)> {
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

/// Extract a named cookie value from a `Cookie` header.
pub fn parse_cookie(header: &str, name: &str) -> Option<String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_survives_until_expiry_and_password_rotation_revokes_it() {
        let now = 1_000;
        let expiry = session_expiry(now);
        let token = issue_session("correct horse", expiry);
        assert!(verify_session("correct horse", &token, now));
        assert!(verify_secret("correct horse", &token, now));
        assert!(verify_secret("correct horse", "correct horse", now));
        assert!(!verify_secret("correct horse", "wrong", now));
        // Expired.
        assert!(!verify_session("correct horse", &token, expiry + 1));
        // Tampering.
        assert!(!verify_session(
            "correct horse",
            &format!("{expiry}.deadbeef"),
            now
        ));
        // Password rotation revokes.
        assert!(!verify_session("new secret", &token, now));
    }

    #[test]
    fn basic_and_cookie_parsing() {
        let encoded = base64::engine::general_purpose::STANDARD.encode("hippocompass:secret");
        assert_eq!(
            parse_basic_credentials(&format!("Basic {encoded}")),
            Some(("hippocompass".to_owned(), "secret".to_owned()))
        );
        assert_eq!(parse_basic_credentials("Bearer nope"), None);
        assert_eq!(
            parse_cookie("a=1; hippocompass_session=tok; b=2", SESSION_COOKIE),
            Some("tok".to_owned())
        );
        assert_eq!(parse_cookie("a=1", SESSION_COOKIE), None);
    }
}
