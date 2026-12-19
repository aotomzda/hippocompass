//! Device-side JSON app config store (imperative shell).
//!
//! Path resolution: `HIPPOCOMPASS_CONFIG` (full file path) >
//! `$XDG_CONFIG_HOME/hippocompass/config.json` >
//! `$HOME/.config/hippocompass/config.json`. Reads happen per use so hand
//! edits apply live; the default file is auto-created best-effort on backend
//! startup and first save (mode 0600). Saves are atomic (same-dir temp file +
//! rename) and refuse to clobber an invalid file.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use hippocompass_core::voice::{DEFAULT_SPEECH_VOICE, normalize_voice_id};

use crate::core::config::{
    AppConfig, ConfigError, DEFAULT_CONFIG_JSON, effective_speech_voice, from_json,
    with_speech_voice,
};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

/// Cloneable handle to the device config file.
#[derive(Debug, Clone)]
pub struct ClientConfigStore {
    path: Arc<PathBuf>,
    lock: Arc<Mutex<()>>,
}

fn non_empty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

/// Resolve the config file path without reading process env.
pub fn resolve_path(
    override_path: Option<&str>,
    xdg_config_home: Option<&str>,
    home: Option<&str>,
) -> PathBuf {
    if let Some(path) = non_empty(override_path) {
        return PathBuf::from(path);
    }
    if let Some(xdg) = non_empty(xdg_config_home) {
        return PathBuf::from(xdg).join("hippocompass").join("config.json");
    }
    if let Some(home) = non_empty(home) {
        return PathBuf::from(home)
            .join(".config")
            .join("hippocompass")
            .join("config.json");
    }
    PathBuf::from(".config")
        .join("hippocompass")
        .join("config.json")
}

fn warn(message: &str) {
    eprintln!("hippocompass: {message}");
}

fn lock(lock: &Mutex<()>) -> MutexGuard<'_, ()> {
    lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn io_error(error: std::io::Error) -> ConfigError {
    ConfigError::Io(error.to_string())
}

impl ClientConfigStore {
    /// Store rooted at an explicit path (tests / embedding).
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self {
            path: Arc::new(path.into()),
            lock: Arc::new(Mutex::new(())),
        }
    }

    /// Store resolved from the process environment.
    pub fn from_env() -> Self {
        let override_path = std::env::var("HIPPOCOMPASS_CONFIG").ok();
        let xdg = std::env::var("XDG_CONFIG_HOME").ok();
        let home = std::env::var("HOME").ok();
        Self::at(resolve_path(
            override_path.as_deref(),
            xdg.as_deref(),
            home.as_deref(),
        ))
    }

    #[allow(dead_code)] // used by tests/diagnostics; kept as part of the store API
    pub fn path(&self) -> &Path {
        self.path.as_path()
    }

    /// Create the default config file if and only if it does not exist yet.
    ///
    /// Existing files (valid or invalid) are never modified. Writes atomically
    /// with mode 0600 and creates parent directories best-effort.
    pub fn ensure_default_file(&self) -> Result<(), ConfigError> {
        let _guard = lock(&self.lock);
        if self.path.exists() {
            return Ok(());
        }
        write_atomic(&self.path, DEFAULT_CONFIG_JSON.as_bytes())
    }

    /// Best-effort [`ensure_default_file`] that logs a warning on failure.
    pub fn ensure_default_file_best_effort(&self) {
        if let Err(error) = self.ensure_default_file() {
            warn(&format!(
                "could not create default config {}: {error}",
                self.path.display()
            ));
        }
    }

    /// Load and validate the config. A missing file yields the default config.
    #[allow(dead_code)] // typed read API; speech uses configured_voice per request
    pub fn load(&self) -> Result<AppConfig, ConfigError> {
        match std::fs::read_to_string(&*self.path) {
            Ok(text) => from_json(&text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(AppConfig::default()),
            Err(error) => Err(io_error(error)),
        }
    }

    /// Read the configured speech voice, normalized and validated.
    ///
    /// Returns `None` (callers fall back to `DEFAULT_SPEECH_VOICE`) for a
    /// missing file, omitted/blank/null voice, invalid JSON/shape, or a
    /// syntactically invalid voice id; invalid cases warn on stderr.
    pub fn configured_voice(&self) -> Option<String> {
        let text = match std::fs::read_to_string(&*self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
            Err(error) => {
                warn(&format!(
                    "could not read config {}: {error}; using default voice {DEFAULT_SPEECH_VOICE}",
                    self.path.display()
                ));
                return None;
            }
        };
        let config = match from_json(&text) {
            Ok(config) => config,
            Err(error) => {
                warn(&format!(
                    "invalid config {}: {error}; using default voice {DEFAULT_SPEECH_VOICE}",
                    self.path.display()
                ));
                return None;
            }
        };
        let Some(voice) = effective_speech_voice(&config) else {
            warn(&format!(
                "no speech voice configured in {}; using default voice {DEFAULT_SPEECH_VOICE}",
                self.path.display()
            ));
            return None;
        };
        match normalize_voice_id(voice) {
            Ok(voice) => Some(voice.to_owned()),
            Err(_) => {
                warn(&format!(
                    "invalid speech voice {voice:?} in {}; using default voice {DEFAULT_SPEECH_VOICE}",
                    self.path.display()
                ));
                None
            }
        }
    }

    /// Atomically update `speech.voice`, preserving unknown keys.
    ///
    /// Refuses to clobber a file whose root/speech shape is invalid (no write
    /// happens) and rejects syntactically invalid voice ids.
    pub fn set_speech_voice(&self, voice: &str) -> Result<(), ConfigError> {
        let canonical = normalize_voice_id(voice.trim())
            .map(str::to_owned)
            .map_err(|_| ConfigError::InvalidVoice(voice.to_owned()))?;
        let _guard = lock(&self.lock);
        let existing = match std::fs::read_to_string(&*self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                DEFAULT_CONFIG_JSON.to_owned()
            }
            Err(error) => return Err(io_error(error)),
        };
        let updated = with_speech_voice(&existing, &canonical)?;
        write_atomic(&self.path, updated.as_bytes())
    }
}

fn create_parent_dirs(path: &Path) -> Result<(), ConfigError> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    if parent.as_os_str().is_empty() {
        return Ok(());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true).mode(0o700);
        builder.create(parent).map_err(io_error)?;
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(parent).map_err(io_error)?;
    }
    Ok(())
}

/// Write `bytes` to `path` via a unique same-directory temp file, `sync_all`,
/// and atomic rename; mode 0600 on Unix. Cleans up the temp file on error.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), ConfigError> {
    create_parent_dirs(path)?;
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("config.json");
    let tmp = parent.join(format!(
        ".{file_name}.tmp-{}-{}",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| -> std::io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(io_error(error));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::AtomicU64;

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "hippocompass-config-test-{tag}-{}-{}",
                std::process::id(),
                TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn resolve_path_prefers_override_then_xdg_then_home() {
        assert_eq!(
            resolve_path(Some("/tmp/custom.json"), Some("/xdg"), Some("/home/u")),
            PathBuf::from("/tmp/custom.json")
        );
        assert_eq!(
            resolve_path(None, Some("/xdg"), Some("/home/u")),
            PathBuf::from("/xdg/hippocompass/config.json")
        );
        assert_eq!(
            resolve_path(Some("  "), Some(""), Some("/home/u")),
            PathBuf::from("/home/u/.config/hippocompass/config.json")
        );
        assert_eq!(
            resolve_path(None, None, Some("/home/u")),
            PathBuf::from("/home/u/.config/hippocompass/config.json")
        );
        assert_eq!(
            resolve_path(None, None, None),
            PathBuf::from(".config/hippocompass/config.json")
        );
    }

    #[test]
    fn ensure_default_file_creates_template_and_does_not_clobber() {
        let dir = TempDir::new("ensure");
        let path = dir.path().join("nested").join("config.json");
        let store = ClientConfigStore::at(&path);

        store.ensure_default_file().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_CONFIG_JSON);
        #[cfg(unix)]
        assert_eq!(mode(&path), 0o600);

        // Existing invalid file is preserved untouched.
        fs::write(&path, "{ broken").unwrap();
        store.ensure_default_file().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ broken");

        // Existing valid file with custom keys is preserved untouched.
        let custom = "{\n  \"theme\": \"dark\",\n  \"speech\": {\"voice\": \"jf_alpha\"}\n}\n";
        fs::write(&path, custom).unwrap();
        store.ensure_default_file().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), custom);
    }

    #[test]
    fn load_missing_is_default_and_load_round_trips() {
        let dir = TempDir::new("load");
        let path = dir.path().join("config.json");
        let store = ClientConfigStore::at(&path);
        assert_eq!(store.load().unwrap(), AppConfig::default());
        assert_eq!(store.configured_voice(), None);

        store.ensure_default_file().unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded.speech.voice.as_deref(), Some("bf_emma"));
        assert_eq!(store.configured_voice().as_deref(), Some("bf_emma"));
    }

    #[test]
    fn set_speech_voice_preserves_unknown_keys_and_round_trips() {
        let dir = TempDir::new("set");
        let path = dir.path().join("config.json");
        fs::write(
            &path,
            "{\n  \"theme\": \"dark\",\n  \"speech\": {\n    \"voice\": \"bf_emma\",\n    \"speed\": 1.2,\n    \"future\": {\"x\": [1, 2]}\n  },\n  \"other\": true\n}\n",
        )
        .unwrap();
        let store = ClientConfigStore::at(&path);
        store.set_speech_voice("jf_alpha").unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.ends_with('\n'));
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["speech"]["voice"], "jf_alpha");
        assert_eq!(value["speech"]["speed"], 1.2);
        assert_eq!(value["speech"]["future"]["x"][1], 2);
        assert_eq!(value["theme"], "dark");
        assert_eq!(value["other"], true);
        #[cfg(unix)]
        assert_eq!(mode(&path), 0o600);
        assert_eq!(store.configured_voice().as_deref(), Some("jf_alpha"));

        // Idempotent.
        let first = fs::read_to_string(&path).unwrap();
        store.set_speech_voice("jf_alpha").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), first);
    }

    #[test]
    fn set_speech_voice_creates_missing_file_with_template_layout() {
        let dir = TempDir::new("create");
        let path = dir.path().join("a").join("b").join("config.json");
        let store = ClientConfigStore::at(&path);
        store.set_speech_voice("bf_emma").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_CONFIG_JSON);
        #[cfg(unix)]
        assert_eq!(mode(&path), 0o600);
        assert_eq!(
            store.load().unwrap().speech.voice.as_deref(),
            Some("bf_emma")
        );

        // Missing file with a different voice creates a valid config.
        let path2 = dir.path().join("other.json");
        let store2 = ClientConfigStore::at(&path2);
        store2.set_speech_voice("jf_alpha").unwrap();
        assert_eq!(
            fs::read_to_string(&path2).unwrap(),
            "{\n  \"speech\": {\n    \"voice\": \"jf_alpha\"\n  }\n}\n"
        );
    }

    #[test]
    fn set_speech_voice_refuses_to_clobber_invalid_shapes() {
        let dir = TempDir::new("noclobber");
        let path = dir.path().join("config.json");
        let store = ClientConfigStore::at(&path);

        for original in [
            "{ not json",
            "[]",
            "null",
            "{\"speech\": null}",
            "{\"speech\": []}",
            "{\"speech\": \"bf_emma\"}",
            "{\"speech\": 5}",
            "{\"speech\": {\"voice\": 1}}",
            "{\"speech\": {\"voice\": true}}",
            "{\"speech\": {\"voice\": []}}",
            "{\"speech\": {\"voice\": {\"id\": \"bf_emma\"}}}",
        ] {
            fs::write(&path, original).unwrap();
            let result = store.set_speech_voice("jf_alpha");
            assert!(result.is_err(), "expected error for {original:?}");
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                original,
                "file must stay byte-identical for {original:?}"
            );
        }

        // Syntactically invalid voice ids are rejected before touching disk.
        fs::write(&path, "{\"speech\": {\"voice\": \"bf_emma\"}}").unwrap();
        let before = fs::read_to_string(&path).unwrap();
        for bad in ["", "  ", "BAD ID", "../escape", "a/b"] {
            assert!(store.set_speech_voice(bad).is_err(), "{bad:?}");
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
        }

        // No leftover temp files in the directory.
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[test]
    fn configured_voice_validates_syntax_and_reports_bad_files_as_none() {
        let dir = TempDir::new("configured");
        let path = dir.path().join("config.json");
        let store = ClientConfigStore::at(&path);

        fs::write(&path, "{\"speech\": {\"voice\": \"  bf_emma  \"}}").unwrap();
        assert_eq!(store.configured_voice().as_deref(), Some("bf_emma"));

        fs::write(&path, "{\"speech\": {\"voice\": \"jf_alpha\"}}").unwrap();
        assert_eq!(store.configured_voice().as_deref(), Some("jf_alpha"));

        // Syntactically invalid voice -> None (warning on stderr).
        fs::write(&path, "{\"speech\": {\"voice\": \"Not A Voice!\"}}").unwrap();
        assert_eq!(store.configured_voice(), None);

        // Omitted / null / empty voice -> None.
        fs::write(&path, "{\"speech\": {}}").unwrap();
        assert_eq!(store.configured_voice(), None);
        fs::write(&path, "{\"speech\": {\"voice\": null}}").unwrap();
        assert_eq!(store.configured_voice(), None);
        fs::write(&path, "{\"speech\": {\"voice\": \"  \"}}").unwrap();
        assert_eq!(store.configured_voice(), None);

        // Invalid JSON/shape -> None and `load` errors.
        fs::write(&path, "{ broken").unwrap();
        assert_eq!(store.configured_voice(), None);
        assert!(store.load().is_err());
        fs::write(&path, "{\"speech\": []}").unwrap();
        assert_eq!(store.configured_voice(), None);
        assert!(store.load().is_err());
        assert_eq!(store.load().err(), Some(ConfigError::SpeechNotObject));
    }

    #[test]
    fn stores_share_path_and_are_cloneable() {
        let dir = TempDir::new("clone");
        let path = dir.path().join("config.json");
        let a = ClientConfigStore::at(&path);
        let b = a.clone();
        a.set_speech_voice("bf_emma").unwrap();
        assert_eq!(b.configured_voice().as_deref(), Some("bf_emma"));
        assert_eq!(a.path(), path.as_path());
    }
}
