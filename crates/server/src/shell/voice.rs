//! Voxtype shell adapter: in-memory memfd WAV handoff (temp-WAV fallback on
//! non-Linux), subprocess execution, and cleanup. Kokoro read-aloud proxy:
//! live voice catalog, normalized speech synthesis, and cached voice previews.
//! Output parsing and request bodies are pure in [`crate::core::voice`].

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::response::Response;
use hippocompass_core::TranscriptResponse;
use hippocompass_core::voice::{
    DEFAULT_SPEECH_VOICE, VoiceCatalog, build_voice_catalog, preview_version,
};
use serde::Deserialize;

use crate::AppState;
use crate::core::speech as speech_rules;
use crate::core::voice as rules;
#[cfg(not(target_os = "linux"))]
use crate::shell::auth;
use crate::shell::error::AppError;
use crate::shell::opencode;
use crate::shell::preview::PreviewCache;

/// Transcribe a 16 kHz mono WAV recording using `voxtype transcribe`.
pub async fn transcribe_wav(wav: Vec<u8>) -> Result<String, AppError> {
    if wav.is_empty() {
        return Err(AppError::BadRequest("empty audio body".to_owned()));
    }
    if wav.len() > 32 * 1024 * 1024 {
        return Err(AppError::BadRequest(
            "audio recording is too large".to_owned(),
        ));
    }
    transcribe_bytes(wav).await
}

/// Hand the WAV to `voxtype transcribe` via an anonymous RAM-backed memfd
/// exposed as `/proc/self/fd/<fd>`; the fd is inherited by the child.
#[cfg(target_os = "linux")]
async fn transcribe_bytes(wav: Vec<u8>) -> Result<String, AppError> {
    use std::os::fd::AsRawFd;

    let file = write_memfd(&wav)?;
    // The memfd now owns the bytes; release the request buffer.
    drop(wav);
    let path = format!("/proc/self/fd/{}", file.as_raw_fd());
    let result = tokio::task::spawn_blocking(move || {
        let result = run_voxtype(Path::new(&path));
        // Keep the memfd alive for the whole child run, then free it.
        drop(file);
        result
    })
    .await;
    map_result(result)
}

/// Fallback for non-Linux hosts: write a short-lived temp WAV under the data
/// directory and delete it after `voxtype transcribe` exits.
#[cfg(not(target_os = "linux"))]
async fn transcribe_bytes(wav: Vec<u8>) -> Result<String, AppError> {
    let dir = auth::data_dir().join("tmp");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("voice-{}.wav", uuid::Uuid::new_v4().simple()));
    std::fs::write(&path, &wav)?;
    // The temp file now owns the bytes; release the request buffer.
    drop(wav);
    let result = tokio::task::spawn_blocking(move || {
        let result = run_voxtype(&path);
        let _ = std::fs::remove_file(&path);
        result
    })
    .await;
    map_result(result)
}

#[cfg(target_os = "linux")]
fn write_memfd(bytes: &[u8]) -> std::io::Result<std::fs::File> {
    use std::io::{Seek, SeekFrom, Write};
    use std::os::fd::FromRawFd;

    // `flags = 0` intentionally omits `MFD_CLOEXEC` so the child inherits the
    // fd; `name` is only a diagnostic label, never a filesystem path.
    let name = c"hippocompass-voice.wav";
    // SAFETY: `name` is a valid NUL-terminated C string.
    let fd = unsafe { libc::memfd_create(name.as_ptr(), 0) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `fd` is a fresh, owned descriptor returned by `memfd_create`.
    let mut file = unsafe { std::fs::File::from_raw_fd(fd) };
    file.write_all(bytes)?;
    file.seek(SeekFrom::Start(0))?;
    Ok(file)
}

fn map_result(
    result: Result<Result<String, String>, tokio::task::JoinError>,
) -> Result<String, AppError> {
    match result {
        Ok(Ok(text)) => Ok(text),
        Ok(Err(message)) => Err(AppError::Upstream(message)),
        Err(join) => Err(AppError::Upstream(format!("voxtype worker failed: {join}"))),
    }
}

fn run_voxtype(path: &Path) -> Result<String, String> {
    let output = Command::new("voxtype")
        .args(["transcribe"])
        .arg(path)
        .output();
    let output = output.map_err(|error| {
        format!("could not run `voxtype transcribe` ({error}). Is Voxtype installed?")
    })?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    if !output.status.success() {
        let message = if stderr.trim().is_empty() {
            stdout.trim().to_owned()
        } else {
            stderr.trim().lines().last().unwrap_or("").to_owned()
        };
        return Err(format!("voxtype transcribe failed: {message}"));
    }
    Ok(rules::parse_voxtype_output(&stdout))
}

pub async fn transcribe_endpoint(body: Bytes) -> Result<Json<TranscriptResponse>, AppError> {
    let text = transcribe_wav(body.to_vec()).await?;
    Ok(Json(TranscriptResponse { text }))
}

// ---------------------------------------------------------------------------
// Read-aloud proxy (Kokoro TTS, in-memory WAV) + live voices + preview cache
// ---------------------------------------------------------------------------

const SPEECH_TIMEOUT: Duration = Duration::from_secs(60);
/// Kokoro voices listing timeout for catalog, speech voice validation, and
/// preview validation.
pub const KOKORO_VOICES_TIMEOUT: Duration = Duration::from_secs(5);
const SPEECH_ERROR_MAX_CHARS: usize = 300;

/// Response header reporting preview cache status (`hit` or `miss`).
pub const PREVIEW_CACHE_HEADER: &str = "x-hippocompass-preview-cache";
/// Response header reporting the preview version used as the cache key.
pub const PREVIEW_VERSION_HEADER: &str = "x-hippocompass-preview-version";

/// JSON body for `POST /api/voice/speech`.
#[derive(Debug, Deserialize)]
pub struct SpeechRequest {
    pub text: String,
    #[serde(default)]
    pub voice: Option<String>,
}

/// JSON body for `POST /api/voice/preview`.
#[derive(Debug, Deserialize)]
pub struct VoicePreviewRequest {
    pub voice: String,
}

/// Explicit OpenCode connection details for one read-aloud request. Tests use
/// this to inject mock or unreachable servers without touching process env;
/// production passes `None` so [`opencode::normalize_speech`] discovers the
/// running OpenCode service.
#[derive(Clone, Copy)]
struct OpencodeSpeechConfig<'a> {
    base_url: &'a str,
    password: &'a str,
    workspace: &'a Path,
    timeout: Duration,
}

/// `GET /api/voice/voices`: live labeled catalog of Kokoro voices, the default
/// voice, and the deterministic preview version for the loaded model.
pub async fn voices_endpoint() -> Result<Json<VoiceCatalog>, AppError> {
    let url = hippocompass_services::Endpoints::from_env().voices_url();
    Ok(Json(voices_with_url(&url).await?))
}

async fn voices_with_url(voices_url: &str) -> Result<VoiceCatalog, AppError> {
    let (model, ids) = fetch_voices(voices_url).await?;
    let version = preview_version(&model);
    Ok(build_voice_catalog(DEFAULT_SPEECH_VOICE, &version, &ids))
}

/// Validate text, normalize it into natural spoken words, synthesize with
/// Kokoro (default voice or a live-validated explicit voice), and stream the
/// WAV bytes back entirely from memory.
pub async fn speech_endpoint(Json(request): Json<SpeechRequest>) -> Result<Response, AppError> {
    let endpoints = hippocompass_services::Endpoints::from_env();
    speech_with_urls_and_normalizer(
        &endpoints.speech_url(),
        &endpoints.voices_url(),
        None,
        request,
    )
    .await
}

/// Same as [`speech_endpoint`] with explicit Kokoro speech/voices URLs and
/// optional OpenCode normalization settings (tests inject mocks; `None` uses
/// service discovery).
async fn speech_with_urls_and_normalizer(
    speech_url: &str,
    voices_url: &str,
    opencode: Option<OpencodeSpeechConfig<'_>>,
    request: SpeechRequest,
) -> Result<Response, AppError> {
    let input = rules::speech_input(&request.text)
        .map_err(|error| AppError::BadRequest(error.to_string()))?;
    let voice = resolve_speech_voice(voices_url, request.voice.as_deref()).await?;
    let normalized = normalize_for_speech(input, opencode).await?;
    let bytes = fetch_speech(speech_url, &normalized, &voice).await?;
    Ok(speech_response(bytes))
}

/// Resolve the voice for a speech request before any OpenCode/Kokoro synthesis:
/// an omitted voice uses the default voice without a voices fetch; an explicit
/// voice is syntax-validated first (no network), then checked against Kokoro's
/// live voice list.
async fn resolve_speech_voice(
    voices_url: &str,
    requested: Option<&str>,
) -> Result<String, AppError> {
    let Some(raw) = requested else {
        return Ok(DEFAULT_SPEECH_VOICE.to_owned());
    };
    let voice = rules::validate_voice_id(raw).map_err(AppError::BadRequest)?;
    let (_model, ids) = fetch_voices(voices_url).await?;
    if !ids.iter().any(|id| id == voice) {
        return Err(AppError::BadRequest(rules::unknown_voice_message(voice)));
    }
    Ok(voice.to_owned())
}

/// `POST /api/voice/preview`: synthesize (or serve from cache) the fixed
/// preview phrase directly through Kokoro, bypassing OpenCode entirely.
pub async fn preview_endpoint(
    State(state): State<AppState>,
    Json(request): Json<VoicePreviewRequest>,
) -> Result<Response, AppError> {
    let endpoints = hippocompass_services::Endpoints::from_env();
    preview_with_urls(
        &state.preview,
        &endpoints.speech_url(),
        &endpoints.voices_url(),
        &request.voice,
    )
    .await
}

async fn preview_with_urls(
    preview_cache: &PreviewCache,
    speech_url: &str,
    voices_url: &str,
    raw_voice: &str,
) -> Result<Response, AppError> {
    let voice = rules::validate_voice_id(raw_voice).map_err(AppError::BadRequest)?;
    let (model, ids) = fetch_voices(voices_url).await?;
    if !ids.iter().any(|id| id == voice) {
        return Err(AppError::BadRequest(rules::unknown_voice_message(voice)));
    }
    let version = preview_version(&model);
    let voice_key = voice.to_owned();
    let speech_url_owned = speech_url.to_owned();
    let voice_owned = voice_key.clone();
    let (bytes, hit) = preview_cache
        .get_or_synth(&voice_key, &version, move || async move {
            synthesize_preview(&speech_url_owned, &voice_owned).await
        })
        .await
        .map_err(AppError::Upstream)?;
    Ok(preview_response(bytes, hit, &version))
}

/// Synthesize the fixed preview phrase directly through Kokoro (no OpenCode,
/// no normalizer). Failures are returned as plain messages for the cache not to
/// retain.
async fn synthesize_preview(speech_url: &str, voice: &str) -> Result<Vec<u8>, String> {
    let body = rules::preview_request(voice);
    match post_kokoro_speech(speech_url, &body).await {
        Ok(bytes) => Ok(bytes.to_vec()),
        Err(error) => Err(app_error_message(error)),
    }
}

fn app_error_message(error: AppError) -> String {
    match error {
        AppError::Upstream(message)
        | AppError::BadRequest(message)
        | AppError::NotFound(message) => message,
        other => other.to_string(),
    }
}

#[derive(Debug, Deserialize)]
struct KokoroVoicesResponse {
    model: String,
    voices: Vec<String>,
}

/// Fetch Kokoro's live model label and loaded voice ids (sorted, deduped,
/// non-empty). Any network, status, malformed response, or empty-list failure
/// maps to a 502 upstream error.
async fn fetch_voices(voices_url: &str) -> Result<(String, Vec<String>), AppError> {
    let client = reqwest::Client::builder()
        .timeout(KOKORO_VOICES_TIMEOUT)
        .build()
        .map_err(|error| {
            AppError::Upstream(format!("Could not create Kokoro TTS HTTP client: {error}"))
        })?;
    let response = client.get(voices_url).send().await.map_err(|error| {
        AppError::Upstream(format!(
            "Could not reach Kokoro TTS service at {voices_url}: {error}. \
             Set HIPPOCOMPASS_KOKORO_URL if Kokoro runs elsewhere."
        ))
    })?;
    let status = response.status();
    if !status.is_success() {
        let raw = response.text().await.unwrap_or_default();
        let message = compact_body(&raw);
        let message = if message.is_empty() {
            "no error details".to_owned()
        } else {
            message
        };
        return Err(AppError::Upstream(format!(
            "Kokoro TTS voices failed ({status}): {message}"
        )));
    }
    let raw = response.text().await.map_err(|error| {
        AppError::Upstream(format!(
            "Could not read Kokoro TTS voices response: {error}"
        ))
    })?;
    let parsed: KokoroVoicesResponse = serde_json::from_str(&raw).map_err(|error| {
        AppError::Upstream(format!(
            "Kokoro TTS voices failed: malformed response: {error}"
        ))
    })?;
    let model = parsed.model.trim().to_owned();
    if model.is_empty() {
        return Err(AppError::Upstream(
            "Kokoro TTS voices failed: response missing model".to_owned(),
        ));
    }
    let ids: BTreeSet<String> = parsed
        .voices
        .into_iter()
        .map(|id| id.trim().to_owned())
        .filter(|id| !id.is_empty())
        .collect();
    if ids.is_empty() {
        return Err(AppError::Upstream(
            "Kokoro TTS returned no voices".to_owned(),
        ));
    }
    Ok((model, ids.into_iter().collect()))
}

/// Rewrite validated read-aloud input into natural spoken words before TTS by
/// asking the project-local OpenCode `speech-normalizer` agent (free
/// `opencode-go/beam-contributor` model via agent frontmatter). The agent
/// performs all rewriting; this function only trims the returned spoken text,
/// caps it at `SPEECH_MAX_CHARS`, maps OpenCode failures to an upstream error
/// (so no audio plays), and rejects empty replies with a 400 error. No
/// rule-based text rewriting is performed.
async fn normalize_for_speech(
    input: &str,
    opencode: Option<OpencodeSpeechConfig<'_>>,
) -> Result<String, AppError> {
    let opencode_result = match opencode {
        Some(cfg) => {
            opencode::normalize_speech_with_opencode(
                cfg.base_url,
                cfg.password,
                cfg.workspace,
                input,
                cfg.timeout,
            )
            .await
        }
        None => opencode::normalize_speech(input).await,
    };
    let spoken = match opencode_result {
        Ok(text) => text,
        Err(reason) => {
            return Err(AppError::Upstream(format!(
                "Speech normalization failed: {reason}"
            )));
        }
    };
    let trimmed = spoken.trim();
    if trimmed.is_empty() {
        return Err(AppError::BadRequest(
            "speech text has no speakable content".to_owned(),
        ));
    }
    let capped = speech_rules::truncate_speech(trimmed, rules::SPEECH_MAX_CHARS).trim();
    if capped.is_empty() {
        return Err(AppError::BadRequest(
            "speech text has no speakable content".to_owned(),
        ));
    }
    Ok(capped.to_owned())
}

/// POST the speech request to Kokoro and return the WAV bytes held in memory.
async fn fetch_speech(kokoro_url: &str, text: &str, voice: &str) -> Result<Bytes, AppError> {
    // Defensive re-validation: rejects empty/oversized input before any I/O.
    let input =
        rules::speech_input(text).map_err(|error| AppError::BadRequest(error.to_string()))?;
    let body = rules::speech_request_body(input, voice);
    post_kokoro_speech(kokoro_url, &body).await
}

async fn post_kokoro_speech(kokoro_url: &str, body: &serde_json::Value) -> Result<Bytes, AppError> {
    let client = reqwest::Client::builder()
        .timeout(SPEECH_TIMEOUT)
        .build()
        .map_err(|error| {
            AppError::Upstream(format!("Could not create Kokoro TTS HTTP client: {error}"))
        })?;
    let response = client
        .post(kokoro_url)
        .json(body)
        .send()
        .await
        .map_err(|error| {
            AppError::Upstream(format!(
                "Could not reach Kokoro TTS service at {kokoro_url}: {error}. \
                 Set HIPPOCOMPASS_KOKORO_URL if Kokoro runs elsewhere."
            ))
        })?;
    let status = response.status();
    if !status.is_success() {
        let raw = response.text().await.unwrap_or_default();
        let message = compact_body(&raw);
        let message = if message.is_empty() {
            "no error details".to_owned()
        } else {
            message
        };
        return Err(AppError::Upstream(format!(
            "Kokoro TTS failed ({status}): {message}"
        )));
    }
    let bytes = response.bytes().await.map_err(|error| {
        AppError::Upstream(format!("Could not read Kokoro TTS audio response: {error}"))
    })?;
    if bytes.is_empty() {
        return Err(AppError::Upstream(
            "Kokoro TTS returned no audio".to_owned(),
        ));
    }
    Ok(bytes)
}

/// Build a `200 audio/wav` response from in-memory bytes; the buffer is dropped
/// with the response body after the client has consumed it. Speech responses
/// are never cached and never touch the preview cache.
fn speech_response(bytes: Bytes) -> Response {
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = StatusCode::OK;
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("audio/wav"));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// Build a `200 audio/wav` preview response with cache status/version headers.
fn preview_response(bytes: Vec<u8>, hit: bool, version: &str) -> Response {
    let mut response = Response::new(Body::from(Bytes::from(bytes)));
    *response.status_mut() = StatusCode::OK;
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("audio/wav"));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        HeaderName::from_static(PREVIEW_CACHE_HEADER),
        HeaderValue::from_static(if hit { "hit" } else { "miss" }),
    );
    headers.insert(
        HeaderName::from_static(PREVIEW_VERSION_HEADER),
        HeaderValue::from_str(version).unwrap_or_else(|_| HeaderValue::from_static("unknown")),
    );
    response
}

/// Collapse an upstream error body to a compact single-line message so large
/// HTML error pages never leak into the client transcript notice.
fn compact_body(body: &str) -> String {
    let collapsed = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= SPEECH_ERROR_MAX_CHARS {
        return collapsed;
    }
    let mut truncated: String = collapsed.chars().take(SPEECH_ERROR_MAX_CHARS).collect();
    truncated.push('…');
    truncated
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::io::Read;
    use std::os::fd::AsRawFd;
    use std::process::Command;

    use super::*;

    fn read_via_proc_self_fd(fd: i32) -> Vec<u8> {
        let mut bytes = Vec::new();
        std::fs::File::open(format!("/proc/self/fd/{fd}"))
            .expect("open /proc/self/fd")
            .read_to_end(&mut bytes)
            .expect("read memfd");
        bytes
    }

    #[test]
    fn memfd_round_trips_bytes_and_resets_offset() {
        let payload = b"RIFF\0\0\0\0WAVEfmt data-payload";
        let mut file = write_memfd(payload).expect("create memfd");
        let fd = file.as_raw_fd();
        assert_eq!(read_via_proc_self_fd(fd), payload);
        let mut via_file = Vec::new();
        file.read_to_end(&mut via_file).expect("read memfd file");
        assert_eq!(via_file, payload);
    }

    #[test]
    fn memfd_handles_empty_bytes() {
        let file = write_memfd(b"").expect("create memfd");
        assert_eq!(read_via_proc_self_fd(file.as_raw_fd()), b"");
    }

    #[test]
    fn memfd_is_inherited_by_child_process() {
        let payload = b"inherited through /proc/self/fd";
        let file = write_memfd(payload).expect("create memfd");
        let path = format!("/proc/self/fd/{}", file.as_raw_fd());
        let output = Command::new("sh")
            .args(["-c", "cat \"$1\"", "sh", &path])
            .output()
            .expect("run sh");
        assert!(
            output.status.success(),
            "child failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.stdout, payload);
    }
}

#[cfg(test)]
mod speech_tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    use axum::Json;
    use axum::Router;
    use axum::extract::State;
    use axum::response::{IntoResponse, Response};
    use axum::routing::{delete, get, post};
    use serde_json::{Value, json};
    use tokio::net::TcpListener;

    use super::*;
    use crate::shell::preview::PreviewCache;

    #[derive(Clone)]
    struct MockKokoroState {
        status: StatusCode,
        body: Vec<u8>,
        content_type: &'static str,
        model: String,
        voices: Vec<String>,
        voices_override: Option<(StatusCode, String)>,
    }

    #[derive(Clone)]
    struct MockKokoro {
        state: Arc<Mutex<MockKokoroState>>,
        received: Arc<Mutex<Vec<Value>>>,
        voices_calls: Arc<Mutex<u32>>,
    }

    impl MockKokoro {
        fn new(status: StatusCode, body: impl Into<Vec<u8>>) -> Self {
            Self {
                state: Arc::new(Mutex::new(MockKokoroState {
                    status,
                    body: body.into(),
                    content_type: "audio/wav",
                    model: "kokoro-v1.0".to_owned(),
                    voices: vec![
                        "bf_emma".to_owned(),
                        "am_michael".to_owned(),
                        "af_heart".to_owned(),
                    ],
                    voices_override: None,
                })),
                received: Arc::new(Mutex::new(Vec::new())),
                voices_calls: Arc::new(Mutex::new(0)),
            }
        }

        fn with_model(self, model: &str) -> Self {
            self.state.lock().unwrap().model = model.to_owned();
            self
        }

        fn with_voices(self, voices: &[&str]) -> Self {
            self.state.lock().unwrap().voices =
                voices.iter().map(|voice| (*voice).to_owned()).collect();
            self
        }

        fn with_voices_override(self, status: StatusCode, body: impl Into<String>) -> Self {
            self.state.lock().unwrap().voices_override = Some((status, body.into()));
            self
        }

        fn set_speech_result(&self, status: StatusCode, body: impl Into<Vec<u8>>) {
            let mut state = self.state.lock().unwrap();
            state.status = status;
            state.body = body.into();
        }

        fn received(&self) -> Vec<Value> {
            self.received.lock().unwrap().clone()
        }

        fn voices_calls(&self) -> u32 {
            *self.voices_calls.lock().unwrap()
        }
    }

    async fn mock_speech_handler(
        State(state): State<MockKokoro>,
        Json(payload): Json<Value>,
    ) -> Response {
        state.received.lock().unwrap().push(payload);
        let mock = state.state.lock().unwrap();
        let mut response = Response::new(Body::from(mock.body.clone()));
        *response.status_mut() = mock.status;
        response
            .headers_mut()
            .insert(CONTENT_TYPE, HeaderValue::from_static(mock.content_type));
        response
    }

    async fn mock_voices_handler(State(state): State<MockKokoro>) -> Response {
        *state.voices_calls.lock().unwrap() += 1;
        let mock = state.state.lock().unwrap();
        if let Some((status, body)) = &mock.voices_override {
            let mut response = Response::new(Body::from(body.clone()));
            *response.status_mut() = *status;
            response
                .headers_mut()
                .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
            return response;
        }
        let model = mock.model.clone();
        let voices = mock.voices.clone();
        drop(mock);
        (
            StatusCode::OK,
            Json(json!({ "model": model, "voices": voices })),
        )
            .into_response()
    }

    async fn spawn_mock_kokoro(state: MockKokoro) -> String {
        let app = Router::new()
            .route("/v1/audio/speech", post(mock_speech_handler))
            .route("/v1/audio/voices", get(mock_voices_handler))
            .with_state(state);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://{addr}/v1/audio/speech")
    }

    fn voices_url_for(speech_url: &str) -> String {
        speech_url
            .strip_suffix("/audio/speech")
            .map(|base| format!("{base}/audio/voices"))
            .unwrap_or_else(|| format!("{speech_url}/audio/voices"))
    }

    fn sample_wav() -> Vec<u8> {
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&40u32.to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&[0x10, 0, 0, 0, 1, 0, 1, 0]);
        wav.extend_from_slice(&24000u32.to_le_bytes());
        wav.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        wav
    }

    /// Reserve an ephemeral loopback port and release it so connecting fails
    /// immediately without touching real services.
    async fn unreachable_base() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        format!("http://{addr}")
    }

    fn opencode_cfg<'a>(base_url: &'a str) -> OpencodeSpeechConfig<'a> {
        OpencodeSpeechConfig {
            base_url,
            password: "test-pw",
            workspace: Path::new("/tmp/hippocompass-voice-tests"),
            timeout: Duration::from_millis(1500),
        }
    }

    #[derive(Clone)]
    struct MockOpencode {
        reply: String,
        prompts: Arc<Mutex<Vec<Value>>>,
        deletes: Arc<Mutex<u32>>,
        prompt_status: StatusCode,
        wait_delay: Duration,
        messages_status: StatusCode,
        malformed_reply: bool,
    }

    impl MockOpencode {
        fn new(reply: &str) -> Self {
            Self {
                reply: reply.to_owned(),
                prompts: Arc::new(Mutex::new(Vec::new())),
                deletes: Arc::new(Mutex::new(0)),
                prompt_status: StatusCode::OK,
                wait_delay: Duration::ZERO,
                messages_status: StatusCode::OK,
                malformed_reply: false,
            }
        }

        fn prompts(&self) -> Vec<Value> {
            self.prompts.lock().unwrap().clone()
        }

        fn deletes(&self) -> u32 {
            *self.deletes.lock().unwrap()
        }
    }

    async fn mock_opencode_create(Json(_payload): Json<Value>) -> Response {
        (
            StatusCode::OK,
            [(CONTENT_TYPE, "application/json")],
            r#"{"data":{"id":"ses_voice_mock"}}"#,
        )
            .into_response()
    }

    async fn mock_opencode_prompt(
        State(state): State<MockOpencode>,
        Json(payload): Json<Value>,
    ) -> Response {
        state.prompts.lock().unwrap().push(payload);
        state.prompt_status.into_response()
    }

    async fn mock_opencode_wait(
        State(state): State<MockOpencode>,
        Json(_payload): Json<Value>,
    ) -> Response {
        if !state.wait_delay.is_zero() {
            tokio::time::sleep(state.wait_delay).await;
        }
        StatusCode::NO_CONTENT.into_response()
    }

    async fn mock_opencode_messages(State(state): State<MockOpencode>) -> Response {
        let body = if state.malformed_reply {
            json!({
                "data": [
                    {"id": "m1", "type": "user", "text": "ignored"},
                    {"id": "m2", "type": "assistant", "content": [
                        {"type": "reasoning", "text": "hidden"},
                        {"type": "text", "text": 123},
                    ]},
                    {"id": "m3", "type": "idle", "outcome": "succeeded"},
                ]
            })
        } else {
            json!({
                "data": [
                    {"id": "m1", "type": "user", "text": "ignored"},
                    {"id": "m2", "type": "assistant", "content": [
                        {"type": "reasoning", "text": "hidden"},
                        {"type": "text", "text": state.reply},
                    ]},
                    {"id": "m3", "type": "idle", "outcome": "succeeded"},
                ]
            })
        };
        (state.messages_status, Json(body)).into_response()
    }

    async fn mock_opencode_delete(State(state): State<MockOpencode>) -> Response {
        *state.deletes.lock().unwrap() += 1;
        StatusCode::NO_CONTENT.into_response()
    }

    async fn spawn_mock_opencode(state: MockOpencode) -> String {
        let app = Router::new()
            .route("/api/session", post(mock_opencode_create))
            .route("/api/session/{id}/prompt", post(mock_opencode_prompt))
            .route(
                "/api/experimental/session/{id}/wait",
                post(mock_opencode_wait),
            )
            .route("/api/session/{id}/message", get(mock_opencode_messages))
            .route("/api/session/{id}", delete(mock_opencode_delete))
            .with_state(state);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://{addr}")
    }

    async fn speech_with_url_and_normalizer(
        kokoro_url: &str,
        opencode: Option<OpencodeSpeechConfig<'_>>,
        request: SpeechRequest,
    ) -> Result<Response, AppError> {
        speech_with_urls_and_normalizer(kokoro_url, &voices_url_for(kokoro_url), opencode, request)
            .await
    }

    /// Exercise the speech path with an explicit mock OpenCode agent reply so
    /// tests never discover or call real OpenCode.
    async fn speech_with_mock_agent(
        kokoro_url: &str,
        reply: &str,
        text: &str,
    ) -> Result<Response, AppError> {
        speech_with_mock_agent_voice(kokoro_url, reply, text, None).await
    }

    async fn speech_with_mock_agent_voice(
        kokoro_url: &str,
        reply: &str,
        text: &str,
        voice: Option<&str>,
    ) -> Result<Response, AppError> {
        let mock_opencode = MockOpencode::new(reply);
        let opencode_base = spawn_mock_opencode(mock_opencode).await;
        speech_with_url_and_normalizer(
            kokoro_url,
            Some(opencode_cfg(&opencode_base)),
            SpeechRequest {
                text: text.into(),
                voice: voice.map(str::to_owned),
            },
        )
        .await
    }

    async fn response_bytes(response: Response) -> Vec<u8> {
        axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec()
    }

    fn header_str<'a>(response: &'a Response, name: &str) -> Option<&'a str> {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
    }

    #[tokio::test]
    async fn speech_success_returns_wav_bytes_and_forwards_trimmed_request() {
        let wav = sample_wav();
        let mock = MockKokoro::new(StatusCode::OK, wav.clone());
        let url = spawn_mock_kokoro(mock.clone()).await;

        let response =
            speech_with_mock_agent(&url, "Hippocompass ready.", "  \n Hippocompass ready. \t ")
                .await
                .expect("speech succeeds");

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get(CONTENT_TYPE).unwrap(),
            &HeaderValue::from_static("audio/wav")
        );
        assert_eq!(
            response.headers().get(CACHE_CONTROL).unwrap(),
            &HeaderValue::from_static("no-store")
        );
        assert!(response.headers().get(PREVIEW_CACHE_HEADER).is_none());
        assert!(response.headers().get(PREVIEW_VERSION_HEADER).is_none());
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(body.as_ref(), wav.as_slice());

        let received = mock.received();
        assert_eq!(received.len(), 1);
        assert_eq!(
            received[0],
            json!({
                "model": "kokoro",
                "input": "Hippocompass ready.",
                "voice": "bf_emma",
                "response_format": "wav",
            })
        );
        assert_eq!(received[0].as_object().unwrap().len(), 4);
        // Omitted voice uses the default directly without a voices fetch.
        assert_eq!(mock.voices_calls(), 0);
    }

    #[tokio::test]
    async fn speech_explicit_valid_voice_is_validated_and_forwarded() {
        let wav = sample_wav();
        let mock_kokoro = MockKokoro::new(StatusCode::OK, wav.clone());
        let kokoro_url = spawn_mock_kokoro(mock_kokoro.clone()).await;
        let voices_url = voices_url_for(&kokoro_url);
        let mock_opencode = MockOpencode::new("  Hello from the agent.  ");
        let opencode_base = spawn_mock_opencode(mock_opencode.clone()).await;

        let response = speech_with_urls_and_normalizer(
            &kokoro_url,
            &voices_url,
            Some(opencode_cfg(&opencode_base)),
            SpeechRequest {
                text: "Hello".into(),
                voice: Some("  am_michael  ".into()),
            },
        )
        .await
        .expect("explicit valid voice succeeds");

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response_bytes(response).await, wav);
        assert_eq!(mock_kokoro.voices_calls(), 1);
        let received = mock_kokoro.received();
        assert_eq!(received.len(), 1);
        assert_eq!(
            received[0],
            json!({
                "model": "kokoro",
                "input": "Hello from the agent.",
                "voice": "am_michael",
                "response_format": "wav",
            })
        );
        assert_eq!(received[0].as_object().unwrap().len(), 4);
        assert_eq!(mock_opencode.prompts().len(), 1);
        assert_eq!(mock_opencode.deletes(), 1);
    }

    #[tokio::test]
    async fn speech_invalid_voice_is_bad_request_without_network_or_normalization() {
        let mock_kokoro = MockKokoro::new(StatusCode::OK, sample_wav());
        let kokoro_url = spawn_mock_kokoro(mock_kokoro.clone()).await;
        let voices_url = voices_url_for(&kokoro_url);
        let mock_opencode = MockOpencode::new("Hello");
        let opencode_base = spawn_mock_opencode(mock_opencode.clone()).await;
        let too_long = "a".repeat(65);

        let cases = [
            ("", "invalid voice id: voice id is empty"),
            ("   \n ", "invalid voice id: voice id is empty"),
            (
                too_long.as_str(),
                "invalid voice id: voice id is too long (max 64 characters)",
            ),
            (
                "BF_emma",
                "invalid voice id: voice id contains invalid characters",
            ),
            (
                "bf emma",
                "invalid voice id: voice id contains invalid characters",
            ),
            (
                "bf-emma",
                "invalid voice id: voice id contains invalid characters",
            ),
            (
                "bf_emma!",
                "invalid voice id: voice id contains invalid characters",
            ),
        ];
        for (raw, expected) in cases {
            let error = speech_with_urls_and_normalizer(
                &kokoro_url,
                &voices_url,
                Some(opencode_cfg(&opencode_base)),
                SpeechRequest {
                    text: "Hello".into(),
                    voice: Some(raw.to_owned()),
                },
            )
            .await
            .err()
            .expect("invalid voice must fail");
            match error {
                AppError::BadRequest(message) => assert_eq!(message, expected, "raw={raw:?}"),
                other => panic!("expected BadRequest, got {other:?}"),
            }
        }
        assert_eq!(mock_kokoro.voices_calls(), 0);
        assert!(mock_kokoro.received().is_empty());
        assert!(mock_opencode.prompts().is_empty());
        assert_eq!(mock_opencode.deletes(), 0);
    }

    #[tokio::test]
    async fn speech_unknown_voice_is_bad_request_without_normalization_or_speech() {
        let mock_kokoro = MockKokoro::new(StatusCode::OK, sample_wav());
        let kokoro_url = spawn_mock_kokoro(mock_kokoro.clone()).await;
        let voices_url = voices_url_for(&kokoro_url);
        let mock_opencode = MockOpencode::new("Hello");
        let opencode_base = spawn_mock_opencode(mock_opencode.clone()).await;

        let error = speech_with_urls_and_normalizer(
            &kokoro_url,
            &voices_url,
            Some(opencode_cfg(&opencode_base)),
            SpeechRequest {
                text: "Hello".into(),
                voice: Some("af_nobody".into()),
            },
        )
        .await
        .err()
        .expect("unknown voice must fail");
        match error {
            AppError::BadRequest(message) => {
                assert_eq!(message, "unknown voice: \"af_nobody\"");
            }
            other => panic!("expected BadRequest, got {other:?}"),
        }
        assert_eq!(mock_kokoro.voices_calls(), 1);
        assert!(mock_kokoro.received().is_empty());
        assert!(mock_opencode.prompts().is_empty());
        assert_eq!(mock_opencode.deletes(), 0);
    }

    #[tokio::test]
    async fn speech_explicit_voice_voices_failures_are_upstream_before_normalization() {
        // Empty voice list, malformed JSON, non-2xx, and unreachable Kokoro
        // must all fail with 502 before touching OpenCode or speech synthesis.
        let cases: Vec<(MockKokoro, bool, &str)> = vec![
            (
                MockKokoro::new(StatusCode::OK, sample_wav()).with_voices(&[]),
                false,
                "Kokoro TTS returned no voices",
            ),
            (
                MockKokoro::new(StatusCode::OK, sample_wav())
                    .with_voices_override(StatusCode::OK, "not json"),
                false,
                "Kokoro TTS voices failed: malformed response",
            ),
            (
                MockKokoro::new(StatusCode::OK, sample_wav())
                    .with_voices_override(StatusCode::INTERNAL_SERVER_ERROR, "  voices   down \n"),
                false,
                "Kokoro TTS voices failed (500 Internal Server Error): voices down",
            ),
        ];

        for (mock_kokoro, _, expected) in cases {
            let kokoro_url = spawn_mock_kokoro(mock_kokoro.clone()).await;
            let voices_url = voices_url_for(&kokoro_url);
            let mock_opencode = MockOpencode::new("Hello");
            let opencode_base = spawn_mock_opencode(mock_opencode.clone()).await;

            let error = speech_with_urls_and_normalizer(
                &kokoro_url,
                &voices_url,
                Some(opencode_cfg(&opencode_base)),
                SpeechRequest {
                    text: "Hello".into(),
                    voice: Some("am_michael".into()),
                },
            )
            .await
            .err()
            .expect("voices failure must fail speech");
            match error {
                AppError::Upstream(message) => {
                    if expected.ends_with("malformed response") {
                        assert!(message.starts_with(expected), "got: {message}");
                    } else {
                        assert_eq!(message, expected);
                    }
                }
                other => panic!("expected Upstream, got {other:?}"),
            }
            assert!(mock_kokoro.received().is_empty());
            assert!(mock_opencode.prompts().is_empty());
            assert_eq!(mock_opencode.deletes(), 0);
        }

        // Unreachable voices endpoint fails before normalization too.
        let dead = unreachable_base().await;
        let dead_voices = format!("{dead}/v1/audio/voices");
        let mock_kokoro = MockKokoro::new(StatusCode::OK, sample_wav());
        let kokoro_url = spawn_mock_kokoro(mock_kokoro.clone()).await;
        let mock_opencode = MockOpencode::new("Hello");
        let opencode_base = spawn_mock_opencode(mock_opencode.clone()).await;
        let error = speech_with_urls_and_normalizer(
            &kokoro_url,
            &dead_voices,
            Some(opencode_cfg(&opencode_base)),
            SpeechRequest {
                text: "Hello".into(),
                voice: Some("am_michael".into()),
            },
        )
        .await
        .err()
        .expect("unreachable voices must fail speech");
        match error {
            AppError::Upstream(message) => {
                assert!(
                    message.starts_with(&format!(
                        "Could not reach Kokoro TTS service at {dead_voices}:"
                    )),
                    "unexpected message: {message}"
                );
                assert!(message.contains("HIPPOCOMPASS_KOKORO_URL"));
            }
            other => panic!("expected Upstream, got {other:?}"),
        }
        assert!(mock_kokoro.received().is_empty());
        assert!(mock_opencode.prompts().is_empty());
    }

    #[tokio::test]
    async fn voices_endpoint_returns_labeled_catalog() {
        let mock = MockKokoro::new(StatusCode::OK, sample_wav())
            .with_model("kokoro-v1.0")
            .with_voices(&[
                "zm_yunxi",
                "bf_emma",
                " bf_emma ",
                "am_michael",
                "zm_yunxi",
                "af_heart",
            ]);
        let speech_url = spawn_mock_kokoro(mock.clone()).await;
        let voices_url = voices_url_for(&speech_url);

        let catalog = voices_with_url(&voices_url)
            .await
            .expect("voices catalog succeeds");
        assert_eq!(catalog.default_voice, "bf_emma");
        assert_eq!(
            catalog.preview_version,
            hippocompass_core::voice::preview_version("kokoro-v1.0")
        );
        let ids: Vec<&str> = catalog.voices.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids, vec!["bf_emma", "af_heart", "am_michael", "zm_yunxi"]);
        assert_eq!(catalog.voices[0].label, "British English · Female · Emma");
        assert_eq!(catalog.voices[1].label, "American English · Female · Heart");
        assert_eq!(catalog.voices[2].label, "American English · Male · Michael");
        assert_eq!(catalog.voices[3].label, "Mandarin Chinese · Male · Yunxi");
        assert_eq!(catalog.voices[3].language, "cmn");
        assert_eq!(catalog.voices[3].gender, "male");
        assert_eq!(mock.voices_calls(), 1);
        assert!(mock.received().is_empty());
    }

    #[tokio::test]
    async fn voices_catalog_errors_map_to_upstream() {
        let dead = unreachable_base().await;
        let dead_voices = format!("{dead}/v1/audio/voices");
        let error = voices_with_url(&dead_voices)
            .await
            .err()
            .expect("unreachable voices must fail");
        match error {
            AppError::Upstream(message) => {
                assert!(
                    message.starts_with(&format!(
                        "Could not reach Kokoro TTS service at {dead_voices}:"
                    )),
                    "unexpected message: {message}"
                );
            }
            other => panic!("expected Upstream, got {other:?}"),
        }

        let cases: Vec<(MockKokoro, &str)> = vec![
            (
                MockKokoro::new(StatusCode::OK, sample_wav())
                    .with_voices_override(StatusCode::INTERNAL_SERVER_ERROR, "  voices   down \n"),
                "Kokoro TTS voices failed (500 Internal Server Error): voices down",
            ),
            (
                MockKokoro::new(StatusCode::OK, sample_wav())
                    .with_voices_override(StatusCode::OK, "not json"),
                "Kokoro TTS voices failed: malformed response",
            ),
            (
                MockKokoro::new(StatusCode::OK, sample_wav()).with_voices(&[]),
                "Kokoro TTS returned no voices",
            ),
            (
                MockKokoro::new(StatusCode::OK, sample_wav()).with_voices(&["", "   "]),
                "Kokoro TTS returned no voices",
            ),
            (
                MockKokoro::new(StatusCode::OK, sample_wav()).with_model("   "),
                "Kokoro TTS voices failed: response missing model",
            ),
        ];
        for (mock, expected) in cases {
            let speech_url = spawn_mock_kokoro(mock).await;
            let voices_url = voices_url_for(&speech_url);
            let error = voices_with_url(&voices_url)
                .await
                .err()
                .expect("bad voices response must fail");
            match error {
                AppError::Upstream(message) => {
                    if expected.ends_with("malformed response") {
                        assert!(message.starts_with(expected), "got: {message}");
                    } else {
                        assert_eq!(message, expected);
                    }
                }
                other => panic!("expected Upstream, got {other:?}"),
            }
        }
    }

    #[tokio::test]
    async fn speech_upstream_error_maps_to_compact_upstream_message() {
        let mock = MockKokoro::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            b"  kokoro   exploded \n with details  ".to_vec(),
        );
        let url = spawn_mock_kokoro(mock.clone()).await;

        let error = speech_with_mock_agent(&url, "Hello", "Hello")
            .await
            .err()
            .expect("non-2xx must fail");

        match error {
            AppError::Upstream(message) => {
                assert_eq!(
                    message,
                    "Kokoro TTS failed (500 Internal Server Error): kokoro exploded with details"
                );
            }
            other => panic!("expected Upstream, got {other:?}"),
        }
        assert_eq!(mock.received().len(), 1);
    }

    #[tokio::test]
    async fn speech_unreachable_upstream_maps_to_upstream_error() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        let url = format!("http://{addr}/v1/audio/speech");

        let error = speech_with_mock_agent(&url, "Hello", "Hello")
            .await
            .err()
            .expect("unreachable upstream must fail");

        match error {
            AppError::Upstream(message) => {
                assert!(
                    message.starts_with(&format!("Could not reach Kokoro TTS service at {url}:")),
                    "unexpected message: {message}"
                );
                assert!(message.contains("HIPPOCOMPASS_KOKORO_URL"));
            }
            other => panic!("expected Upstream, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn speech_empty_input_is_bad_request_without_network_call() {
        let mock = MockKokoro::new(StatusCode::OK, sample_wav());
        let url = spawn_mock_kokoro(mock.clone()).await;
        let dead_base = unreachable_base().await;

        for text in ["", "   \n\t  "] {
            let error = speech_with_url_and_normalizer(
                &url,
                Some(opencode_cfg(&dead_base)),
                SpeechRequest {
                    text: text.into(),
                    voice: None,
                },
            )
            .await
            .err()
            .expect("empty input must fail");
            match error {
                AppError::BadRequest(message) => {
                    assert_eq!(message, "speech text is empty");
                }
                other => panic!("expected BadRequest, got {other:?}"),
            }
        }
        assert!(mock.received().is_empty());
        assert_eq!(mock.voices_calls(), 0);
    }

    #[tokio::test]
    async fn speech_too_long_input_is_bad_request_without_network_call() {
        let mock = MockKokoro::new(StatusCode::OK, sample_wav());
        let url = spawn_mock_kokoro(mock.clone()).await;
        let dead_base = unreachable_base().await;

        let error = speech_with_url_and_normalizer(
            &url,
            Some(opencode_cfg(&dead_base)),
            SpeechRequest {
                text: "a".repeat(rules::SPEECH_MAX_CHARS + 1),
                voice: None,
            },
        )
        .await
        .err()
        .expect("oversized input must fail");
        match error {
            AppError::BadRequest(message) => {
                assert_eq!(message, "speech text is too long (max 4000 characters)");
            }
            other => panic!("expected BadRequest, got {other:?}"),
        }
        assert!(mock.received().is_empty());
        assert_eq!(mock.voices_calls(), 0);
    }

    #[tokio::test]
    async fn speech_input_validation_precedes_voice_validation_and_network() {
        let mock = MockKokoro::new(StatusCode::OK, sample_wav());
        let url = spawn_mock_kokoro(mock.clone()).await;
        let voices_url = voices_url_for(&url);

        let error = speech_with_urls_and_normalizer(
            &url,
            &voices_url,
            None,
            SpeechRequest {
                text: "   ".into(),
                voice: Some("AF_INVALID".into()),
            },
        )
        .await
        .err()
        .expect("empty text must fail first");
        match error {
            AppError::BadRequest(message) => assert_eq!(message, "speech text is empty"),
            other => panic!("expected BadRequest, got {other:?}"),
        }
        assert_eq!(mock.voices_calls(), 0);
        assert!(mock.received().is_empty());
    }

    #[tokio::test]
    async fn speech_empty_audio_response_is_upstream_error() {
        let mock = MockKokoro::new(StatusCode::OK, Vec::new());
        let url = spawn_mock_kokoro(mock).await;

        let error = speech_with_mock_agent(&url, "Hello", "Hello")
            .await
            .err()
            .expect("empty audio must fail");
        match error {
            AppError::Upstream(message) => {
                assert_eq!(message, "Kokoro TTS returned no audio");
            }
            other => panic!("expected Upstream, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn speech_uses_opencode_agent_output_when_available() {
        let mock_kokoro = MockKokoro::new(StatusCode::OK, sample_wav());
        let kokoro_url = spawn_mock_kokoro(mock_kokoro.clone()).await;
        let agent_reply = "  Great job! It's fifty percent done, so ship it! It costs five dollars and about two days.\n";
        let expected_reply = agent_reply.trim();
        let mock_opencode = MockOpencode::new(agent_reply);
        let opencode_base = spawn_mock_opencode(mock_opencode.clone()).await;
        let original = "  Great job! 🎉 It's 50% done → ship it 🚀 (costs $5 & ~2 days)  ";

        let response = speech_with_url_and_normalizer(
            &kokoro_url,
            Some(opencode_cfg(&opencode_base)),
            SpeechRequest {
                text: original.into(),
                voice: None,
            },
        )
        .await
        .expect("agent-normalized speech succeeds");

        assert_eq!(response.status(), StatusCode::OK);
        let received = mock_kokoro.received();
        assert_eq!(received.len(), 1);
        assert_eq!(received[0]["input"], expected_reply);
        assert_eq!(
            mock_opencode.prompts(),
            vec![json!({"text": original.trim()})]
        );
        assert_eq!(mock_opencode.deletes(), 1);
    }

    #[tokio::test]
    async fn speech_empty_agent_reply_is_bad_request_without_kokoro_call() {
        let mock_kokoro = MockKokoro::new(StatusCode::OK, sample_wav());
        let kokoro_url = spawn_mock_kokoro(mock_kokoro.clone()).await;

        for reply in ["", "   \n\t  "] {
            let error = speech_with_mock_agent(&kokoro_url, reply, "Hello 🎉")
                .await
                .err()
                .expect("empty agent reply must fail");
            match error {
                AppError::BadRequest(message) => {
                    assert_eq!(message, "speech text has no speakable content");
                }
                other => panic!("expected BadRequest, got {other:?}"),
            }
        }
        assert!(mock_kokoro.received().is_empty());
    }

    #[tokio::test]
    async fn speech_unreachable_opencode_is_upstream_error_without_kokoro_call() {
        let mock_kokoro = MockKokoro::new(StatusCode::OK, sample_wav());
        let kokoro_url = spawn_mock_kokoro(mock_kokoro.clone()).await;
        let dead_base = unreachable_base().await;

        let error = speech_with_url_and_normalizer(
            &kokoro_url,
            Some(opencode_cfg(&dead_base)),
            SpeechRequest {
                text: "Hello 🎉 50%".into(),
                voice: None,
            },
        )
        .await
        .err()
        .expect("unreachable OpenCode must fail normalization");
        match error {
            AppError::Upstream(message) => {
                assert!(
                    message.starts_with(
                        "Speech normalization failed: OpenCode speech session create: could not connect"
                    ),
                    "unexpected message: {message}"
                );
            }
            other => panic!("expected Upstream, got {other:?}"),
        }
        assert!(mock_kokoro.received().is_empty());
    }

    #[tokio::test]
    async fn speech_opencode_error_is_upstream_error_without_kokoro_call() {
        let mock_kokoro = MockKokoro::new(StatusCode::OK, sample_wav());
        let kokoro_url = spawn_mock_kokoro(mock_kokoro.clone()).await;
        let mut mock_opencode = MockOpencode::new("Hello");
        mock_opencode.prompt_status = StatusCode::INTERNAL_SERVER_ERROR;
        let opencode_base = spawn_mock_opencode(mock_opencode).await;

        let error = speech_with_url_and_normalizer(
            &kokoro_url,
            Some(opencode_cfg(&opencode_base)),
            SpeechRequest {
                text: "Hello 🎉".into(),
                voice: None,
            },
        )
        .await
        .err()
        .expect("OpenCode error must fail normalization");
        match error {
            AppError::Upstream(message) => {
                assert_eq!(
                    message,
                    "Speech normalization failed: OpenCode speech prompt failed (500 Internal Server Error)"
                );
            }
            other => panic!("expected Upstream, got {other:?}"),
        }
        assert!(mock_kokoro.received().is_empty());
    }

    #[tokio::test]
    async fn speech_opencode_timeout_is_upstream_error_without_kokoro_call() {
        let mock_kokoro = MockKokoro::new(StatusCode::OK, sample_wav());
        let kokoro_url = spawn_mock_kokoro(mock_kokoro.clone()).await;
        let mut mock_opencode = MockOpencode::new("Hello");
        mock_opencode.wait_delay = Duration::from_secs(3);
        let opencode_base = spawn_mock_opencode(mock_opencode).await;
        let mut cfg = opencode_cfg(&opencode_base);
        cfg.timeout = Duration::from_millis(150);

        let started = std::time::Instant::now();
        let error = speech_with_url_and_normalizer(
            &kokoro_url,
            Some(cfg),
            SpeechRequest {
                text: "Hello 🎉".into(),
                voice: None,
            },
        )
        .await
        .err()
        .expect("OpenCode timeout must fail normalization");
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "timeout took too long: {:?}",
            started.elapsed()
        );
        match error {
            AppError::Upstream(message) => {
                assert_eq!(
                    message,
                    "Speech normalization failed: OpenCode speech normalizer timed out"
                );
            }
            other => panic!("expected Upstream, got {other:?}"),
        }
        assert!(mock_kokoro.received().is_empty());
    }

    #[tokio::test]
    async fn speech_malformed_agent_text_is_upstream_error_without_kokoro_call() {
        let mock_kokoro = MockKokoro::new(StatusCode::OK, sample_wav());
        let kokoro_url = spawn_mock_kokoro(mock_kokoro.clone()).await;
        let mut mock_opencode = MockOpencode::new("ignored");
        mock_opencode.malformed_reply = true;
        let opencode_base = spawn_mock_opencode(mock_opencode).await;

        let error = speech_with_url_and_normalizer(
            &kokoro_url,
            Some(opencode_cfg(&opencode_base)),
            SpeechRequest {
                text: "Hello 🎉".into(),
                voice: None,
            },
        )
        .await
        .err()
        .expect("malformed assistant text must fail normalization");
        match error {
            AppError::Upstream(message) => {
                assert_eq!(
                    message,
                    "Speech normalization failed: OpenCode speech normalizer returned no assistant text"
                );
            }
            other => panic!("expected Upstream, got {other:?}"),
        }
        assert!(mock_kokoro.received().is_empty());
    }

    #[tokio::test]
    async fn speech_truncates_agent_normalized_text_to_kokoro_limit() {
        let mock_kokoro = MockKokoro::new(StatusCode::OK, sample_wav());
        let kokoro_url = spawn_mock_kokoro(mock_kokoro.clone()).await;
        let agent_reply = "word ".repeat(1000);
        let mock_opencode = MockOpencode::new(&agent_reply);
        let opencode_base = spawn_mock_opencode(mock_opencode).await;

        let response = speech_with_url_and_normalizer(
            &kokoro_url,
            Some(opencode_cfg(&opencode_base)),
            SpeechRequest {
                text: "Long text".into(),
                voice: None,
            },
        )
        .await
        .expect("long normalized speech succeeds");

        assert_eq!(response.status(), StatusCode::OK);
        let received = mock_kokoro.received();
        assert_eq!(received.len(), 1);
        let sent = received[0]["input"].as_str().unwrap();
        assert!(
            sent.chars().count() <= rules::SPEECH_MAX_CHARS,
            "normalized input exceeded Kokoro cap: {}",
            sent.chars().count()
        );
        assert_eq!(
            sent,
            speech_rules::truncate_speech(&agent_reply, rules::SPEECH_MAX_CHARS)
        );
        assert!(sent.starts_with("word word "));
        assert!(sent.ends_with("word"));
    }

    #[test]
    fn compact_body_truncates_long_error_pages_on_char_boundaries() {
        let long = format!("{}🎉", "x".repeat(SPEECH_ERROR_MAX_CHARS * 2));
        let compact = compact_body(&long);
        assert_eq!(compact.chars().count(), SPEECH_ERROR_MAX_CHARS + 1);
        assert!(compact.ends_with('…'));
        assert!(compact.starts_with('x'));
    }

    mod preview_tests {
        use super::*;

        fn preview_temp_dir(tag: &str) -> PathBuf {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::SeqCst);
            let dir = std::env::temp_dir().join(format!(
                "hippocompass-voice-preview-test-{}-{tag}-{id}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            dir
        }

        fn wav_entries(dir: &std::path::Path) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(dir)
                .unwrap()
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }

        #[tokio::test]
        async fn preview_returns_fixed_sample_with_hit_miss_headers() {
            let wav = sample_wav();
            let mock_kokoro = MockKokoro::new(StatusCode::OK, wav.clone());
            let speech_url = spawn_mock_kokoro(mock_kokoro.clone()).await;
            let voices_url = voices_url_for(&speech_url);
            // Preview never talks to OpenCode; this mock must stay untouched.
            let mock_opencode = MockOpencode::new("must not be called");
            let _opencode_base = spawn_mock_opencode(mock_opencode.clone()).await;
            let cache = PreviewCache::new_memory();
            let version = hippocompass_core::voice::preview_version("kokoro-v1.0");

            let response = preview_with_urls(&cache, &speech_url, &voices_url, "am_michael")
                .await
                .expect("first preview succeeds");
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(
                response.headers().get(CONTENT_TYPE).unwrap(),
                &HeaderValue::from_static("audio/wav")
            );
            assert_eq!(
                response.headers().get(CACHE_CONTROL).unwrap(),
                &HeaderValue::from_static("no-store")
            );
            assert_eq!(header_str(&response, PREVIEW_CACHE_HEADER), Some("miss"));
            assert_eq!(
                header_str(&response, PREVIEW_VERSION_HEADER),
                Some(version.as_str())
            );
            assert_eq!(response_bytes(response).await, wav);
            assert_eq!(mock_kokoro.voices_calls(), 1);
            let received = mock_kokoro.received();
            assert_eq!(received.len(), 1);
            assert_eq!(
                received[0],
                json!({
                    "model": "kokoro",
                    "input": hippocompass_core::voice::PREVIEW_TEXT,
                    "voice": "am_michael",
                    "response_format": "wav",
                })
            );
            assert_eq!(received[0].as_object().unwrap().len(), 4);
            assert!(
                received[0]["input"]
                    .as_str()
                    .unwrap()
                    .starts_with("Hi! This is how I sound")
            );

            // Repeat request for the same voice is served from memory.
            let response = preview_with_urls(&cache, &speech_url, &voices_url, "am_michael")
                .await
                .expect("repeat preview succeeds");
            assert_eq!(header_str(&response, PREVIEW_CACHE_HEADER), Some("hit"));
            assert_eq!(
                header_str(&response, PREVIEW_VERSION_HEADER),
                Some(version.as_str())
            );
            assert_eq!(response_bytes(response).await, wav);
            assert_eq!(mock_kokoro.received().len(), 1);
            assert_eq!(mock_kokoro.voices_calls(), 2);

            // A different voice is a separate miss.
            let response = preview_with_urls(&cache, &speech_url, &voices_url, "bf_emma")
                .await
                .expect("other voice preview succeeds");
            assert_eq!(header_str(&response, PREVIEW_CACHE_HEADER), Some("miss"));
            assert_eq!(response_bytes(response).await, wav);
            let received = mock_kokoro.received();
            assert_eq!(received.len(), 2);
            assert_eq!(
                received[1],
                json!({
                    "model": "kokoro",
                    "input": hippocompass_core::voice::PREVIEW_TEXT,
                    "voice": "bf_emma",
                    "response_format": "wav",
                })
            );
            assert!(mock_opencode.prompts().is_empty());
            assert_eq!(mock_opencode.deletes(), 0);
        }

        #[tokio::test]
        async fn preview_persists_across_cache_instances_on_disk() {
            let dir = preview_temp_dir("persist");
            let wav = sample_wav();
            let mock_kokoro = MockKokoro::new(StatusCode::OK, wav.clone());
            let speech_url = spawn_mock_kokoro(mock_kokoro.clone()).await;
            let voices_url = voices_url_for(&speech_url);
            let version = hippocompass_core::voice::preview_version("kokoro-v1.0");
            let expected_file = format!("am_michael-{version}.wav");

            let cache1 = PreviewCache::with_disk_dir(&dir);
            let response = preview_with_urls(&cache1, &speech_url, &voices_url, "am_michael")
                .await
                .expect("first preview succeeds");
            assert_eq!(header_str(&response, PREVIEW_CACHE_HEADER), Some("miss"));
            assert_eq!(response_bytes(response).await, wav);
            assert_eq!(mock_kokoro.received().len(), 1);
            assert_eq!(wav_entries(&dir), vec![expected_file.clone()]);
            drop(cache1);

            // A fresh cache instance (server restart) serves the persisted
            // clip from disk without calling Kokoro speech again.
            let cache2 = PreviewCache::with_disk_dir(&dir);
            let response = preview_with_urls(&cache2, &speech_url, &voices_url, "am_michael")
                .await
                .expect("cached preview succeeds");
            assert_eq!(header_str(&response, PREVIEW_CACHE_HEADER), Some("hit"));
            assert_eq!(
                header_str(&response, PREVIEW_VERSION_HEADER),
                Some(version.as_str())
            );
            assert_eq!(response_bytes(response).await, wav);
            assert_eq!(mock_kokoro.received().len(), 1);
            assert_eq!(wav_entries(&dir), vec![expected_file]);

            let _ = std::fs::remove_dir_all(&dir);
        }

        #[tokio::test]
        async fn preview_invalid_and_unknown_voice_are_bad_request() {
            let mock_kokoro = MockKokoro::new(StatusCode::OK, sample_wav());
            let speech_url = spawn_mock_kokoro(mock_kokoro.clone()).await;
            let voices_url = voices_url_for(&speech_url);
            let cache = PreviewCache::new_memory();

            let error = preview_with_urls(&cache, &speech_url, &voices_url, "AM_Michael")
                .await
                .err()
                .expect("invalid voice must fail");
            match error {
                AppError::BadRequest(message) => {
                    assert_eq!(
                        message,
                        "invalid voice id: voice id contains invalid characters"
                    );
                }
                other => panic!("expected BadRequest, got {other:?}"),
            }
            assert_eq!(mock_kokoro.voices_calls(), 0);

            let error = preview_with_urls(&cache, &speech_url, &voices_url, "  ")
                .await
                .err()
                .expect("empty voice must fail");
            match error {
                AppError::BadRequest(message) => {
                    assert_eq!(message, "invalid voice id: voice id is empty");
                }
                other => panic!("expected BadRequest, got {other:?}"),
            }
            assert_eq!(mock_kokoro.voices_calls(), 0);

            let error = preview_with_urls(&cache, &speech_url, &voices_url, "af_nobody")
                .await
                .err()
                .expect("unknown voice must fail");
            match error {
                AppError::BadRequest(message) => {
                    assert_eq!(message, "unknown voice: \"af_nobody\"");
                }
                other => panic!("expected BadRequest, got {other:?}"),
            }
            assert_eq!(mock_kokoro.voices_calls(), 1);
            assert!(mock_kokoro.received().is_empty());
        }

        #[tokio::test]
        async fn preview_voices_failures_are_upstream() {
            let cache = PreviewCache::new_memory();

            let dead = unreachable_base().await;
            let dead_voices = format!("{dead}/v1/audio/voices");
            let mock_kokoro = MockKokoro::new(StatusCode::OK, sample_wav());
            let speech_url = spawn_mock_kokoro(mock_kokoro.clone()).await;
            let error = preview_with_urls(&cache, &speech_url, &dead_voices, "am_michael")
                .await
                .err()
                .expect("unreachable voices must fail");
            match error {
                AppError::Upstream(message) => {
                    assert!(
                        message.starts_with(&format!(
                            "Could not reach Kokoro TTS service at {dead_voices}:"
                        )),
                        "unexpected message: {message}"
                    );
                }
                other => panic!("expected Upstream, got {other:?}"),
            }
            assert!(mock_kokoro.received().is_empty());

            let cases: Vec<(MockKokoro, &str)> = vec![
                (
                    MockKokoro::new(StatusCode::OK, sample_wav()).with_voices(&[]),
                    "Kokoro TTS returned no voices",
                ),
                (
                    MockKokoro::new(StatusCode::OK, sample_wav()).with_voices_override(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "  voices   down \n",
                    ),
                    "Kokoro TTS voices failed (503 Service Unavailable): voices down",
                ),
                (
                    MockKokoro::new(StatusCode::OK, sample_wav())
                        .with_voices_override(StatusCode::OK, "{"),
                    "Kokoro TTS voices failed: malformed response",
                ),
            ];
            for (mock, expected) in cases {
                let speech_url = spawn_mock_kokoro(mock.clone()).await;
                let voices_url = voices_url_for(&speech_url);
                let error = preview_with_urls(&cache, &speech_url, &voices_url, "am_michael")
                    .await
                    .err()
                    .expect("voices failure must fail preview");
                match error {
                    AppError::Upstream(message) => {
                        if expected.ends_with("malformed response") {
                            assert!(message.starts_with(expected), "got: {message}");
                        } else {
                            assert_eq!(message, expected);
                        }
                    }
                    other => panic!("expected Upstream, got {other:?}"),
                }
                assert!(mock.received().is_empty());
            }
        }

        #[tokio::test]
        async fn preview_kokoro_error_is_upstream_and_not_cached() {
            let dir = preview_temp_dir("error-retry");
            let cache = PreviewCache::with_disk_dir(&dir);
            let mock_kokoro = MockKokoro::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                b"  kokoro   preview exploded \n".to_vec(),
            );
            let speech_url = spawn_mock_kokoro(mock_kokoro.clone()).await;
            let voices_url = voices_url_for(&speech_url);
            let version = hippocompass_core::voice::preview_version("kokoro-v1.0");

            let error = preview_with_urls(&cache, &speech_url, &voices_url, "am_michael")
                .await
                .err()
                .expect("upstream error must fail preview");
            match error {
                AppError::Upstream(message) => {
                    assert_eq!(
                        message,
                        "Kokoro TTS failed (500 Internal Server Error): kokoro preview exploded"
                    );
                }
                other => panic!("expected Upstream, got {other:?}"),
            }
            assert!(mock_kokoro.received().len() == 1);
            assert!(wav_entries(&dir).is_empty());

            // Retry after Kokoro recovers: failure was not cached, so Kokoro is
            // called again and the successful clip is cached.
            let wav = sample_wav();
            mock_kokoro.set_speech_result(StatusCode::OK, wav.clone());
            let response = preview_with_urls(&cache, &speech_url, &voices_url, "am_michael")
                .await
                .expect("retry succeeds");
            assert_eq!(header_str(&response, PREVIEW_CACHE_HEADER), Some("miss"));
            assert_eq!(response_bytes(response).await, wav);
            assert_eq!(mock_kokoro.received().len(), 2);
            assert_eq!(wav_entries(&dir), vec![format!("am_michael-{version}.wav")]);

            let response = preview_with_urls(&cache, &speech_url, &voices_url, "am_michael")
                .await
                .expect("third preview hits cache");
            assert_eq!(header_str(&response, PREVIEW_CACHE_HEADER), Some("hit"));
            assert_eq!(mock_kokoro.received().len(), 2);

            let _ = std::fs::remove_dir_all(&dir);
        }

        #[tokio::test]
        async fn preview_invalid_or_empty_audio_is_upstream_and_not_cached() {
            let dir = preview_temp_dir("invalid-audio");
            let cache = PreviewCache::with_disk_dir(&dir);
            let mock_kokoro = MockKokoro::new(StatusCode::OK, b"not a wav file".to_vec());
            let speech_url = spawn_mock_kokoro(mock_kokoro.clone()).await;
            let voices_url = voices_url_for(&speech_url);

            let error = preview_with_urls(&cache, &speech_url, &voices_url, "am_michael")
                .await
                .err()
                .expect("invalid WAV must fail preview");
            match error {
                AppError::Upstream(message) => {
                    assert_eq!(message, "Kokoro TTS returned invalid WAV audio");
                }
                other => panic!("expected Upstream, got {other:?}"),
            }
            assert_eq!(mock_kokoro.received().len(), 1);
            assert!(wav_entries(&dir).is_empty());

            mock_kokoro.set_speech_result(StatusCode::OK, sample_wav());
            let response = preview_with_urls(&cache, &speech_url, &voices_url, "am_michael")
                .await
                .expect("valid retry succeeds");
            assert_eq!(header_str(&response, PREVIEW_CACHE_HEADER), Some("miss"));
            assert_eq!(mock_kokoro.received().len(), 2);

            // Empty audio from Kokoro is also rejected and never cached.
            mock_kokoro.set_speech_result(StatusCode::OK, Vec::new());
            let error = preview_with_urls(&cache, &speech_url, &voices_url, "bf_emma")
                .await
                .err()
                .expect("empty audio must fail preview");
            match error {
                AppError::Upstream(message) => {
                    assert_eq!(message, "Kokoro TTS returned no audio");
                }
                other => panic!("expected Upstream, got {other:?}"),
            }
            assert_eq!(mock_kokoro.received().len(), 3);

            mock_kokoro.set_speech_result(StatusCode::OK, sample_wav());
            let response = preview_with_urls(&cache, &speech_url, &voices_url, "bf_emma")
                .await
                .expect("valid retry after empty audio succeeds");
            assert_eq!(header_str(&response, PREVIEW_CACHE_HEADER), Some("miss"));
            assert_eq!(mock_kokoro.received().len(), 4);

            let _ = std::fs::remove_dir_all(&dir);
        }

        #[tokio::test]
        async fn preview_unreachable_kokoro_speech_is_upstream_and_not_cached() {
            let mock_kokoro = MockKokoro::new(StatusCode::OK, sample_wav());
            let speech_url = spawn_mock_kokoro(mock_kokoro.clone()).await;
            let voices_url = voices_url_for(&speech_url);
            let dead_speech = format!("{}/v1/audio/speech", unreachable_base().await);
            let cache = PreviewCache::new_memory();

            let error = preview_with_urls(&cache, &dead_speech, &voices_url, "am_michael")
                .await
                .err()
                .expect("unreachable speech must fail preview");
            match error {
                AppError::Upstream(message) => {
                    assert!(
                        message.starts_with(&format!(
                            "Could not reach Kokoro TTS service at {dead_speech}:"
                        )),
                        "unexpected message: {message}"
                    );
                }
                other => panic!("expected Upstream, got {other:?}"),
            }
            assert!(mock_kokoro.received().is_empty());
        }

        #[tokio::test]
        async fn speech_never_returns_or_populates_preview_cache() {
            // Real speech has no access to the preview cache and never emits
            // preview headers; previews remain misses afterwards.
            let wav = sample_wav();
            let mock_kokoro = MockKokoro::new(StatusCode::OK, wav.clone());
            let speech_url = spawn_mock_kokoro(mock_kokoro.clone()).await;
            let voices_url = voices_url_for(&speech_url);
            let response = speech_with_mock_agent_voice(
                &speech_url,
                "Spoken reply.",
                "Hello",
                Some("am_michael"),
            )
            .await
            .expect("speech succeeds");
            assert!(response.headers().get(PREVIEW_CACHE_HEADER).is_none());
            assert!(response.headers().get(PREVIEW_VERSION_HEADER).is_none());
            assert_eq!(response_bytes(response).await, wav);

            // Only the real speech request hit Kokoro speech.
            let received = mock_kokoro.received();
            assert_eq!(received.len(), 1);
            assert_eq!(received[0]["input"], "Spoken reply.");
            assert_eq!(received[0]["voice"], "am_michael");

            let cache = PreviewCache::new_memory();
            let response = preview_with_urls(&cache, &speech_url, &voices_url, "am_michael")
                .await
                .expect("preview succeeds");
            assert_eq!(header_str(&response, PREVIEW_CACHE_HEADER), Some("miss"));
            assert_eq!(response_bytes(response).await, wav);
            assert_eq!(mock_kokoro.received().len(), 2);
        }
    }
}
