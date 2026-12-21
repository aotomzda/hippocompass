//! Filesystem paths for host-local configuration, state, and the optional tool directory.
//!
//! Defaults are resolved relative to the repository root (the directory two levels above
//! `crates/host`, located through `CARGO_MANIFEST_DIR`):
//!
//! - `config.json`: future host configuration (not read yet in M1)
//! - `state/workspace-view.json`: persisted camera view state
//!
//! Environment overrides (non-empty values):
//!
//! - `HIPPOCOMPASS_CONFIG`: path to the config JSON file
//! - `HIPPOCOMPASS_STATE`: path to the workspace view-state JSON file
//! - `HIPPOCOMPASS_TOOL`: path to an explicit content/tool directory (stored for Task 2)

use std::env;
use std::path::{Path, PathBuf};

pub const ENV_CONFIG: &str = "HIPPOCOMPASS_CONFIG";
pub const ENV_STATE: &str = "HIPPOCOMPASS_STATE";
pub const ENV_TOOL: &str = "HIPPOCOMPASS_TOOL";

pub const CONFIG_FILE: &str = "config.json";
pub const STATE_DIR: &str = "state";
pub const VIEW_STATE_FILE: &str = "workspace-view.json";

/// Resolved host paths. Tests construct this explicitly with temporary paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    pub config: PathBuf,
    pub state: PathBuf,
    pub tool: Option<PathBuf>,
}

impl Paths {
    /// Defaults under `root`, with no explicit tool directory.
    pub fn for_root(root: &Path) -> Self {
        Self {
            config: root.join(CONFIG_FILE),
            state: root.join(STATE_DIR).join(VIEW_STATE_FILE),
            tool: None,
        }
    }

    /// Defaults under `root`, replacing individual entries with explicit overrides when present.
    pub fn resolve(
        root: &Path,
        config: Option<PathBuf>,
        state: Option<PathBuf>,
        tool: Option<PathBuf>,
    ) -> Self {
        let mut paths = Self::for_root(root);
        if let Some(config) = config {
            paths.config = config;
        }
        if let Some(state) = state {
            paths.state = state;
        }
        paths.tool = tool;
        paths
    }

    /// Resolve from the repository root and process environment.
    pub fn from_env() -> Self {
        Self::from_env_at(&repo_root())
    }

    /// Resolve from `root` and process environment overrides.
    pub fn from_env_at(root: &Path) -> Self {
        Self::resolve(
            root,
            env_path(ENV_CONFIG),
            env_path(ENV_STATE),
            env_path(ENV_TOOL),
        )
    }
}

/// Repository root derived from this crate's manifest directory (`crates/host` -> root).
pub fn repo_root() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| manifest.to_path_buf())
}

fn env_path(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}
