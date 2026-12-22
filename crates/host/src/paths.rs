//! Filesystem paths for host-local configuration, state, and optional mounted script roots.
//!
//! Defaults are resolved relative to the repository root (the directory two levels above
//! `crates/host`, located through `CARGO_MANIFEST_DIR`):
//!
//! - `config.json`: generic host configuration JSON (read tolerantly and watched live)
//! - `state/workspace-view.json`: persisted camera view state
//!
//! Environment overrides (non-empty values):
//!
//! - `HIPPOCOMPASS_CONFIG`: path to the config JSON file
//! - `HIPPOCOMPASS_STATE`: path to the workspace view-state JSON file
//! - `HIPPOCOMPASS_TOOL`: path to an explicit content/tool directory
//! - `HIPPOCOMPASS_HOOKS`: path to an explicit input-hooks root directory
//!
//! Command-line extra arguments (unrecognized Rune flags, via `rune::extra_args()`) may also
//! select the tool directory with `--tool DIR` / `--tool=DIR` and the input-hooks root with
//! `--hooks DIR` / `--hooks=DIR`; explicit CLI values take precedence over
//! `HIPPOCOMPASS_TOOL` / `HIPPOCOMPASS_HOOKS`. With no tool selected the host mounts no content
//! VM and renders the native three-layer workspace. With no hooks root selected no input hook
//! units are mounted and no hook directory is scanned; workspace wheel input runs the native
//! default policy.

use std::env;
use std::path::{Path, PathBuf};

pub const ENV_CONFIG: &str = "HIPPOCOMPASS_CONFIG";
pub const ENV_STATE: &str = "HIPPOCOMPASS_STATE";
pub const ENV_TOOL: &str = "HIPPOCOMPASS_TOOL";
pub const ENV_HOOKS: &str = "HIPPOCOMPASS_HOOKS";

pub const CONFIG_FILE: &str = "config.json";
pub const STATE_DIR: &str = "state";
pub const VIEW_STATE_FILE: &str = "workspace-view.json";

/// Resolved host paths. Tests construct this explicitly with temporary paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    pub config: PathBuf,
    pub state: PathBuf,
    pub tool: Option<PathBuf>,
    pub hooks: Option<PathBuf>,
}

impl Paths {
    /// Defaults under `root`, with no explicit tool or hooks root.
    pub fn for_root(root: &Path) -> Self {
        Self {
            config: root.join(CONFIG_FILE),
            state: root.join(STATE_DIR).join(VIEW_STATE_FILE),
            tool: None,
            hooks: None,
        }
    }

    /// Defaults under `root`, replacing individual entries with explicit overrides when present.
    /// The hooks root is not selected by this compatibility helper (`hooks` stays `None`).
    pub fn resolve(
        root: &Path,
        config: Option<PathBuf>,
        state: Option<PathBuf>,
        tool: Option<PathBuf>,
    ) -> Self {
        Self::resolve_with_hooks(root, config, state, tool, None)
    }

    /// Defaults under `root`, replacing individual entries (including the optional hooks root)
    /// with explicit overrides when present.
    pub fn resolve_with_hooks(
        root: &Path,
        config: Option<PathBuf>,
        state: Option<PathBuf>,
        tool: Option<PathBuf>,
        hooks: Option<PathBuf>,
    ) -> Self {
        let mut paths = Self::for_root(root);
        if let Some(config) = config {
            paths.config = config;
        }
        if let Some(state) = state {
            paths.state = state;
        }
        paths.tool = tool;
        paths.hooks = hooks;
        paths
    }

    /// Resolve from the repository root, process environment, and `--tool` / `--hooks` CLI
    /// extra args.
    pub fn from_env() -> Self {
        Self::from_env_at_and_args(&repo_root(), rune::extra_args())
    }

    /// Resolve from `root` and process environment overrides (no CLI parsing).
    pub fn from_env_at(root: &Path) -> Self {
        Self::resolve_with_hooks(
            root,
            env_path(ENV_CONFIG),
            env_path(ENV_STATE),
            env_path(ENV_TOOL),
            env_path(ENV_HOOKS),
        )
    }

    /// Resolve from `root`, environment overrides, and an explicit extra-argument slice.
    /// `--tool DIR` / `--tool=DIR` takes precedence over `HIPPOCOMPASS_TOOL`, and
    /// `--hooks DIR` / `--hooks=DIR` takes precedence over `HIPPOCOMPASS_HOOKS`.
    pub fn from_env_at_and_args(root: &Path, args: &[String]) -> Self {
        let tool = parse_tool_arg(args).or_else(|| env_path(ENV_TOOL));
        let hooks = parse_hooks_arg(args).or_else(|| env_path(ENV_HOOKS));
        Self::resolve_with_hooks(root, env_path(ENV_CONFIG), env_path(ENV_STATE), tool, hooks)
    }
}

/// Parse `--tool DIR` / `--tool=DIR` from unrecognized Rune CLI extra args.
pub fn parse_tool_arg(args: &[String]) -> Option<PathBuf> {
    parse_dir_arg(args, "--tool")
}

/// Parse `--hooks DIR` / `--hooks=DIR` from unrecognized Rune CLI extra args.
pub fn parse_hooks_arg(args: &[String]) -> Option<PathBuf> {
    parse_dir_arg(args, "--hooks")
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
