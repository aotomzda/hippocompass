//! Local service endpoints and lifecycle scaffolding for Hippocompass.
//!
//! The architecture keeps the app server and model services as separate local
//! processes:
//!
//! - the Rust app server (domain logic, SQLite + sqlite-vec, Psychoscript),
//! - Kokoro TTS (OpenAI-compatible `POST /v1/audio/speech`),
//! - EmbeddingGemma (OpenAI-compatible `POST /v1/embeddings`).
//!
//! The Rune desktop client launches and supervises these on demand (health
//! checks, logs, shutdown). During development each service can also be run
//! manually; no process management is required for a service that is already
//! reachable at its endpoint.
//!
//! The user's standalone Voxtype installation is intentionally left alone for
//! now: dictation/voice integration is a later milestone and does not modify
//! Voxtype's setup.

/// Default bind address for the app server.
pub const DEFAULT_SERVER_ADDR: &str = "127.0.0.1:4280";
/// Default base URL for the app server.
pub const DEFAULT_SERVER_URL: &str = "http://127.0.0.1:4280";
/// Default OpenAI-compatible base URL for the Kokoro TTS service.
pub const DEFAULT_KOKORO_URL: &str = "http://127.0.0.1:8880/v1";
/// Default OpenAI-compatible base URL for the EmbeddingGemma service.
pub const DEFAULT_EMBEDDING_URL: &str = "http://127.0.0.1:8890/v1";

pub const ENV_SERVER_URL: &str = "HIPPOCOMPASS_SERVER_URL";
pub const ENV_KOKORO_URL: &str = "HIPPOCOMPASS_KOKORO_URL";
pub const ENV_EMBEDDING_URL: &str = "HIPPOCOMPASS_EMBEDDING_URL";

pub const ENV_SERVER_BIN: &str = "HIPPOCOMPASS_SERVER_BIN";
pub const ENV_KOKORO_BIN: &str = "HIPPOCOMPASS_KOKORO_BIN";
pub const ENV_EMBEDDING_BIN: &str = "HIPPOCOMPASS_EMBEDDING_BIN";

/// Resolved endpoints for the local services.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    /// Base URL of the Hippocompass app server.
    pub server: String,
    /// OpenAI-compatible base URL of the Kokoro TTS service (includes `/v1`).
    pub kokoro_tts: String,
    /// OpenAI-compatible base URL of the embedding service (includes `/v1`).
    pub embeddings: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            server: DEFAULT_SERVER_URL.to_owned(),
            kokoro_tts: DEFAULT_KOKORO_URL.to_owned(),
            embeddings: DEFAULT_EMBEDDING_URL.to_owned(),
        }
    }
}

impl Endpoints {
    /// Read endpoint overrides from the environment, falling back to defaults.
    pub fn from_env() -> Self {
        Self {
            server: env_or(ENV_SERVER_URL, DEFAULT_SERVER_URL),
            kokoro_tts: env_or(ENV_KOKORO_URL, DEFAULT_KOKORO_URL),
            embeddings: env_or(ENV_EMBEDDING_URL, DEFAULT_EMBEDDING_URL),
        }
    }

    /// OpenAI-compatible speech endpoint (`POST` with `{model, input, voice}`).
    pub fn speech_url(&self) -> String {
        format!("{}/audio/speech", self.kokoro_tts.trim_end_matches('/'))
    }

    /// OpenAI-compatible voices endpoint (`GET` returning `{model, voices}`).
    pub fn voices_url(&self) -> String {
        format!("{}/audio/voices", self.kokoro_tts.trim_end_matches('/'))
    }

    /// OpenAI-compatible embeddings endpoint.
    pub fn embeddings_url(&self) -> String {
        format!("{}/embeddings", self.embeddings.trim_end_matches('/'))
    }

    /// App server health endpoint.
    pub fn health_url(&self) -> String {
        format!("{}/health", self.server.trim_end_matches('/'))
    }
}

/// Identifiers for the local processes the Rune client supervises.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServiceKind {
    AppServer,
    KokoroTts,
    Embedding,
}

impl ServiceKind {
    pub const ALL: [ServiceKind; 3] = [
        ServiceKind::AppServer,
        ServiceKind::KokoroTts,
        ServiceKind::Embedding,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ServiceKind::AppServer => "app-server",
            ServiceKind::KokoroTts => "kokoro-tts",
            ServiceKind::Embedding => "embedding",
        }
    }

    pub fn env_bin(self) -> &'static str {
        match self {
            ServiceKind::AppServer => ENV_SERVER_BIN,
            ServiceKind::KokoroTts => ENV_KOKORO_BIN,
            ServiceKind::Embedding => ENV_EMBEDDING_BIN,
        }
    }
}

/// How the client should launch a service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceSpec {
    pub kind: ServiceKind,
    /// Executable to launch. `None` means "not configured yet": the client
    /// should expect the service to already be running at `endpoint`, or the
    /// user must set the matching `*_BIN` environment variable.
    pub program: Option<String>,
    pub args: Vec<String>,
    /// Base URL where the service is reachable.
    pub endpoint: String,
    /// Path (relative to `endpoint`) used for readiness checks.
    pub health_path: &'static str,
}

/// Build launch/health specs for the three managed local services.
pub fn service_specs(endpoints: &Endpoints) -> Vec<ServiceSpec> {
    vec![
        ServiceSpec {
            kind: ServiceKind::AppServer,
            program: env_opt(ENV_SERVER_BIN).or_else(|| Some("hippocompass-server".to_owned())),
            args: Vec::new(),
            endpoint: endpoints.server.clone(),
            health_path: "/health",
        },
        ServiceSpec {
            kind: ServiceKind::KokoroTts,
            program: env_opt(ENV_KOKORO_BIN),
            args: Vec::new(),
            endpoint: endpoints.kokoro_tts.clone(),
            health_path: "/health",
        },
        ServiceSpec {
            kind: ServiceKind::Embedding,
            program: env_opt(ENV_EMBEDDING_BIN),
            args: Vec::new(),
            endpoint: endpoints.embeddings.clone(),
            health_path: "/health",
        },
    ]
}

fn env_or(key: &str, default: &str) -> String {
    env_opt(key).unwrap_or_else(|| default.to_owned())
}

fn env_opt(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_urls_join_cleanly() {
        let endpoints = Endpoints {
            server: "http://127.0.0.1:4280/".into(),
            kokoro_tts: "http://127.0.0.1:8880/v1/".into(),
            embeddings: "http://127.0.0.1:8890/v1".into(),
        };
        assert_eq!(endpoints.health_url(), "http://127.0.0.1:4280/health");
        assert_eq!(
            endpoints.speech_url(),
            "http://127.0.0.1:8880/v1/audio/speech"
        );
        assert_eq!(
            endpoints.voices_url(),
            "http://127.0.0.1:8880/v1/audio/voices"
        );
        let defaults = Endpoints::default();
        assert_eq!(
            defaults.voices_url(),
            "http://127.0.0.1:8880/v1/audio/voices"
        );
        assert_eq!(
            endpoints.embeddings_url(),
            "http://127.0.0.1:8890/v1/embeddings"
        );
    }

    #[test]
    fn specs_cover_all_services() {
        let specs = service_specs(&Endpoints::default());
        let kinds: Vec<_> = specs.iter().map(|spec| spec.kind).collect();
        assert_eq!(kinds, ServiceKind::ALL);
        assert_eq!(specs[0].program.as_deref(), Some("hippocompass-server"));
        assert_eq!(specs[0].health_path, "/health");
    }
}
