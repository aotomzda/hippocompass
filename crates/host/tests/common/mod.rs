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
        Self { path }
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
            hooks: None,
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[allow(dead_code)]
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

#[allow(dead_code)]
pub const PROBE_CONTENT_SOURCE: &str = include_str!("../fixtures/probe_content.js");

#[allow(dead_code)]
pub const PROBE_MINIMAL_SOURCE: &str = include_str!("../fixtures/probe_minimal.js");

#[allow(dead_code)]
pub fn write_fixture_tool(tool_dir: &Path, source: &str) {
    std::fs::create_dir_all(tool_dir).expect("create fixture tool dir");
    std::fs::write(tool_dir.join("init.js"), source).expect("write fixture script");
}

#[allow(dead_code)]
pub fn probe_config_text(label: &str, accent: &str, spin_seconds: f32) -> String {
    format!(
        "{{\"probe\":{{\"label\":\"{label}\",\"accent\":\"{accent}\",\"spinSeconds\":{spin_seconds}}}}}\n"
    )
}
