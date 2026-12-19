//! Embedded OpenCode app config synced into the per-server runtime workspace.
//!
//! All shipped agent/plugin/skill assets are compiled into the binary with
//! `include_str!` and materialized beneath
//! `<data_dir>/opencode/.opencode/`. Sync is idempotent and only touches the
//! managed files: unrelated user files and stale directories are preserved.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Managed app config assets: (path relative to `.opencode/`, embedded text).
pub const MANAGED_FILES: [(&str, &str); 10] = [
    (
        "opencode.json",
        include_str!("../../../../opencode-app/opencode.json"),
    ),
    (
        "agents/curator.md",
        include_str!("../../../../opencode-app/agents/curator.md"),
    ),
    (
        "agents/hippocompass.md",
        include_str!("../../../../opencode-app/agents/hippocompass.md"),
    ),
    (
        "agents/librarian.md",
        include_str!("../../../../opencode-app/agents/librarian.md"),
    ),
    (
        "agents/researcher.md",
        include_str!("../../../../opencode-app/agents/researcher.md"),
    ),
    (
        "agents/sparring.md",
        include_str!("../../../../opencode-app/agents/sparring.md"),
    ),
    (
        "agents/speech-normalizer.md",
        include_str!("../../../../opencode-app/agents/speech-normalizer.md"),
    ),
    (
        "agents/tutor.md",
        include_str!("../../../../opencode-app/agents/tutor.md"),
    ),
    (
        "plugins/hippocompass.ts",
        include_str!("../../../../opencode-app/plugins/hippocompass.ts"),
    ),
    (
        "skills/hippocompass/SKILL.md",
        include_str!("../../../../opencode-app/skills/hippocompass/SKILL.md"),
    ),
];

/// Default OpenCode runtime workspace directory: `<data_dir>/opencode`.
pub fn workspace_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("opencode")
}

/// Workspace directory preferring a non-blank `HIPPOCOMPASS_WORKSPACE`
/// override, otherwise falling back to the default data-dir workspace.
pub fn workspace_dir_with_override(data_dir: &Path, override_dir: Option<&str>) -> PathBuf {
    override_dir
        .map(str::trim)
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace_dir(data_dir))
}

/// App config directory inside the runtime workspace: `<workspace>/.opencode`.
pub fn app_config_dir(data_dir: &Path) -> PathBuf {
    workspace_dir(data_dir).join(".opencode")
}

/// Materialize every embedded app config file under the workspace's
/// `.opencode/` directory. Existing files with identical contents are left
/// untouched; changed or missing files are written atomically via a same-dir
/// temp file and rename. Returns an I/O error on the first failure.
pub fn sync_app_config(data_dir: &Path) -> io::Result<()> {
    let config_dir = app_config_dir(data_dir);
    for (relative, contents) in MANAGED_FILES {
        let target = config_dir.join(relative);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if let Ok(existing) = std::fs::read(&target)
            && existing == contents.as_bytes()
        {
            continue;
        }
        write_atomic(&target, contents.as_bytes())?;
    }
    Ok(())
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn write_atomic(target: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;

    let parent = target
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "target has no parent"))?;
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid target filename"))?;

    let mut last_error = None;
    for _ in 0..16 {
        let unique = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".{name}.tmp-{}-{unique}", std::process::id()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        let mut file = match options.open(&tmp) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                last_error = Some(error);
                continue;
            }
            Err(error) => return Err(error),
        };
        let result = file
            .write_all(bytes)
            .and_then(|()| file.sync_all())
            .and_then(|()| {
                drop(file);
                std::fs::rename(&tmp, target)
            });
        if let Err(error) = result {
            let _ = std::fs::remove_file(&tmp);
            return Err(error);
        }
        return Ok(());
    }
    Err(last_error.unwrap_or_else(|| {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not allocate a unique temp file",
        )
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn temp_data_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "hippocompass-opencode-app-test-{}-{tag}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn relative_files(root: &Path) -> BTreeSet<String> {
        fn walk(root: &Path, dir: &Path, out: &mut BTreeSet<String>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(root, &path, out);
                } else {
                    out.insert(
                        path.strip_prefix(root)
                            .unwrap()
                            .to_string_lossy()
                            .replace('\\', "/"),
                    );
                }
            }
        }
        let mut out = BTreeSet::new();
        walk(root, root, &mut out);
        out
    }

    #[test]
    fn workspace_paths_use_data_dir_and_non_blank_override() {
        let data = Path::new("/tmp/hippo-data");
        assert_eq!(
            workspace_dir(data),
            PathBuf::from("/tmp/hippo-data/opencode")
        );
        assert_eq!(
            app_config_dir(data),
            PathBuf::from("/tmp/hippo-data/opencode/.opencode")
        );
        assert_eq!(
            workspace_dir_with_override(data, Some("/tmp/custom")),
            PathBuf::from("/tmp/custom")
        );
        assert_eq!(
            workspace_dir_with_override(data, Some("  /tmp/custom  ")),
            PathBuf::from("/tmp/custom")
        );
        for override_dir in [None, Some(""), Some("   ")] {
            assert_eq!(
                workspace_dir_with_override(data, override_dir),
                PathBuf::from("/tmp/hippo-data/opencode")
            );
        }
    }

    #[test]
    fn sync_writes_managed_files_and_preserves_unrelated_files() {
        let data = temp_data_dir("sync");
        let db = data.join("hippocompass.db");
        let keep = workspace_dir(&data).join("keep.txt");
        let user_notes = app_config_dir(&data).join("user-notes.txt");
        std::fs::write(&db, b"db-bytes").unwrap();
        std::fs::create_dir_all(keep.parent().unwrap()).unwrap();
        std::fs::write(&keep, b"keep-bytes").unwrap();
        std::fs::create_dir_all(user_notes.parent().unwrap()).unwrap();
        std::fs::write(&user_notes, b"notes-bytes").unwrap();

        sync_app_config(&data).unwrap();

        let config_dir = app_config_dir(&data);
        for (relative, contents) in MANAGED_FILES {
            let path = config_dir.join(relative);
            assert!(path.is_file(), "missing managed file {relative}");
            assert_eq!(std::fs::read(&path).unwrap(), contents.as_bytes());
        }
        let agents = config_dir.join("agents");
        for dev_agent in ["primary.md", "orchestrator.md", "reviewer.md"] {
            assert!(
                !agents.join(dev_agent).exists(),
                "dev agent leaked: {dev_agent}"
            );
        }
        assert_eq!(std::fs::read(&db).unwrap(), b"db-bytes");
        assert_eq!(std::fs::read(&keep).unwrap(), b"keep-bytes");
        assert_eq!(std::fs::read(&user_notes).unwrap(), b"notes-bytes");

        let expected: BTreeSet<String> = std::iter::once("user-notes.txt".to_owned())
            .chain(
                MANAGED_FILES
                    .iter()
                    .map(|(relative, _)| (*relative).to_owned()),
            )
            .collect();
        assert_eq!(relative_files(&config_dir), expected);

        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn sync_restores_stale_managed_file_and_is_idempotent() {
        let data = temp_data_dir("update");
        let config_dir = app_config_dir(&data);
        let target = config_dir.join("opencode.json");
        let unrelated = config_dir.join("agents/custom.md");
        std::fs::create_dir_all(unrelated.parent().unwrap()).unwrap();
        std::fs::write(&unrelated, b"custom-agent").unwrap();
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, b"stale contents").unwrap();

        sync_app_config(&data).unwrap();
        let expected = MANAGED_FILES
            .iter()
            .find(|(relative, _)| *relative == "opencode.json")
            .unwrap()
            .1;
        assert_eq!(std::fs::read(&target).unwrap(), expected.as_bytes());
        assert_eq!(std::fs::read(&unrelated).unwrap(), b"custom-agent");

        // Consecutive sync succeeds and preserves both managed and unrelated files.
        sync_app_config(&data).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), expected.as_bytes());
        assert_eq!(std::fs::read(&unrelated).unwrap(), b"custom-agent");
        let names: Vec<String> = std::fs::read_dir(&config_dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            names.iter().all(|name| !name.contains(".tmp-")),
            "temp files left behind: {names:?}"
        );

        let _ = std::fs::remove_dir_all(&data);
    }
}
