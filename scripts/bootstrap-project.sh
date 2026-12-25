#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: scripts/bootstrap-project.sh [--no-gitignore] <target-dir>

Install the dormant project bootstrap templates into an existing target
directory.

The target directory must already exist. Before replacing AGENTS.md,
.opencode/opencode.jsonc, or matching agent/skill files, existing mapped
items are backed up to <target-dir>.backup-<timestamp>/ preserving relative
paths. Unrelated files and existing .agents/notes content are preserved.

After install, .gitignore is updated with /.opencode/ and /AGENTS.md patterns
(creating it if absent) to ignore generated live config; .agents/notes/ stays
trackable, and an existing .gitignore that is modified is backed up first.

Existing symlinks anywhere under mapped destination trees (.opencode/agents/
and .opencode/skills/) are rejected before writing, so installation never
follows links outside the target.

Options:
  --no-gitignore  Do not modify .gitignore (keep generated live files trackable).
  -h, --help      Show this help and exit.
EOF
}

die() {
  printf 'bootstrap-project.sh: error: %s\n' "$1" >&2
  exit 1
}

exists() {
  [ -e "$1" ] || [ -L "$1" ]
}

no_gitignore=0
target_args=()
for arg in "$@"; do
  case "$arg" in
    -h|--help)
      usage
      exit 0
      ;;
    --no-gitignore)
      no_gitignore=1
      ;;
    -*)
      die "unknown option: $arg"
      ;;
    *)
      target_args+=("$arg")
      ;;
  esac
done

if [ "${#target_args[@]}" -ne 1 ]; then
  usage >&2
  exit 2
fi

target_arg="${target_args[0]}"

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
repo_root="$(cd -- "$script_dir/.." && pwd -P)"
template_root="${repo_root}/templates/project"

# Validate the dormant template source tree before touching the target.
if [ ! -d "$template_root" ]; then
  die "template source directory not found: $template_root"
fi
if [ ! -f "$template_root/AGENTS.src.md" ]; then
  die "missing required template: $template_root/AGENTS.src.md"
fi
if [ ! -f "$template_root/opencode/opencode.jsonc" ]; then
  die "missing required template: $template_root/opencode/opencode.jsonc"
fi
if [ ! -d "$template_root/opencode/agents" ]; then
  die "missing required template directory: $template_root/opencode/agents"
fi
if [ ! -d "$template_root/opencode/skills/agent-notes" ]; then
  die "missing required template directory: $template_root/opencode/skills/agent-notes"
fi
if [ ! -d "$template_root/opencode/skills/repo-checks" ]; then
  die "missing required template directory: $template_root/opencode/skills/repo-checks"
fi

invalid_template="$(find "$template_root" \( -name AGENTS.md -o -name .opencode -o -name .agents \) -print -quit)"
if [ -n "$invalid_template" ]; then
  die "invalid template source shape (must stay dormant): $invalid_template"
fi

# Validate the explicit target directory.
if ! exists "$target_arg"; then
  die "target directory does not exist: $target_arg"
fi
if [ ! -d "$target_arg" ]; then
  die "target is not a directory: $target_arg"
fi
target_abs="$(cd -- "$target_arg" && pwd -P)"

check_dir_path() {
  local rel="$1"
  local path="${target_abs}/${rel}"
  if exists "$path"; then
    if [ -L "$path" ]; then
      die "target path must not be a symlink: ${rel}"
    fi
    if [ ! -d "$path" ]; then
      die "target path is not a directory: ${rel}"
    fi
  fi
}

check_file_path() {
  local rel="$1"
  local path="${target_abs}/${rel}"
  if exists "$path" && [ -d "$path" ]; then
    die "target path is a directory, expected file: ${rel}"
  fi
}

check_gitignore_path() {
  local path="${target_abs}/.gitignore"
  if exists "$path"; then
    if [ -L "$path" ]; then
      die "target path must not be a symlink: .gitignore"
    fi
    if [ ! -f "$path" ]; then
      die "target path is not a regular file: .gitignore"
    fi
  fi
}

check_no_symlinks_under() {
  local rel="$1"
  local path="${target_abs}/${rel}"
  if [ -d "$path" ]; then
    local link
    link="$(find "$path" -type l -print -quit)"
    if [ -n "$link" ]; then
      die "target destination contains a symlink (refusing to write through it): ${link}"
    fi
  fi
}

check_dir_path .opencode
check_dir_path .opencode/agents
check_dir_path .opencode/skills
check_dir_path .opencode/skills/agent-notes
check_dir_path .opencode/skills/repo-checks
check_dir_path .agents
check_dir_path .agents/notes
check_file_path AGENTS.md
check_file_path .opencode/opencode.jsonc
check_no_symlinks_under .opencode/agents
check_no_symlinks_under .opencode/skills

# Decide which .gitignore patterns are missing before backup/install so an
# existing .gitignore is backed up only when it will actually be modified.
gitignore_path="${target_abs}/.gitignore"
modify_gitignore=0
missing_gitignore_patterns=()
if [ "$no_gitignore" -eq 0 ]; then
  check_gitignore_path
  if exists "$gitignore_path"; then
    if ! grep -Fqx -- '/.opencode/' "$gitignore_path"; then
      missing_gitignore_patterns+=('/.opencode/')
    fi
    if ! grep -Fqx -- '/AGENTS.md' "$gitignore_path"; then
      missing_gitignore_patterns+=('/AGENTS.md')
    fi
  else
    missing_gitignore_patterns=('/.opencode/' '/AGENTS.md')
  fi
  if [ "${#missing_gitignore_patterns[@]}" -gt 0 ]; then
    modify_gitignore=1
  fi
fi

# Back up every existing mapped item that will be replaced, preserving
# relative paths under a sibling backup directory.
backup_rel_items=(
  AGENTS.md
  .opencode/opencode.jsonc
  .opencode/agents
  .opencode/skills/agent-notes
  .opencode/skills/repo-checks
)
if [ "$modify_gitignore" -eq 1 ]; then
  backup_rel_items+=(.gitignore)
fi
present_items=()
for rel in "${backup_rel_items[@]}"; do
  if exists "${target_abs}/${rel}"; then
    present_items+=("$rel")
  fi
done

backup_dir=""
if [ "${#present_items[@]}" -gt 0 ]; then
  timestamp="$(date +%Y%m%d-%H%M%S)"
  backup_dir="${target_abs}.backup-${timestamp}"
  if exists "$backup_dir"; then
    backup_dir="${target_abs}.backup-${timestamp}-$$"
    suffix=1
    while exists "$backup_dir"; do
      backup_dir="${target_abs}.backup-${timestamp}-$$-${suffix}"
      suffix=$((suffix + 1))
    done
  fi
  mkdir -- "$backup_dir"
  for rel in "${present_items[@]}"; do
    backup_parent="${backup_dir}/$(dirname -- "$rel")"
    mkdir -p -- "$backup_parent"
    cp -a -- "${target_abs}/${rel}" "$backup_parent/"
  done
fi

# Install mapped templates, merging directories and preserving unrelated files.
install_file() {
  local src="$1"
  local dest="$2"
  mkdir -p -- "$(dirname -- "$dest")"
  if exists "$dest"; then
    rm -f -- "$dest"
  fi
  cp -- "$src" "$dest"
}

install_file "$template_root/AGENTS.src.md" "$target_abs/AGENTS.md"
install_file "$template_root/opencode/opencode.jsonc" "$target_abs/.opencode/opencode.jsonc"

mkdir -p -- "$target_abs/.opencode/agents" "$target_abs/.opencode/skills" "$target_abs/.agents/notes"
cp -a -- "$template_root/opencode/agents/." "$target_abs/.opencode/agents/"
cp -a -- "$template_root/opencode/skills/." "$target_abs/.opencode/skills/"

if [ "$no_gitignore" -eq 1 ]; then
  gitignore_report="skipped (--no-gitignore)"
elif [ "$modify_gitignore" -eq 1 ]; then
  {
    if [ -s "$gitignore_path" ] && [ "$(tail -c 1 -- "$gitignore_path" | wc -l)" -eq 0 ]; then
      printf '\n'
    fi
    printf '%s\n' '# OpenCode project bootstrap (generated live config)'
    printf '%s\n' "${missing_gitignore_patterns[@]}"
  } >> "$gitignore_path"
  gitignore_report="updated (${missing_gitignore_patterns[*]})"
else
  gitignore_report="unchanged (patterns already present)"
fi

printf 'Source: %s\n' "$template_root"
printf 'Target: %s\n' "$target_abs"
if [ -n "$backup_dir" ]; then
  printf 'Backup: %s\n' "$backup_dir"
else
  printf 'Backup: none (no existing mapped items replaced)\n'
fi
printf 'Gitignore: %s\n' "$gitignore_report"
printf 'Bootstrap complete.\n'
