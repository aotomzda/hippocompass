//! Filesystem paths for host-local configuration, state, workspace-controller source, and the
//! optional tool directory.
//!
//! Defaults are resolved relative to the repository root (the directory two levels above
//! `crates/host`, located through `CARGO_MANIFEST_DIR`):
//!
//! - `config.json`: generic host configuration JSON (read tolerantly and watched live)
//! - `state/workspace-view.json`: persisted camera view state
//! - `scripts/workspace`: default workspace-controller source directory (watched live)
//!
//! Environment overrides (non-empty values):
//!
//! - `HIPPOCOMPASS_CONFIG`: path to the config JSON file
//! - `HIPPOCOMPASS_STATE`: path to the workspace view-state JSON file
//! - `HIPPOCOMPASS_TOOL`: path to an explicit content/tool directory
//! - `HIPPOCOMPASS_WORKSPACE`: path to an explicit workspace-controller source directory
//!
//! Command-line extra arguments (unrecognized Rune flags, via `rune::extra_args()`) may also
//! select the tool directory with `--tool DIR` or `--tool=DIR`, and the workspace-controller
//! directory with `--workspace DIR` or `--workspace=DIR`; explicit CLI values take precedence
//! over their environment variables. With no tool selected the host mounts no content VM
//! (only the default invisible workspace controller loaded from `paths.workspace` exists) and
//! renders the native three-layer workspace.

use std::env;
use std::path::{Path, PathBuf};

pub const ENV_CONFIG: &str = "HIPPOCOMPASS_CONFIG";
pub const ENV_STATE: &str = "HIPPOCOMPASS_STATE";
pub const ENV_TOOL: &str = "HIPPOCOMPASS_TOOL";
pub const ENV_WORKSPACE: &str = "HIPPOCOMPASS_WORKSPACE";

pub const CONFIG_FILE: &str = "config.json";
pub const STATE_DIR: &str = "state";
pub const VIEW_STATE_FILE: &str = "workspace-view.json";
pub const WORKSPACE_DIR: &str = "scripts/workspace";

/// Resolved host paths. Tests construct this explicitly with temporary paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    pub config: PathBuf,
    pub state: PathBuf,
    pub tool: Option<PathBuf>,
    pub workspace: PathBuf,
}

impl Paths {
    /// Defaults under `root`, with no explicit tool directory.
    pub fn for_root(root: &Path) -> Self {
        Self {
            config: root.join(CONFIG_FILE),
            state: root.join(STATE_DIR).join(VIEW_STATE_FILE),
            tool: None,
            workspace: root.join(WORKSPACE_DIR),
        }
    }

    /// Defaults under `root`, replacing individual entries with explicit overrides when present.
    pub fn resolve(
        root: &Path,
        config: Option<PathBuf>,
        state: Option<PathBuf>,
        tool: Option<PathBuf>,
    ) -> Self {
        Self::resolve_with_workspace(root, config, state, tool, None)
    }

    /// Like [`Paths::resolve`], also replacing the workspace-controller source directory.
    pub fn resolve_with_workspace(
        root: &Path,
        config: Option<PathBuf>,
        state: Option<PathBuf>,
        tool: Option<PathBuf>,
        workspace: Option<PathBuf>,
    ) -> Self {
        let mut paths = Self::for_root(root);
        if let Some(config) = config {
            paths.config = config;
        }
        if let Some(state) = state {
            paths.state = state;
        }
        paths.tool = tool;
        if let Some(workspace) = workspace {
            paths.workspace = workspace;
        }
        paths
    }

    /// Resolve from the repository root, process environment, and `--tool`/`--workspace` CLI
    /// extra args.
    pub fn from_env() -> Self {
        Self::from_env_at_and_args(&repo_root(), rune::extra_args())
    }

    /// Resolve from `root` and process environment overrides (no CLI parsing).
    pub fn from_env_at(root: &Path) -> Self {
        Self::resolve_with_workspace(
            root,
            env_path(ENV_CONFIG),
            env_path(ENV_STATE),
            env_path(ENV_TOOL),
            env_path(ENV_WORKSPACE),
        )
    }

    /// Resolve from `root`, environment overrides, and an explicit extra-argument slice.
    /// `--tool DIR` / `--tool=DIR` takes precedence over `HIPPOCOMPASS_TOOL`, and
    /// `--workspace DIR` / `--workspace=DIR` takes precedence over `HIPPOCOMPASS_WORKSPACE`.
    pub fn from_env_at_and_args(root: &Path, args: &[String]) -> Self {
        let tool = parse_tool_arg(args).or_else(|| env_path(ENV_TOOL));
        let workspace = parse_workspace_arg(args).or_else(|| env_path(ENV_WORKSPACE));
        Self::resolve_with_workspace(
            root,
            env_path(ENV_CONFIG),
            env_path(ENV_STATE),
            tool,
            workspace,
        )
    }
}

/// Parse `--tool DIR` / `--tool=DIR` from unrecognized Rune CLI extra args.
pub fn parse_tool_arg(args: &[String]) -> Option<PathBuf> {
    parse_dir_arg(args, "--tool")
}

/// Parse `--workspace DIR` / `--workspace=DIR` from unrecognized Rune CLI extra args.
pub fn parse_workspace_arg(args: &[String]) -> Option<PathBuf> {
    parse_dir_arg(args, "--workspace")
}

fn parse_dir_arg(args: &[String], flag: &str) -> Option<PathBuf> {
    let prefix = format!("{flag}=");
    let mut value_out = None;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if let Some(value) = arg.strip_prefix(&prefix) {
            if !value.is_empty() {
                value_out = Some(PathBuf::from(value));
            }
        } else if arg == flag {
            if let Some(value) = args.get(index + 1)
                && !value.is_empty()
            {
                value_out = Some(PathBuf::from(value));
                index += 1;
            }
        }
        index += 1;
    }
    value_out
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
