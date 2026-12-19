//! Bounded preview cache with optional lazy disk backing.
//!
//! Preview clips are deterministic for a `(voice, preview_version)` pair, so a
//! synthesized preview can be reused for later requests and across server
//! restarts. Memory is authoritative and FIFO-evicted within fixed bounds; the
//! optional disk directory holds one WAV per key, written atomically. Disk
//! failures log once and degrade to memory-only without failing previews.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use tokio::sync::Mutex as AsyncMutex;

/// Maximum total bytes held in the preview cache (memory and disk mirror).
pub const PREVIEW_CACHE_MAX_BYTES: usize = 16 * 1024 * 1024;
/// Maximum number of preview clips held in the cache.
pub const PREVIEW_CACHE_MAX_ENTRIES: usize = 64;
/// Maximum size of a single cached preview clip.
pub const PREVIEW_CACHE_MAX_ENTRY_BYTES: usize = 1024 * 1024;

const WAV_HEADER_LEN: usize = 12;

/// Return true when `bytes` starts with a RIFF/WAVE header.
pub fn is_valid_wav(bytes: &[u8]) -> bool {
    bytes.len() >= WAV_HEADER_LEN && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE"
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct CacheKey {
    voice: String,
    version: String,
}

#[derive(Default)]
struct MemoryCache {
    entries: HashMap<CacheKey, Vec<u8>>,
    order: VecDeque<CacheKey>,
    total_bytes: usize,
}

struct Inner {
    memory: Mutex<MemoryCache>,
    single_flight: AsyncMutex<()>,
    disk_dir: Mutex<Option<PathBuf>>,
    disk_disabled: AtomicBool,
    disk_warning_logged: AtomicBool,
    temp_counter: AtomicU64,
    max_bytes: usize,
    max_entries: usize,
    max_entry_bytes: usize,
}

impl Inner {
    fn memory(&self) -> MutexGuard<'_, MemoryCache> {
        self.memory
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn disk_dir(&self) -> Option<PathBuf> {
        if self.disk_disabled.load(Ordering::Relaxed) {
            return None;
        }
        self.disk_dir
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn configured_disk_dir(&self) -> Option<PathBuf> {
        self.disk_dir
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

/// Memory-first preview cache with a lazy disk mirror. Cloning shares state.
#[derive(Clone)]
pub struct PreviewCache {
    inner: Arc<Inner>,
}

impl Default for PreviewCache {
    fn default() -> Self {
        Self::new_memory()
    }
}

impl PreviewCache {
    /// Memory-only cache (used by tests and as the default `AppState` cache).
    pub fn new_memory() -> Self {
        Self::with_limits_inner(
            None,
            PREVIEW_CACHE_MAX_BYTES,
            PREVIEW_CACHE_MAX_ENTRIES,
            PREVIEW_CACHE_MAX_ENTRY_BYTES,
        )
    }

    /// Cache backed by `<dir>/<voice>-<version>.wav` files. No filesystem
    /// access happens until the first lookup, synthesis, or clear.
    pub fn with_disk_dir(dir: impl Into<PathBuf>) -> Self {
        let cache = Self::new_memory();
        cache.set_disk_dir(dir);
        cache
    }

    /// Attach or replace the disk mirror directory. Re-enables a previously
    /// disabled disk layer (for example after the directory becomes writable).
    pub fn set_disk_dir(&self, dir: impl Into<PathBuf>) {
        *self
            .inner
            .disk_dir
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(dir.into());
        self.inner.disk_disabled.store(false, Ordering::Relaxed);
        self.inner
            .disk_warning_logged
            .store(false, Ordering::Relaxed);
    }

    /// Remove all cached entries from memory and best-effort disk files.
    pub fn clear(&self) {
        let mut memory = self.inner.memory();
        memory.entries.clear();
        memory.order.clear();
        memory.total_bytes = 0;
        drop(memory);
        if let Some(dir) = self.inner.configured_disk_dir()
            && let Ok(entries) = std::fs::read_dir(&dir)
        {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                if name.ends_with(".wav") || name.contains(".wav.tmp-") {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
    }

    /// Return the cached clip for `(voice, version)`, or synthesize it once
    /// under a single-flight lock. The boolean is `true` for a cached hit
    /// (memory or disk) and `false` when `synth` ran on a miss. Synth and
    /// validation failures are never cached.
    pub async fn get_or_synth<F, Fut>(
        &self,
        voice: &str,
        version: &str,
        synth: F,
    ) -> Result<(Vec<u8>, bool), String>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<Vec<u8>, String>>,
    {
        if let Some(bytes) = self.lookup(voice, version) {
            return Ok((bytes, true));
        }
        let _guard = self.inner.single_flight.lock().await;
        // Another request may have filled the cache while we waited.
        if let Some(bytes) = self.lookup(voice, version) {
            return Ok((bytes, true));
        }
        let bytes = synth().await?;
        validate_preview_audio(&bytes)?;
        self.store(
            &CacheKey {
                voice: voice.to_owned(),
                version: version.to_owned(),
            },
            &bytes,
        );
        Ok((bytes, false))
    }

    #[cfg(test)]
    fn with_limits(
        dir: Option<PathBuf>,
        max_bytes: usize,
        max_entries: usize,
        max_entry_bytes: usize,
    ) -> Self {
        Self::with_limits_inner(dir, max_bytes, max_entries, max_entry_bytes)
    }

    fn with_limits_inner(
        dir: Option<PathBuf>,
        max_bytes: usize,
        max_entries: usize,
        max_entry_bytes: usize,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                memory: Mutex::new(MemoryCache::default()),
                single_flight: AsyncMutex::new(()),
                disk_dir: Mutex::new(dir),
                disk_disabled: AtomicBool::new(false),
                disk_warning_logged: AtomicBool::new(false),
                temp_counter: AtomicU64::new(0),
                max_bytes,
                max_entries,
                max_entry_bytes,
            }),
        }
    }

    fn lookup(&self, voice: &str, version: &str) -> Option<Vec<u8>> {
        let key = CacheKey {
            voice: voice.to_owned(),
            version: version.to_owned(),
        };
        if let Some(bytes) = self.memory_get(&key) {
            return Some(bytes);
        }
        let bytes = self.disk_lookup(&key)?;
        self.memory_insert(key, bytes.clone());
        Some(bytes)
    }

    fn memory_get(&self, key: &CacheKey) -> Option<Vec<u8>> {
        self.inner.memory().entries.get(key).cloned()
    }

    fn memory_insert(&self, key: CacheKey, bytes: Vec<u8>) -> bool {
        if bytes.is_empty()
            || bytes.len() > self.inner.max_entry_bytes
            || bytes.len() > self.inner.max_bytes
        {
            return false;
        }
        let evicted: Vec<CacheKey> = {
            let mut memory = self.inner.memory();
            if let Some(existing) = memory.entries.remove(&key) {
                memory.total_bytes = memory.total_bytes.saturating_sub(existing.len());
                memory.order.retain(|entry| entry != &key);
            }
            memory.total_bytes += bytes.len();
            memory.entries.insert(key.clone(), bytes);
            memory.order.push_back(key.clone());
            let mut evicted = Vec::new();
            while memory.total_bytes > self.inner.max_bytes
                || memory.order.len() > self.inner.max_entries
            {
                if memory.order.len() <= 1 {
                    break;
                }
                let Some(front) = memory.order.pop_front() else {
                    break;
                };
                if let Some(removed) = memory.entries.remove(&front) {
                    memory.total_bytes = memory.total_bytes.saturating_sub(removed.len());
                }
                if front != key {
                    evicted.push(front);
                }
            }
            evicted
        };
        for old in &evicted {
            self.remove_disk_key(old);
        }
        true
    }

    fn store(&self, key: &CacheKey, bytes: &[u8]) -> bool {
        if !self.memory_insert(key.clone(), bytes.to_vec()) {
            return false;
        }
        self.disk_store(key, bytes);
        true
    }

    fn disk_lookup(&self, key: &CacheKey) -> Option<Vec<u8>> {
        if !is_safe_component(&key.voice) || !is_safe_component(&key.version) {
            return None;
        }
        let dir = self.inner.disk_dir()?;
        cleanup_stale(&dir, &key.version);
        let path = entry_path(&dir, key);
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(_) => return None,
        };
        if !meta.file_type().is_file() {
            if meta.file_type().is_symlink() {
                let _ = std::fs::remove_file(&path);
            }
            return None;
        }
        if meta.len() == 0 || meta.len() > self.inner.max_entry_bytes as u64 {
            let _ = std::fs::remove_file(&path);
            return None;
        }
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(_) => return None,
        };
        if bytes.len() > self.inner.max_entry_bytes || !is_valid_wav(&bytes) {
            let _ = std::fs::remove_file(&path);
            return None;
        }
        Some(bytes)
    }

    fn disk_store(&self, key: &CacheKey, bytes: &[u8]) {
        if !is_safe_component(&key.voice) || !is_safe_component(&key.version) {
            return;
        }
        let Some(dir) = self.inner.disk_dir() else {
            return;
        };
        if let Err(error) = self.try_disk_store(&dir, key, bytes) {
            self.inner.disk_disabled.store(true, Ordering::Relaxed);
            if !self.inner.disk_warning_logged.swap(true, Ordering::Relaxed) {
                eprintln!(
                    "hippocompass-server: preview cache disk disabled ({error}); using memory only"
                );
            }
        }
    }

    fn try_disk_store(&self, dir: &Path, key: &CacheKey, bytes: &[u8]) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
        cleanup_stale(dir, &key.version);
        let unique = self.inner.temp_counter.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(
            ".{}-{}.wav.tmp-{}-{}-{}",
            key.voice,
            key.version,
            std::process::id(),
            unique,
            unix_nanos()
        ));
        let result =
            write_temp_file(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, entry_path(dir, key)));
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        result
    }

    fn remove_disk_key(&self, key: &CacheKey) {
        if !is_safe_component(&key.voice) || !is_safe_component(&key.version) {
            return;
        }
        if let Some(dir) = self.inner.configured_disk_dir() {
            let _ = std::fs::remove_file(entry_path(&dir, key));
        }
    }
}

fn validate_preview_audio(bytes: &[u8]) -> Result<(), String> {
    if bytes.is_empty() {
        return Err("Kokoro TTS returned no audio".to_owned());
    }
    if !is_valid_wav(bytes) {
        return Err("Kokoro TTS returned invalid WAV audio".to_owned());
    }
    Ok(())
}

fn is_safe_component(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn entry_path(dir: &Path, key: &CacheKey) -> PathBuf {
    dir.join(format!("{}-{}.wav", key.voice, key.version))
}

fn cleanup_stale(dir: &Path, current_version: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let stale = if let Some(rest) = name.strip_prefix('.') {
            rest.split_once(".wav.tmp-")
                .and_then(|(stem, _)| version_of_stem(stem))
                .is_some_and(|version| version != current_version)
        } else if let Some(stem) = name.strip_suffix(".wav") {
            version_of_stem(stem).is_some_and(|version| version != current_version)
        } else {
            false
        };
        if stale {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn version_of_stem(stem: &str) -> Option<&str> {
    let (voice, version) = stem.rsplit_once('-')?;
    (is_safe_component(voice) && is_safe_component(version)).then_some(version)
}

fn write_temp_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn unix_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    fn wav(extra: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(4u32 + extra.len() as u32).to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(extra);
        bytes
    }

    fn temp_dir(tag: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "hippocompass-preview-test-{}-{tag}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn wav_files(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn wav_header_validation_checks_riff_and_wave_magic() {
        assert!(!is_valid_wav(b""));
        assert!(!is_valid_wav(b"RIFF"));
        assert!(!is_valid_wav(b"RIFF\0\0\0\0WAV"));
        assert!(!is_valid_wav(b"RIFX\0\0\0\0WAVE"));
        assert!(!is_valid_wav(b"RIFF\0\0\0\0AVI "));
        assert!(is_valid_wav(b"RIFF\0\0\0\0WAVE"));
        assert!(is_valid_wav(&wav(b"fmt data")));
    }

    #[test]
    fn cache_bounds_match_design_constants() {
        assert_eq!(PREVIEW_CACHE_MAX_BYTES, 16 * 1024 * 1024);
        assert_eq!(PREVIEW_CACHE_MAX_ENTRIES, 64);
        assert_eq!(PREVIEW_CACHE_MAX_ENTRY_BYTES, 1024 * 1024);
    }

    #[tokio::test]
    async fn memory_only_cache_returns_hit_after_miss() {
        let cache = PreviewCache::new_memory();
        let payload = wav(b"hello");
        let calls = AtomicUsize::new(0);

        let (first, hit) = cache
            .get_or_synth("bf_emma", "v1", || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(payload.clone())
            })
            .await
            .unwrap();
        assert!(!hit);
        assert_eq!(first, payload);

        let (second, hit) = cache
            .get_or_synth("bf_emma", "v1", || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(wav(b"other"))
            })
            .await
            .unwrap();
        assert!(hit);
        assert_eq!(second, payload);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // A new preview version is a miss.
        let (third, hit) = cache
            .get_or_synth("bf_emma", "v2", || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(wav(b"v2"))
            })
            .await
            .unwrap();
        assert!(!hit);
        assert_eq!(third, wav(b"v2"));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn disk_cache_persists_across_cache_instances() {
        let dir = temp_dir("persist");
        let payload = wav(b"persisted-preview");
        let first = PreviewCache::with_disk_dir(&dir);

        let (bytes, hit) = first
            .get_or_synth("bf_emma", "0123456789abcdef", || async {
                Ok(payload.clone())
            })
            .await
            .unwrap();
        assert!(!hit);
        assert_eq!(bytes, payload);
        let path = dir.join("bf_emma-0123456789abcdef.wav");
        assert_eq!(std::fs::read(&path).unwrap(), payload);
        assert_eq!(wav_files(&dir), vec!["bf_emma-0123456789abcdef.wav"]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let file_mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(file_mode, 0o600);
            let dir_mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
        }

        // A fresh cache instance (simulating a restart) loads from disk
        // without invoking synthesis.
        let second = PreviewCache::with_disk_dir(&dir);
        let calls = AtomicUsize::new(0);
        let (loaded, hit) = second
            .get_or_synth("bf_emma", "0123456789abcdef", || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(wav(b"should-not-run"))
            })
            .await
            .unwrap();
        assert!(hit);
        assert_eq!(loaded, payload);
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        // Loaded bytes are now in memory too.
        let (again, hit) = second
            .get_or_synth("bf_emma", "0123456789abcdef", || async {
                panic!("memory hit must not synthesize");
            })
            .await
            .unwrap();
        assert!(hit);
        assert_eq!(again, payload);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn fifo_eviction_removes_memory_entry_and_disk_file() {
        let dir = temp_dir("fifo");
        let cache = PreviewCache::with_limits(Some(dir.clone()), 1024, 2, 1024);
        let calls = AtomicUsize::new(0);

        for voice in ["a1", "a2"] {
            let (_, hit) = cache
                .get_or_synth(voice, "v1", || async {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Ok(wav(b"xy"))
                })
                .await
                .unwrap();
            assert!(!hit);
        }
        // A hit does not refresh FIFO order.
        let (_, hit) = cache
            .get_or_synth("a1", "v1", || async { panic!("must hit") })
            .await
            .unwrap();
        assert!(hit);
        assert_eq!(wav_files(&dir), vec!["a1-v1.wav", "a2-v1.wav"]);

        let (_, hit) = cache
            .get_or_synth("a3", "v1", || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(wav(b"xy"))
            })
            .await
            .unwrap();
        assert!(!hit);
        assert_eq!(wav_files(&dir), vec!["a2-v1.wav", "a3-v1.wav"]);

        // a1 was evicted from memory and disk, so it synthesizes again
        // (which in turn evicts a2).
        let (_, hit) = cache
            .get_or_synth("a1", "v1", || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(wav(b"xy"))
            })
            .await
            .unwrap();
        assert!(!hit);
        assert_eq!(wav_files(&dir), vec!["a1-v1.wav", "a3-v1.wav"]);
        assert_eq!(calls.load(Ordering::SeqCst), 4);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn byte_bound_evicts_oldest_entries() {
        let payload = wav(b"0123456789abcdef"); // 28 bytes
        let entry_len = payload.len();
        let cache = PreviewCache::with_limits(None, entry_len * 2 + 4, 10, 1024);
        let calls = AtomicUsize::new(0);
        for voice in ["a1", "a2", "a3"] {
            let (_, hit) = cache
                .get_or_synth(voice, "v1", || async {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Ok(payload.clone())
                })
                .await
                .unwrap();
            assert!(!hit);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 3);

        // a3 and a2 still fit; a1 was evicted for bytes.
        let (_, hit) = cache
            .get_or_synth("a3", "v1", || async { panic!("must hit") })
            .await
            .unwrap();
        assert!(hit);
        let (_, hit) = cache
            .get_or_synth("a2", "v1", || async { panic!("must hit") })
            .await
            .unwrap();
        assert!(hit);
        let (_, hit) = cache
            .get_or_synth("a1", "v1", || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(payload.clone())
            })
            .await
            .unwrap();
        assert!(!hit);
        assert_eq!(calls.load(Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn oversized_synth_result_is_returned_but_not_cached() {
        let dir = temp_dir("oversized-synth");
        let payload = wav(b"this payload is longer than the tiny test entry cap");
        let cache = PreviewCache::with_limits(Some(dir.clone()), 1024, 4, 20);
        let calls = AtomicUsize::new(0);
        for _ in 0..2 {
            let (bytes, hit) = cache
                .get_or_synth("bf_emma", "v1", || async {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Ok(payload.clone())
                })
                .await
                .unwrap();
            assert!(!hit);
            assert_eq!(bytes, payload);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert!(wav_files(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn corrupt_and_empty_files_are_removed_before_synthesis() {
        let dir = temp_dir("corrupt");
        let cache = PreviewCache::with_disk_dir(&dir);
        let version = "v1";

        for file_name in [
            format!("bf_emma-{version}.wav"),
            format!("am_michael-{version}.wav"),
        ] {
            let path = dir.join(&file_name);
            let content: &[u8] = if file_name.starts_with("bf_emma") {
                b"not a wave file"
            } else {
                b""
            };
            std::fs::write(&path, content).unwrap();
            let error = cache
                .get_or_synth(
                    &file_name[..file_name.find('-').unwrap()],
                    version,
                    || async { Err("synth failed".to_owned()) },
                )
                .await
                .unwrap_err();
            assert_eq!(error, "synth failed");
            assert!(
                !path.exists(),
                "invalid file should be removed: {file_name}"
            );
        }

        // A valid-looking file is accepted on the next request; corrupt file
        // gets replaced when synthesis succeeds.
        let corrupt_path = dir.join(format!("bf_emma-{version}.wav"));
        std::fs::write(&corrupt_path, b"garbage").unwrap();
        let payload = wav(b"fresh");
        let (bytes, hit) = cache
            .get_or_synth("bf_emma", version, || async { Ok(payload.clone()) })
            .await
            .unwrap();
        assert!(!hit);
        assert_eq!(bytes, payload);
        assert_eq!(std::fs::read(&corrupt_path).unwrap(), payload);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn oversized_disk_file_is_ignored_removed_and_resynthesized() {
        let dir = temp_dir("oversized-disk");
        let cache = PreviewCache::with_limits(Some(dir.clone()), 1024, 4, 32);
        let path = dir.join("bf_emma-v1.wav");
        let mut oversized = wav(b"0123456789abcdefghijklmnopqrstuvwxyz");
        assert!(oversized.len() > 32);
        std::fs::write(&path, &oversized).unwrap();
        oversized.clear();

        let payload = wav(b"ok");
        let (bytes, hit) = cache
            .get_or_synth("bf_emma", "v1", || async { Ok(payload.clone()) })
            .await
            .unwrap();
        assert!(!hit);
        assert_eq!(bytes, payload);
        assert_eq!(std::fs::read(&path).unwrap(), payload);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn stale_versions_are_cleaned_and_version_mismatch_misses() {
        let dir = temp_dir("stale");
        let old = wav(b"old");
        std::fs::write(dir.join("bf_emma-oldversion.wav"), &old).unwrap();
        std::fs::write(dir.join("am_michael-oldversion.wav"), &old).unwrap();
        std::fs::write(dir.join(".bf_emma-oldversion.wav.tmp-1-2-3"), &old).unwrap();

        let cache = PreviewCache::with_disk_dir(&dir);
        let calls = AtomicUsize::new(0);
        let payload_v1 = wav(b"version-one");
        let (bytes, hit) = cache
            .get_or_synth("bf_emma", "v1", || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(payload_v1.clone())
            })
            .await
            .unwrap();
        assert!(!hit);
        assert_eq!(bytes, payload_v1);
        assert_eq!(wav_files(&dir), vec!["bf_emma-v1.wav"]);
        assert!(!dir.join("am_michael-oldversion.wav").exists());

        // Version mismatch: old file is cleaned, new version synthesizes.
        let payload_v2 = wav(b"version-two");
        let (bytes, hit) = cache
            .get_or_synth("bf_emma", "v2", || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(payload_v2.clone())
            })
            .await
            .unwrap();
        assert!(!hit);
        assert_eq!(bytes, payload_v2);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(wav_files(&dir), vec!["bf_emma-v2.wav"]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn failures_are_not_cached() {
        let cache = PreviewCache::new_memory();
        let calls = AtomicUsize::new(0);

        let error = cache
            .get_or_synth("bf_emma", "v1", || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Err("upstream exploded".to_owned())
            })
            .await
            .unwrap_err();
        assert_eq!(error, "upstream exploded");
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Invalid audio from upstream is rejected and not cached either.
        for invalid in [Vec::new(), b"not a wav".to_vec()] {
            let error = cache
                .get_or_synth("bf_emma", "v1", || async {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Ok(invalid.clone())
                })
                .await
                .unwrap_err();
            if invalid.is_empty() {
                assert_eq!(error, "Kokoro TTS returned no audio");
            } else {
                assert_eq!(error, "Kokoro TTS returned invalid WAV audio");
            }
        }
        assert_eq!(calls.load(Ordering::SeqCst), 3);

        let payload = wav(b"ok");
        let (bytes, hit) = cache
            .get_or_synth("bf_emma", "v1", || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(payload.clone())
            })
            .await
            .unwrap();
        assert!(!hit);
        assert_eq!(bytes, payload);
        assert_eq!(calls.load(Ordering::SeqCst), 4);

        let (again, hit) = cache
            .get_or_synth("bf_emma", "v1", || async { panic!("must hit") })
            .await
            .unwrap();
        assert!(hit);
        assert_eq!(again, payload);
    }

    #[tokio::test]
    async fn concurrent_same_voice_miss_synthesizes_once() {
        let cache = PreviewCache::new_memory();
        let payload = wav(b"single-flight");
        let calls = AtomicUsize::new(0);

        let synth = || async {
            calls.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            Ok(payload.clone())
        };
        let (a, b, c) = tokio::join!(
            cache.get_or_synth("bf_emma", "v1", synth),
            cache.get_or_synth("bf_emma", "v1", synth),
            cache.get_or_synth("bf_emma", "v1", synth),
        );
        let results = [a.unwrap(), b.unwrap(), c.unwrap()];
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(results.iter().filter(|(_, hit)| !hit).count(), 1);
        assert_eq!(results.iter().filter(|(_, hit)| *hit).count(), 2);
        for (bytes, _) in &results {
            assert_eq!(bytes, &payload);
        }
    }

    #[tokio::test]
    async fn unwritable_disk_dir_degrades_to_memory_only() {
        let parent = temp_dir("blocked");
        let blocker = parent.join("not-a-directory");
        std::fs::write(&blocker, b"file").unwrap();
        let cache = PreviewCache::with_disk_dir(&blocker);
        let payload = wav(b"memory");

        let (bytes, hit) = cache
            .get_or_synth("bf_emma", "v1", || async { Ok(payload.clone()) })
            .await
            .unwrap();
        assert!(!hit);
        assert_eq!(bytes, payload);
        assert!(cache.inner.disk_disabled.load(Ordering::Relaxed));

        // The memory entry still serves hits.
        let (again, hit) = cache
            .get_or_synth("bf_emma", "v1", || async { panic!("must hit") })
            .await
            .unwrap();
        assert!(hit);
        assert_eq!(again, payload);
        assert!(!blocker.is_dir());

        let _ = std::fs::remove_dir_all(&parent);
    }

    #[tokio::test]
    async fn unsafe_voice_ids_never_touch_disk_paths() {
        let dir = temp_dir("unsafe");
        let cache = PreviewCache::with_disk_dir(&dir);
        let payload = wav(b"memory-only");
        let (bytes, hit) = cache
            .get_or_synth("../outside", "v1", || async { Ok(payload.clone()) })
            .await
            .unwrap();
        assert!(!hit);
        assert_eq!(bytes, payload);
        assert!(wav_files(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn clear_removes_memory_and_disk_entries() {
        let dir = temp_dir("clear");
        let cache = PreviewCache::with_disk_dir(&dir);
        let payload = wav(b"clear-me");
        let (_, hit) = cache
            .get_or_synth("bf_emma", "v1", || async { Ok(payload.clone()) })
            .await
            .unwrap();
        assert!(!hit);
        assert_eq!(wav_files(&dir), vec!["bf_emma-v1.wav"]);

        cache.clear();
        assert!(wav_files(&dir).is_empty());
        let calls = AtomicUsize::new(0);
        let (_, hit) = cache
            .get_or_synth("bf_emma", "v1", || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(payload.clone())
            })
            .await
            .unwrap();
        assert!(!hit);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
