//! Dev client reload: locate `packaging/dev-reload.sh`, spawn it detached with
//! this process's pid, and quit so the helper can rebuild, reinstall, and
//! relaunch the client. Falls back to relaunching the current binary.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use rune::Tx;

const PACKAGING_RELOAD: &str = "packaging/dev-reload.sh";
const LAUNCHER_LINK: &str = ".local/bin/hippocompass-launch";
const EXE_ANCESTOR_LIMIT: usize = 5;

/// Spawn the detached dev-reload helper and quit the client.
///
/// Falls back to `tx.relaunch()` when no helper script is found or spawning it
/// fails, so the running binary restarts even outside a source checkout.
pub fn reload_dev_client(tx: &mut Tx) {
    let Some(script) = resolve_script() else {
        eprintln!("hippocompass: {PACKAGING_RELOAD} not found; relaunching current binary");
        tx.relaunch();
        return;
    };
    match spawn_reload(&script) {
        Ok(()) => {
            tx.quit();
        }
        Err(error) => {
            eprintln!(
                "hippocompass: failed to spawn {}: {error}; relaunching current binary",
                script.display()
            );
            tx.relaunch();
        }
    }
}

fn spawn_reload(script: &Path) -> std::io::Result<()> {
    let mut command = Command::new("bash");
    command
        .arg(script)
        .arg(std::process::id().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command.spawn().map(|_| ())
}

fn resolve_script() -> Option<PathBuf> {
    let script_env = env_path("HIPPOCOMPASS_RELOAD_SCRIPT");
    let root_env = env_path("HIPPOCOMPASS_ROOT");
    let exe = std::env::current_exe().ok();
    let launch_link_target = launcher_link_target();
    let cwd = std::env::current_dir().ok();
    resolve_script_from(
        script_env.as_deref(),
        root_env.as_deref(),
        exe.as_deref(),
        launch_link_target.as_deref(),
        cwd.as_deref(),
    )
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn launcher_link_target() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|value| !value.is_empty())?;
    let link = PathBuf::from(home).join(LAUNCHER_LINK);
    let target = std::fs::read_link(&link).ok()?;
    Some(resolve_link_target(&link, &target))
}

fn resolve_link_target(link: &Path, target: &Path) -> PathBuf {
    if target.is_absolute() {
        return target.to_path_buf();
    }
    match link.parent() {
        Some(parent) => parent.join(target),
        None => target.to_path_buf(),
    }
}

/// Resolve the reload script from explicit inputs, in precedence order:
/// `HIPPOCOMPASS_RELOAD_SCRIPT`, `HIPPOCOMPASS_ROOT`, ancestors of the running
/// executable, the installed launcher symlink's repo root, then the cwd.
fn resolve_script_from(
    script_env: Option<&Path>,
    root_env: Option<&Path>,
    exe: Option<&Path>,
    launch_link_target: Option<&Path>,
    cwd: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(script) = script_env.filter(|path| !path.as_os_str().is_empty())
        && script.is_file()
    {
        return Some(script.to_path_buf());
    }

    if let Some(root) = root_env.filter(|path| !path.as_os_str().is_empty()) {
        let candidate = root.join(PACKAGING_RELOAD);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    if let Some(exe) = exe {
        for ancestor in exe.ancestors().skip(1).take(EXE_ANCESTOR_LIMIT) {
            let candidate = ancestor.join(PACKAGING_RELOAD);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    if let Some(target) = launch_link_target
        && let Some(root) = target.parent().and_then(Path::parent)
    {
        let candidate = root.join(PACKAGING_RELOAD);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    if let Some(cwd) = cwd {
        let candidate = cwd.join(PACKAGING_RELOAD);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "hippocompass-reload-test-{}-{label}-{id}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }

        fn write_script(&self, relative: &str) -> PathBuf {
            let path = self.path.join(relative);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("create script parent");
            }
            std::fs::write(&path, "#!/usr/bin/env bash\nexit 0\n").expect("write script");
            path
        }

        fn write_file(&self, relative: &str) -> PathBuf {
            let path = self.path.join(relative);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("create file parent");
            }
            std::fs::write(&path, "").expect("write file");
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn resolve_prefers_script_env_override() {
        let temp = TempDir::new("override");
        let custom = temp.write_script("custom/reload.sh");
        let root = TempDir::new("override-root");
        root.write_script(PACKAGING_RELOAD);

        assert_eq!(
            resolve_script_from(Some(&custom), Some(root.path()), None, None, None),
            Some(custom)
        );
    }

    #[test]
    fn resolve_uses_hippocompass_root_env() {
        let temp = TempDir::new("root-env");
        let script = temp.write_script(PACKAGING_RELOAD);

        assert_eq!(
            resolve_script_from(None, Some(temp.path()), None, None, None),
            Some(script)
        );
    }

    #[test]
    fn resolve_ignores_empty_or_missing_env_candidates() {
        let root = TempDir::new("missing-env-root");
        let script = root.write_script(PACKAGING_RELOAD);
        let missing = root.path().join("does-not-exist.sh");

        assert_eq!(
            resolve_script_from(Some(&missing), Some(root.path()), None, None, None),
            Some(script)
        );
        assert_eq!(
            resolve_script_from(Some(Path::new("")), Some(root.path()), None, None, None),
            Some(root.path().join(PACKAGING_RELOAD))
        );
    }

    #[test]
    fn resolve_walks_exe_ancestors_up_to_five() {
        let temp = TempDir::new("exe-ancestor");
        let script = temp.write_script(PACKAGING_RELOAD);
        let exe = temp.path().join("target/debug/hippocompass");

        assert_eq!(
            resolve_script_from(None, None, Some(&exe), None, None),
            Some(script)
        );
    }

    #[test]
    fn resolve_stops_exe_ancestor_walk_after_five_levels() {
        let temp = TempDir::new("exe-depth");
        temp.write_script(PACKAGING_RELOAD);
        let exe = temp.path().join("a/b/c/d/e/hippocompass");

        assert_eq!(
            resolve_script_from(None, None, Some(&exe), None, None),
            None
        );
    }

    #[test]
    fn resolve_uses_launcher_symlink_target_grandparent() {
        let temp = TempDir::new("launcher");
        let script = temp.write_script(PACKAGING_RELOAD);
        let target = temp.write_file("packaging/hippocompass-launch");

        // The target is ROOT/packaging/hippocompass-launch; its grandparent is ROOT.
        assert_eq!(
            resolve_script_from(None, None, None, Some(&target), None),
            Some(script)
        );
    }

    #[test]
    fn resolve_uses_cwd_fallback() {
        let temp = TempDir::new("cwd");
        let script = temp.write_script(PACKAGING_RELOAD);

        assert_eq!(
            resolve_script_from(None, None, None, None, Some(temp.path())),
            Some(script)
        );
    }

    #[test]
    fn resolve_returns_none_when_nothing_matches() {
        let temp = TempDir::new("none");
        let exe = temp.path().join("target/debug/hippocompass");
        let target = temp.path().join("packaging/hippocompass-launch");

        assert_eq!(
            resolve_script_from(
                Some(&temp.path().join("missing.sh")),
                Some(&temp.path().join("missing-root")),
                Some(&exe),
                Some(&target),
                Some(temp.path()),
            ),
            None
        );
    }

    #[test]
    fn resolve_respects_source_precedence() {
        let script_temp = TempDir::new("prec-script");
        let script = script_temp.write_script("custom.sh");
        let root_temp = TempDir::new("prec-root");
        let root_script = root_temp.write_script(PACKAGING_RELOAD);
        let exe_temp = TempDir::new("prec-exe");
        let exe_script = exe_temp.write_script(PACKAGING_RELOAD);
        let exe = exe_temp.path().join("target/debug/hippocompass");
        let launch_temp = TempDir::new("prec-launch");
        let launch_script = launch_temp.write_script(PACKAGING_RELOAD);
        let launch_target = launch_temp.write_file("packaging/hippocompass-launch");
        let cwd_temp = TempDir::new("prec-cwd");
        let cwd_script = cwd_temp.write_script(PACKAGING_RELOAD);

        // Script env beats everything.
        assert_eq!(
            resolve_script_from(
                Some(&script),
                Some(root_temp.path()),
                Some(&exe),
                Some(&launch_target),
                Some(cwd_temp.path()),
            ),
            Some(script.clone())
        );
        // Root env beats exe, launcher, and cwd.
        assert_eq!(
            resolve_script_from(
                None,
                Some(root_temp.path()),
                Some(&exe),
                Some(&launch_target),
                Some(cwd_temp.path()),
            ),
            Some(root_script.clone())
        );
        // Exe ancestor beats launcher and cwd.
        assert_eq!(
            resolve_script_from(
                None,
                None,
                Some(&exe),
                Some(&launch_target),
                Some(cwd_temp.path()),
            ),
            Some(exe_script.clone())
        );
        // Launcher symlink target beats cwd.
        assert_eq!(
            resolve_script_from(
                None,
                None,
                None,
                Some(&launch_target),
                Some(cwd_temp.path())
            ),
            Some(launch_script.clone())
        );
        // Cwd is the last resort.
        assert_eq!(
            resolve_script_from(None, None, None, None, Some(cwd_temp.path())),
            Some(cwd_script)
        );
    }

    #[test]
    fn resolve_link_target_handles_relative_and_absolute_targets() {
        let link = Path::new("/home/han/.local/bin/hippocompass-launch");
        let relative = Path::new("../../../repo/packaging/hippocompass-launch");
        assert_eq!(
            resolve_link_target(link, relative),
            PathBuf::from("/home/han/.local/bin/../../../repo/packaging/hippocompass-launch")
        );

        let absolute = Path::new("/opt/hippocompass/packaging/hippocompass-launch");
        assert_eq!(resolve_link_target(link, absolute), absolute);
    }
}
