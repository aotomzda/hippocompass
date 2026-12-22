use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use hippocompass_host::paths::Paths;

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new(tag: &str) -> Self {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "hippocompass-host-test-{}-{tag}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp test dir");
        let temp = Self { path };
        temp.install_default_workspace();
        temp
    }

    /// Copy the repository default workspace controller into this isolated temp root so tests
    /// always load a live controller without depending on or mutating repo files.
    fn install_default_workspace(&self) {
        let source = hippocompass_host::paths::repo_root()
            .join("scripts")
            .join("workspace")
            .join("init.js");
        let dir = self.path.join("scripts").join("workspace");
        std::fs::create_dir_all(&dir).expect("create temp workspace controller dir");
        std::fs::copy(&source, dir.join("init.js")).unwrap_or_else(|error| {
            panic!(
                "copy default workspace controller source {}: {error}",
                source.display()
            )
        });
    }

    #[allow(dead_code)]
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn paths(&self) -> Paths {
        Paths {
            config: self.path.join("config.json"),
            state: self.path.join("state").join("workspace-view.json"),
            tool: None,
            workspace: self.path.join("scripts").join("workspace"),
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[track_caller]
pub fn assert_close(actual: f32, expected: f32, tolerance: f32, label: &str) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{label}: expected {expected} +/- {tolerance}, got {actual}"
    );
}

/// Independent f64 expectation for the symmetric exponential wheel zoom factor.
#[allow(dead_code)]
pub fn wheel_factor(dy: f32) -> f32 {
    (f64::from(dy) / 200.0).exp().clamp(0.05, 20.0) as f32
}

#[allow(dead_code)]
#[track_caller]
pub fn assert_rect_close(actual: [f32; 4], expected: [f32; 4], tolerance: f32) {
    for (index, (a, e)) in actual.iter().zip(expected.iter()).enumerate() {
        assert!(
            (a - e).abs() <= tolerance,
            "rect[{index}]: expected {expected:?} +/- {tolerance}, got {actual:?}"
        );
    }
}
