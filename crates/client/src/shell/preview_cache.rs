//! Persisted device preview cache for voice-picker previews (shell only).
//!
//! WAV bytes live only in the backend shell (never in `CoreState`). The cache
//! is stored under `$XDG_CACHE_HOME/hippocompass/previews` (env override
//! `HIPPOCOMPASS_CACHE_DIR` = previews dir) as `<voice>-<version>.wav` files
//! plus a small `index.json`. It is bounded to 16 MiB / 64 entries with LRU
//! eviction, validates every file on load (regular file, ≤ 1 MiB, RIFF/WAVE),
//! writes atomically with mode 0600 files / 0700 dir best-effort, and falls
//! back to a memory-only cache with a stderr warning when the directory is
//! unwritable.

use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use hippocompass_core::voice::normalize_voice_id;
use serde::{Deserialize, Serialize};

/// Largest single preview WAV accepted from cache or network.
pub const MAX_PREVIEW_BYTES: usize = 1024 * 1024;
/// Total byte budget for the device preview cache.
pub const MAX_CACHE_BYTES: usize = 16 * 1024 * 1024;
/// Maximum number of cached preview entries.
pub const MAX_CACHE_ENTRIES: usize = 64;

const INDEX_SCHEMA: u32 = 1;
const INDEX_FILE: &str = "index.json";
const TEMP_PREFIX: &str = ".tmp-";
static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CacheIndex {
    schema: u32,
    version: String,
    #[serde(default)]
    next_tick: u64,
    #[serde(default)]
    entries: Vec<CacheIndexEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CacheIndexEntry {
    voice: String,
    bytes: usize,
    #[serde(default)]
    last_used: u64,
}

#[derive(Debug, Clone)]
struct Entry {
    voice: String,
    version: String,
    data: Vec<u8>,
    last_used: u64,
}

#[derive(Debug)]
struct Inner {
    dir: PathBuf,
    loaded: bool,
    writable: bool,
    warned_unwritable: bool,
    version: Option<String>,
    next_tick: u64,
    entries: Vec<Entry>,
}

/// Cloneable handle to the device preview cache.
#[derive(Debug, Clone)]
pub struct PreviewCache {
    inner: Arc<Mutex<Inner>>,
}

fn non_empty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

/// Resolve the preview cache directory without reading process env.
pub fn resolve_preview_cache_dir(
    override_dir: Option<&str>,
    xdg_cache_home: Option<&str>,
    home: Option<&str>,
) -> PathBuf {
    if let Some(dir) = non_empty(override_dir) {
        return PathBuf::from(dir);
    }
    if let Some(xdg) = non_empty(xdg_cache_home) {
        return PathBuf::from(xdg).join("hippocompass").join("previews");
    }
    if let Some(home) = non_empty(home) {
        return PathBuf::from(home)
            .join(".cache")
            .join("hippocompass")
            .join("previews");
    }
    PathBuf::from(".cache")
        .join("hippocompass")
        .join("previews")
}

fn warn(message: &str) {
    eprintln!("hippocompass: {message}");
}

fn lock(inner: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    inner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A voice id is a safe filename component when it is syntactically valid and
/// contains only lowercase ASCII letters/digits/underscore/hyphen.
fn is_safe_voice(voice: &str) -> bool {
    let Ok(canonical) = normalize_voice_id(voice) else {
        return false;
    };
    if canonical != voice || canonical.is_empty() || canonical.len() > 64 {
        return false;
    }
    canonical
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
}

/// A preview version is a safe filename component: starts alphanumeric, then
/// ASCII alphanumerics plus `-`, `_`, `.`; at most 96 chars.
pub fn is_safe_version(version: &str) -> bool {
    if version.is_empty() || version.len() > 96 {
        return false;
    }
    let mut chars = version.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphanumeric()
        && chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
}

/// Validate an in-memory WAV buffer: RIFF/WAVE header, consistent declared
/// size, well-formed chunks with `fmt ` and `data`.
pub fn is_valid_wav(bytes: &[u8]) -> bool {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return false;
    }
    let declared = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    if declared < 4 {
        return false;
    }
    let Some(end) = declared.checked_add(8) else {
        return false;
    };
    if end > bytes.len() {
        return false;
    }
    let mut pos = 12usize;
    let mut saw_fmt = false;
    let mut saw_data = false;
    while pos + 8 <= end {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        let body = pos + 8;
        let Some(chunk_end) = body.checked_add(size) else {
            return false;
        };
        if chunk_end > end {
            return false;
        }
        if id == b"fmt " {
            if size < 16 {
                return false;
            }
            saw_fmt = true;
        } else if id == b"data" {
            saw_data = true;
        }
        pos = chunk_end + (size & 1);
    }
    saw_fmt && saw_data
}

impl PreviewCache {
    /// Cache rooted at an explicit directory (tests / embedding).
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                dir: dir.into(),
                loaded: false,
                writable: true,
                warned_unwritable: false,
                version: None,
                next_tick: 0,
                entries: Vec::new(),
            })),
        }
    }

    /// Cache resolved from the process environment (`HIPPOCOMPASS_CACHE_DIR` >
    /// `XDG_CACHE_HOME` > `HOME/.cache`). No disk I/O happens until first use.
    pub fn from_env() -> Self {
        let override_dir = std::env::var("HIPPOCOMPASS_CACHE_DIR").ok();
        let xdg = std::env::var("XDG_CACHE_HOME").ok();
        let home = std::env::var("HOME").ok();
        Self::at(resolve_preview_cache_dir(
            override_dir.as_deref(),
            xdg.as_deref(),
            home.as_deref(),
        ))
    }

    #[allow(dead_code)] // used by tests; handy for diagnostics
    pub fn dir(&self) -> PathBuf {
        lock(&self.inner).dir.clone()
    }

    /// Preview catalog version currently associated with the cache.
    pub fn version(&self) -> Option<String> {
        let mut inner = lock(&self.inner);
        ensure_loaded(&mut inner);
        inner.version.clone()
    }

    /// Number of cached entries (memory or persisted).
    #[allow(dead_code)] // used by tests/diagnostics
    pub fn len(&self) -> usize {
        let mut inner = lock(&self.inner);
        ensure_loaded(&mut inner);
        inner.entries.len()
    }

    /// Total bytes currently held by the cache.
    #[allow(dead_code)] // used by tests/diagnostics
    pub fn total_bytes(&self) -> usize {
        let mut inner = lock(&self.inner);
        ensure_loaded(&mut inner);
        total_bytes(&inner.entries)
    }

    /// Look up a validated cached preview WAV, bumping its LRU tick on a hit.
    pub fn get(&self, voice: &str, version: &str) -> Option<Vec<u8>> {
        let voice = voice.trim();
        if !is_safe_voice(voice) {
            return None;
        }
        let version = version.trim();
        let mut inner = lock(&self.inner);
        ensure_loaded(&mut inner);
        let index = inner
            .entries
            .iter()
            .position(|entry| entry.voice == voice && entry.version == version)?;
        if !is_valid_wav(&inner.entries[index].data) {
            // Corrupt memory entry: drop it (memory + disk) and report a miss.
            let entry = inner.entries.remove(index);
            delete_entry_file(&inner.dir, &entry);
            persist_index(&mut inner);
            return None;
        }
        inner.next_tick = inner.next_tick.saturating_add(1).max(1);
        let tick = inner.next_tick;
        inner.entries[index].last_used = tick;
        let data = inner.entries[index].data.clone();
        persist_index(&mut inner);
        Some(data)
    }

    /// Validate and store preview bytes. Failed validation is never cached.
    ///
    /// Returns whether the bytes are now in the (memory or persisted) cache.
    /// An unwritable directory degrades to memory-only without failing.
    pub fn put(&self, voice: &str, version: &str, bytes: &[u8]) -> bool {
        let voice = voice.trim();
        if !is_safe_voice(voice) {
            return false;
        }
        if bytes.is_empty() || bytes.len() > MAX_PREVIEW_BYTES || !is_valid_wav(bytes) {
            return false;
        }
        let version = version.trim();
        let mut inner = lock(&self.inner);
        ensure_loaded(&mut inner);
        let version_safe = is_safe_version(version);
        if inner.version.is_none() && version_safe {
            inner.version = Some(version.to_owned());
        }
        inner.next_tick = inner.next_tick.saturating_add(1).max(1);
        let tick = inner.next_tick;
        // Replacing the same (voice, version) entry keeps a fresh LRU tick.
        inner
            .entries
            .retain(|entry| !(entry.voice == voice && entry.version == version));
        inner.entries.push(Entry {
            voice: voice.to_owned(),
            version: version.to_owned(),
            data: bytes.to_vec(),
            last_used: tick,
        });
        if inner.writable && version_safe {
            if let Some(path) = entry_path(&inner.dir, voice, version) {
                if let Err(error) = write_private_atomic(&inner.dir, &path, bytes) {
                    mark_unwritable(&mut inner, &error);
                }
            }
        }
        enforce_bounds(&mut inner);
        persist_index(&mut inner);
        true
    }

    /// Remove every cached entry for `voice` (memory and disk).
    pub fn evict(&self, voice: &str) {
        let voice = voice.trim();
        let mut inner = lock(&self.inner);
        ensure_loaded(&mut inner);
        let mut removed = Vec::new();
        inner.entries.retain(|entry| {
            if entry.voice == voice {
                removed.push(entry.clone());
                false
            } else {
                true
            }
        });
        if removed.is_empty() {
            return;
        }
        for entry in &removed {
            delete_entry_file(&inner.dir, entry);
        }
        persist_index(&mut inner);
    }

    /// Synchronize the cache with a catalog `preview_version`.
    ///
    /// On a different version all stale entries and files are cleared and the
    /// new version is recorded. Returns `true` when a version change (or first
    /// version set) cleared/updated the cache.
    pub fn sync_catalog_version(&self, version: &str) -> bool {
        let version = version.trim();
        if version.is_empty() {
            return false;
        }
        let mut inner = lock(&self.inner);
        ensure_loaded(&mut inner);
        let same_version = inner.version.as_deref() == Some(version);
        let all_current = inner.entries.iter().all(|entry| entry.version == version);
        if same_version && all_current {
            return false;
        }
        let removed = std::mem::take(&mut inner.entries);
        for entry in &removed {
            delete_entry_file(&inner.dir, entry);
        }
        if inner.writable {
            // Remove any other stale wav/temp files left in the cache dir.
            cleanup_dir(&inner.dir, &HashSet::new());
        }
        inner.version = Some(version.to_owned());
        persist_index(&mut inner);
        true
    }
}

fn total_bytes(entries: &[Entry]) -> usize {
    entries.iter().map(|entry| entry.data.len()).sum()
}

fn entry_path(dir: &Path, voice: &str, version: &str) -> Option<PathBuf> {
    if !is_safe_voice(voice) || !is_safe_version(version) {
        return None;
    }
    Some(dir.join(format!("{voice}-{version}.wav")))
}

fn delete_entry_file(dir: &Path, entry: &Entry) {
    if let Some(path) = entry_path(dir, &entry.voice, &entry.version) {
        let _ = std::fs::remove_file(path);
    }
}

fn ensure_loaded(inner: &mut Inner) {
    if inner.loaded {
        return;
    }
    inner.loaded = true;
    inner.writable = true;
    if let Err(error) = create_private_dir(&inner.dir) {
        mark_unwritable(
            inner,
            &std::io::Error::new(error.kind(), format!("{}: {error}", inner.dir.display())),
        );
        return;
    }
    let index_path = inner.dir.join(INDEX_FILE);
    let mut entries: Vec<Entry> = Vec::new();
    let mut version: Option<String> = None;
    let mut next_tick: u64 = 0;
    let mut keep_names: HashSet<String> = HashSet::new();

    match std::fs::read_to_string(&index_path) {
        Ok(text) => {
            if let Ok(index) = serde_json::from_str::<CacheIndex>(&text)
                && index.schema == INDEX_SCHEMA
                && is_safe_version(&index.version)
            {
                let mut seen: HashSet<String> = HashSet::new();
                for entry in index.entries {
                    if entries.len() >= MAX_CACHE_ENTRIES {
                        break;
                    }
                    if !is_safe_voice(&entry.voice) || !seen.insert(entry.voice.clone()) {
                        continue;
                    }
                    let Some(path) = entry_path(&inner.dir, &entry.voice, &index.version) else {
                        continue;
                    };
                    let Some(data) = read_validated_wav(&path, entry.bytes) else {
                        // Corrupt, truncated, symlinked, or oversized -> delete.
                        let _ = std::fs::remove_file(&path);
                        continue;
                    };
                    next_tick = next_tick.max(entry.last_used);
                    if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
                        keep_names.insert(name.to_owned());
                    }
                    entries.push(Entry {
                        voice: entry.voice,
                        version: index.version.clone(),
                        data,
                        last_used: entry.last_used,
                    });
                }
                next_tick = next_tick.max(index.next_tick);
                version = Some(index.version);
            }
            // An invalid or unsupported index is ignored: stale files are
            // removed below and the cache starts empty.
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            mark_unwritable(
                inner,
                &std::io::Error::new(error.kind(), format!("{}: {error}", inner.dir.display())),
            );
            return;
        }
    }

    if inner.writable {
        cleanup_dir(&inner.dir, &keep_names);
    }
    inner.version = version;
    inner.next_tick = next_tick.max(1);
    inner.entries = entries;
    // Entries without a recorded version stay unpersisted until a catalog
    // version arrives.
    enforce_bounds(inner);
    inner.next_tick = inner.next_tick.saturating_add(1).max(1);
}

fn read_validated_wav(path: &Path, expected_bytes: usize) -> Option<Vec<u8>> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    let len = meta.len() as usize;
    if len == 0 || len > MAX_PREVIEW_BYTES {
        return None;
    }
    if expected_bytes != 0 && len != expected_bytes {
        return None;
    }
    let data = std::fs::read(path).ok()?;
    if data.len() != len || !is_valid_wav(&data) {
        return None;
    }
    Some(data)
}

fn enforce_bounds(inner: &mut Inner) {
    loop {
        let bytes = total_bytes(&inner.entries);
        if inner.entries.len() <= MAX_CACHE_ENTRIES && bytes <= MAX_CACHE_BYTES {
            break;
        }
        let Some((index, _)) = inner
            .entries
            .iter()
            .enumerate()
            .min_by_key(|(index, entry)| (entry.last_used, *index))
        else {
            break;
        };
        let entry = inner.entries.remove(index);
        delete_entry_file(&inner.dir, &entry);
    }
}

fn persist_index(inner: &mut Inner) {
    if !inner.writable {
        return;
    }
    let Some(version) = inner.version.clone() else {
        return;
    };
    if !is_safe_version(&version) {
        return;
    }
    let index = CacheIndex {
        schema: INDEX_SCHEMA,
        version: version.clone(),
        next_tick: inner.next_tick,
        entries: inner
            .entries
            .iter()
            .filter(|entry| entry.version == version)
            .map(|entry| CacheIndexEntry {
                voice: entry.voice.clone(),
                bytes: entry.data.len(),
                last_used: entry.last_used,
            })
            .collect(),
    };
    let mut json = match serde_json::to_string_pretty(&index) {
        Ok(json) => json,
        Err(_) => return,
    };
    json.push('\n');
    let path = inner.dir.join(INDEX_FILE);
    if let Err(error) = write_private_atomic(&inner.dir, &path, json.as_bytes()) {
        mark_unwritable(inner, &error);
    }
}

fn mark_unwritable(inner: &mut Inner, error: &std::io::Error) {
    inner.writable = false;
    if !inner.warned_unwritable {
        inner.warned_unwritable = true;
        warn(&format!(
            "preview cache {} is not writable ({error}); using memory-only cache",
            inner.dir.display()
        ));
    }
}

fn cleanup_dir(dir: &Path, keep_names: &HashSet<String>) {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read_dir.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name == INDEX_FILE || keep_names.contains(name) {
            continue;
        }
        if name.ends_with(".wav") || name.starts_with(TEMP_PREFIX) {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_file() || file_type.is_symlink() {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true).mode(0o700);
        builder.create(dir)?;
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir)?;
    }
    Ok(())
}

fn write_private_atomic(dir: &Path, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = dir.join(format!(
        "{TEMP_PREFIX}{}-{}",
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
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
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
                "hippocompass-preview-cache-test-{tag}-{}-{}",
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

    fn wav(payload_len: usize) -> Vec<u8> {
        let data_len = payload_len;
        let pad = data_len & 1;
        let riff_size = 4 + (8 + 16) + (8 + data_len + pad);
        let mut out = Vec::with_capacity(8 + riff_size);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(riff_size as u32).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&16000u32.to_le_bytes());
        out.extend_from_slice(&32000u32.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data_len as u32).to_le_bytes());
        out.extend(std::iter::repeat_n(0x5Au8, data_len));
        if pad == 1 {
            out.push(0);
        }
        out
    }

    fn voice_name(index: usize) -> String {
        let first = (b'a' + (index / 26) as u8) as char;
        let second = (b'a' + (index % 26) as u8) as char;
        format!("bf_{first}{second}")
    }

    fn sized_wav(total_len: usize) -> Vec<u8> {
        let payload = total_len - 44;
        let bytes = wav(payload);
        assert_eq!(bytes.len(), total_len);
        bytes
    }

    #[test]
    fn resolve_dir_prefers_override_then_xdg_then_home() {
        assert_eq!(
            resolve_preview_cache_dir(Some("/tmp/p"), Some("/xdg"), Some("/home/u")),
            PathBuf::from("/tmp/p")
        );
        assert_eq!(
            resolve_preview_cache_dir(None, Some("/xdg"), Some("/home/u")),
            PathBuf::from("/xdg/hippocompass/previews")
        );
        assert_eq!(
            resolve_preview_cache_dir(Some(" "), Some(""), Some("/home/u")),
            PathBuf::from("/home/u/.cache/hippocompass/previews")
        );
        assert_eq!(
            resolve_preview_cache_dir(None, None, Some("/home/u")),
            PathBuf::from("/home/u/.cache/hippocompass/previews")
        );
        assert_eq!(
            resolve_preview_cache_dir(None, None, None),
            PathBuf::from(".cache/hippocompass/previews")
        );
    }

    #[test]
    fn wav_validation_accepts_good_and_rejects_corrupt_or_truncated() {
        let good = wav(100);
        assert!(is_valid_wav(&good));
        assert!(is_valid_wav(&wav(0)));
        assert!(is_valid_wav(&wav(3))); // odd-length padded data chunk

        assert!(!is_valid_wav(&[]));
        assert!(!is_valid_wav(b"RIFF"));
        assert!(!is_valid_wav(b"not a wav file at all"));
        let mut bad_magic = good.clone();
        bad_magic[0] = b'X';
        assert!(!is_valid_wav(&bad_magic));
        let mut bad_wave = good.clone();
        bad_wave[8] = b'X';
        assert!(!is_valid_wav(&bad_wave));

        // Truncated header / data.
        assert!(!is_valid_wav(&good[..12]));
        assert!(!is_valid_wav(&good[..good.len() - 1]));
        assert!(!is_valid_wav(&good[..20]));

        // Declared RIFF size larger than actual bytes.
        let mut lying = good.clone();
        lying[4..8].copy_from_slice(&(10_000u32).to_le_bytes());
        assert!(!is_valid_wav(&lying));

        // Missing fmt chunk.
        let mut no_fmt = Vec::new();
        no_fmt.extend_from_slice(b"RIFF");
        no_fmt.extend_from_slice(&(4u32 + 8 + 4).to_le_bytes());
        no_fmt.extend_from_slice(b"WAVE");
        no_fmt.extend_from_slice(b"data");
        no_fmt.extend_from_slice(&4u32.to_le_bytes());
        no_fmt.extend_from_slice(&[1, 2, 3, 4]);
        assert!(!is_valid_wav(&no_fmt));
    }

    #[test]
    fn safe_version_and_voice_validation() {
        for good in ["1", "v1", "preview-2026.12", "hash_abc123"] {
            assert!(is_safe_version(good), "{good}");
        }
        for bad in ["", " ", "../x", "a/b", ".hidden", "a b", "x:y", "é"] {
            assert!(!is_safe_version(bad), "{bad}");
        }
        assert!(is_safe_voice("bf_emma"));
        assert!(is_safe_voice("jf_alpha"));
        assert!(!is_safe_voice("../evil"));
        assert!(!is_safe_voice("a/b"));
        assert!(!is_safe_voice(""));
        assert!(!is_safe_voice("BF_EMMA"));
        assert!(!is_safe_voice("bf_emma.wav"));
    }

    #[test]
    fn put_persists_across_instances_with_modes_and_validates_on_load() {
        let dir = TempDir::new("persist");
        let cache_dir = dir.path().join("previews");
        let bytes = wav(220);
        {
            let cache = PreviewCache::at(&cache_dir);
            assert_eq!(cache.version(), None);
            assert!(cache.put("bf_emma", "pv1", &bytes));
            assert_eq!(cache.len(), 1);
            assert_eq!(cache.total_bytes(), bytes.len());
            assert_eq!(
                cache.get("bf_emma", "pv1").as_deref(),
                Some(bytes.as_slice())
            );
        }
        let wav_path = cache_dir.join("bf_emma-pv1.wav");
        let index_path = cache_dir.join("index.json");
        assert!(wav_path.is_file());
        assert!(index_path.is_file());
        #[cfg(unix)]
        {
            assert_eq!(mode(&wav_path), 0o600);
            assert_eq!(mode(&index_path), 0o600);
            assert_eq!(mode(&cache_dir), 0o700);
        }
        let index_text = fs::read_to_string(&index_path).unwrap();
        let index_json: serde_json::Value = serde_json::from_str(&index_text).unwrap();
        assert_eq!(index_json["schema"], 1);
        assert_eq!(index_json["version"], "pv1");
        assert_eq!(index_json["entries"][0]["voice"], "bf_emma");
        assert_eq!(index_json["entries"][0]["bytes"], bytes.len());
        assert!(index_text.ends_with('\n'));

        // Fresh instance loads persisted entry (no network) and version.
        let reloaded = PreviewCache::at(&cache_dir);
        assert_eq!(reloaded.version().as_deref(), Some("pv1"));
        assert_eq!(reloaded.len(), 1);
        assert_eq!(
            reloaded.get("bf_emma", "pv1").as_deref(),
            Some(bytes.as_slice())
        );
        assert_eq!(reloaded.get("bf_emma", "other"), None);
        assert_eq!(reloaded.get("jf_alpha", "pv1"), None);
        assert_eq!(
            reloaded.get("bf_emma", "pv1").as_deref(),
            Some(bytes.as_slice())
        );

        // No temp files left behind.
        let leftovers: Vec<_> = fs::read_dir(&cache_dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(TEMP_PREFIX))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[test]
    fn put_rejects_invalid_bytes_voices_and_unsafe_versions() {
        let dir = TempDir::new("invalid");
        let cache = PreviewCache::at(dir.path().join("previews"));
        assert!(!cache.put("bf_emma", "pv1", &[]));
        assert!(!cache.put("bf_emma", "pv1", b"not wav"));
        assert!(!cache.put("bf_emma", "pv1", &wav(100)[..30]));
        let too_big = vec![0u8; MAX_PREVIEW_BYTES + 1];
        assert!(!cache.put("bf_emma", "pv1", &too_big));
        assert!(!cache.put("../evil", "pv1", &wav(10)));
        assert!(!cache.put("a/b", "pv1", &wav(10)));
        assert_eq!(cache.len(), 0);
        assert!(!cache.dir().join("bf_emma-pv1.wav").exists());

        // Unsafe version stays memory-only (never becomes a filename).
        assert!(cache.put("bf_emma", "../pv", &wav(12)));
        assert_eq!(cache.get("bf_emma", "../pv"), Some(wav(12)));
        assert!(!cache.dir().join("../pv").exists());
        let files: Vec<_> = fs::read_dir(cache.dir())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".wav"))
            .collect();
        assert!(files.is_empty(), "{files:?}");
    }

    #[test]
    fn corrupt_truncated_oversized_and_symlink_files_become_misses_and_are_deleted() {
        let dir = TempDir::new("corrupt");
        let cache_dir = dir.path().join("previews");
        let good = wav(120);
        {
            let cache = PreviewCache::at(&cache_dir);
            assert!(cache.put("bf_emma", "pv1", &good));
            assert!(cache.put("bf_alpha", "pv1", &good));
            assert!(cache.put("bf_beta", "pv1", &good));
            assert!(cache.put("bf_gamma", "pv1", &good));
        }
        // Truncate one, corrupt another, oversize another (not matching index size).
        fs::write(cache_dir.join("bf_emma-pv1.wav"), &good[..good.len() - 5]).unwrap();
        let mut garbage = good.clone();
        garbage.extend_from_slice(&[0u8; 4]); // size mismatch + trailing garbage
        fs::write(cache_dir.join("bf_alpha-pv1.wav"), garbage).unwrap();
        fs::write(cache_dir.join("bf_beta-pv1.wav"), vec![b'x'; 200]).unwrap();
        // Replace bf_gamma-pv1.wav with a symlink to a valid wav outside the dir.
        let outside = dir.path().join("outside.wav");
        fs::write(&outside, &good).unwrap();
        fs::remove_file(cache_dir.join("bf_gamma-pv1.wav")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, cache_dir.join("bf_gamma-pv1.wav")).unwrap();

        let cache = PreviewCache::at(&cache_dir);
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.get("bf_emma", "pv1"), None);
        assert_eq!(cache.get("bf_alpha", "pv1"), None);
        assert_eq!(cache.get("bf_beta", "pv1"), None);
        assert_eq!(cache.get("bf_gamma", "pv1"), None);
        for voice in ["bf_emma", "bf_alpha", "bf_beta", "bf_gamma"] {
            assert!(!cache_dir.join(format!("{voice}-pv1.wav")).exists());
        }
        // The symlink target (outside the cache dir) must not be deleted.
        assert!(outside.is_file());

        // Cache remains usable after cleaning.
        assert!(cache.put("bf_emma", "pv1", &good));
        assert_eq!(cache.get("bf_emma", "pv1"), Some(good));
    }

    #[test]
    fn invalid_index_is_ignored_and_stale_files_cleaned() {
        let dir = TempDir::new("badindex");
        let cache_dir = dir.path().join("previews");
        fs::create_dir_all(&cache_dir).unwrap();
        fs::write(cache_dir.join("index.json"), "{ broken").unwrap();
        fs::write(cache_dir.join("bf_emma-pv1.wav"), wav(64)).unwrap();
        fs::write(cache_dir.join(".tmp-123-4"), b"junk").unwrap();
        fs::write(cache_dir.join("notes.txt"), b"keep me").unwrap();

        let cache = PreviewCache::at(&cache_dir);
        assert_eq!(cache.version(), None);
        assert_eq!(cache.len(), 0);
        assert!(!cache_dir.join("bf_emma-pv1.wav").exists());
        assert!(!cache_dir.join(".tmp-123-4").exists());
        assert!(cache_dir.join("notes.txt").exists(), "unrelated files kept");

        assert!(cache.put("bf_emma", "pv1", &wav(64)));
        let index: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(cache_dir.join("index.json")).unwrap())
                .unwrap();
        assert_eq!(index["schema"], 1);
        assert_eq!(index["version"], "pv1");
    }

    #[test]
    fn entry_bound_evicts_least_recently_used_and_deletes_files() {
        let dir = TempDir::new("entries");
        let cache_dir = dir.path().join("previews");
        let cache = PreviewCache::at(&cache_dir);
        let small = wav(32);
        for index in 0..MAX_CACHE_ENTRIES {
            assert!(cache.put(&voice_name(index), "pv1", &small));
        }
        assert_eq!(cache.len(), MAX_CACHE_ENTRIES);
        assert_eq!(cache.get(&voice_name(0), "pv1"), Some(small.clone()));
        // Inserting the 65th evicts the least recently used (v1, not bumped v0).
        let newest = voice_name(MAX_CACHE_ENTRIES);
        assert!(cache.put(&newest, "pv1", &small));
        assert_eq!(cache.len(), MAX_CACHE_ENTRIES);
        assert_eq!(cache.get(&voice_name(0), "pv1"), Some(small.clone()));
        assert_eq!(cache.get(&voice_name(1), "pv1"), None);
        assert!(
            !cache_dir
                .join(format!("{}-pv1.wav", voice_name(1)))
                .exists()
        );
        assert!(
            cache_dir
                .join(format!("{}-pv1.wav", voice_name(0)))
                .exists()
        );
        assert!(cache_dir.join(format!("{newest}-pv1.wav")).exists());
        // Persisted index matches memory.
        let index: CacheIndex =
            serde_json::from_str(&fs::read_to_string(cache_dir.join("index.json")).unwrap())
                .unwrap();
        assert_eq!(index.entries.len(), MAX_CACHE_ENTRIES);
        assert!(
            index
                .entries
                .iter()
                .all(|entry| entry.voice != voice_name(1))
        );
    }

    #[test]
    fn byte_bound_evicts_oldest_until_within_16_mib() {
        let dir = TempDir::new("bytes");
        let cache_dir = dir.path().join("previews");
        let cache = PreviewCache::at(&cache_dir);
        let one_mib = sized_wav(MAX_PREVIEW_BYTES);
        let count = MAX_CACHE_BYTES / MAX_PREVIEW_BYTES + 1; // 17
        for index in 0..count {
            assert!(cache.put(&voice_name(index), "pv1", &one_mib));
        }
        assert_eq!(cache.len(), MAX_CACHE_BYTES / MAX_PREVIEW_BYTES);
        assert!(cache.total_bytes() <= MAX_CACHE_BYTES);
        assert_eq!(cache.get(&voice_name(0), "pv1"), None);
        assert!(
            !cache_dir
                .join(format!("{}-pv1.wav", voice_name(0)))
                .exists()
        );
        assert_eq!(cache.get(&voice_name(count - 1), "pv1"), Some(one_mib));
    }

    #[test]
    fn evict_removes_memory_and_disk_entries() {
        let dir = TempDir::new("evict");
        let cache_dir = dir.path().join("previews");
        let cache = PreviewCache::at(&cache_dir);
        let bytes = wav(48);
        assert!(cache.put("bf_emma", "pv1", &bytes));
        assert!(cache.put("jf_alpha", "pv1", &bytes));
        assert!(cache_dir.join("bf_emma-pv1.wav").exists());
        cache.evict("bf_emma");
        assert_eq!(cache.get("bf_emma", "pv1"), None);
        assert!(!cache_dir.join("bf_emma-pv1.wav").exists());
        assert_eq!(cache.get("jf_alpha", "pv1"), Some(bytes));
        let reloaded = PreviewCache::at(&cache_dir);
        assert_eq!(reloaded.len(), 1);
        assert_eq!(reloaded.get("bf_emma", "pv1"), None);
        assert_eq!(reloaded.get("jf_alpha", "pv1"), Some(wav(48)));
    }

    #[test]
    fn version_change_clears_stale_entries_and_files() {
        let dir = TempDir::new("version");
        let cache_dir = dir.path().join("previews");
        let cache = PreviewCache::at(&cache_dir);
        let bytes = wav(64);
        // First sync records version without entries.
        assert!(cache.sync_catalog_version("pv1"));
        assert!(!cache.sync_catalog_version("pv1"));
        assert!(cache.put("bf_emma", "pv1", &bytes));
        assert!(cache.put("jf_alpha", "pv1", &bytes));
        assert!(cache_dir.join("bf_emma-pv1.wav").exists());

        // Same version keeps entries.
        assert!(!cache.sync_catalog_version("pv1"));
        assert_eq!(cache.len(), 2);

        // Different version clears memory + disk and updates the version.
        assert!(cache.sync_catalog_version("pv2"));
        assert_eq!(cache.version().as_deref(), Some("pv2"));
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.get("bf_emma", "pv1"), None);
        assert!(!cache_dir.join("bf_emma-pv1.wav").exists());
        assert!(!cache_dir.join("jf_alpha-pv1.wav").exists());
        let index: CacheIndex =
            serde_json::from_str(&fs::read_to_string(cache_dir.join("index.json")).unwrap())
                .unwrap();
        assert_eq!(index.version, "pv2");
        assert!(index.entries.is_empty());

        // New version works and persists.
        assert!(cache.put("bf_emma", "pv2", &bytes));
        let reloaded = PreviewCache::at(&cache_dir);
        assert_eq!(reloaded.version().as_deref(), Some("pv2"));
        assert_eq!(reloaded.get("bf_emma", "pv2"), Some(bytes));
    }

    #[test]
    fn stale_version_on_disk_is_cleared_when_catalog_version_differs() {
        let dir = TempDir::new("stale");
        let cache_dir = dir.path().join("previews");
        {
            let cache = PreviewCache::at(&cache_dir);
            cache.sync_catalog_version("pv1");
            assert!(cache.put("bf_emma", "pv1", &wav(40)));
        }
        assert!(cache_dir.join("bf_emma-pv1.wav").exists());
        let cache = PreviewCache::at(&cache_dir);
        // Without syncing, old-version entries never match a new version lookup.
        assert_eq!(cache.get("bf_emma", "pv2"), None);
        assert!(cache.sync_catalog_version("pv2"));
        assert_eq!(cache.len(), 0);
        assert!(!cache_dir.join("bf_emma-pv1.wav").exists());
        let index: CacheIndex =
            serde_json::from_str(&fs::read_to_string(cache_dir.join("index.json")).unwrap())
                .unwrap();
        assert_eq!(index.version, "pv2");
        assert!(index.entries.is_empty());
    }

    #[test]
    fn unwritable_directory_falls_back_to_memory_only_cache() {
        let dir = TempDir::new("unwritable");
        // A regular file where the cache directory should be makes the dir
        // impossible to create even for root-like privilege.
        let blocked = dir.path().join("previews");
        fs::write(&blocked, b"not a directory").unwrap();
        let cache = PreviewCache::at(&blocked);
        let bytes = wav(80);
        assert!(cache.put("bf_emma", "pv1", &bytes));
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.get("bf_emma", "pv1"), Some(bytes.clone()));
        assert_eq!(cache.version().as_deref(), Some("pv1"));
        assert!(cache.sync_catalog_version("pv2"));
        assert_eq!(cache.len(), 0);
        assert!(cache.put("jf_alpha", "pv2", &bytes));
        assert_eq!(cache.get("jf_alpha", "pv2"), Some(bytes));
        // The blocking file was never overwritten/removed.
        assert_eq!(fs::read(&blocked).unwrap(), b"not a directory");
    }

    #[test]
    fn clones_share_state() {
        let dir = TempDir::new("clone");
        let a = PreviewCache::at(dir.path().join("previews"));
        let b = a.clone();
        assert!(a.put("bf_emma", "pv1", &wav(20)));
        assert_eq!(b.len(), 1);
        assert_eq!(b.get("bf_emma", "pv1"), Some(wav(20)));
    }
}
