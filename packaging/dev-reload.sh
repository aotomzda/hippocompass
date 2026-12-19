#!/usr/bin/env bash
# Dev channel reload helper for Hippocompass (bound to Space R in the client).
#
# Spawned detached by the running dev client just before it quits. Waits for the
# old client to exit, rebuilds the Rune client from source, reinstalls it into
# the per-user install (~/.local/lib/hippocompass), and relaunches through
# hippocompass-launch. Safe to run manually (with no arguments).
set -euo pipefail

HERE="$(cd "$(dirname "$(readlink -f "$0")")" && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"

STATE="${XDG_STATE_HOME:-$HOME/.local/state}/hippocompass"
mkdir -p "$STATE"
LOG="$STATE/dev-reload.log"
exec >>"$LOG" 2>&1

STAMP="$(date -Is 2>/dev/null || date)"
echo "[$STAMP] dev-reload start (pid $$, old_pid ${1:-none})"

# Serialize reloads so two overlapping triggers cannot race the build/install.
if command -v flock >/dev/null 2>&1; then
  exec 9>"$STATE/dev-reload.lock"
  if ! flock -n 9; then
    echo "[$STAMP] dev-reload already in progress; skipping"
    exit 0
  fi
fi

notify() {
  if command -v notify-send >/dev/null 2>&1; then
    notify-send "Hippocompass" "$1" || true
  fi
}

# Wait for the old client process to exit (it calls tx.quit() right after
# spawning us), then force-kill it if it is still hanging around. Never fail
# if the pid is gone, reused, or not signalable.
OLD_PID="${1:-}"
old_alive() {
  local pid="$1" stat
  kill -0 "$pid" 2>/dev/null || return 1
  if command -v ps >/dev/null 2>&1; then
    stat="$(ps -o stat= -p "$pid" 2>/dev/null || true)"
    stat="${stat//[[:space:]]/}"
    [[ -n "$stat" && "$stat" != Z* ]] || return 1
  fi
  return 0
}
if [[ "$OLD_PID" =~ ^[0-9]+$ ]]; then
  for _ in $(seq 1 100); do
    old_alive "$OLD_PID" || break
    sleep 0.05
  done
  if old_alive "$OLD_PID"; then
    echo "[$STAMP] old client $OLD_PID still alive; terminating"
    kill -TERM "$OLD_PID" 2>/dev/null || true
    for _ in $(seq 1 20); do
      old_alive "$OLD_PID" || break
      sleep 0.05
    done
    if old_alive "$OLD_PID"; then
      echo "[$STAMP] old client $OLD_PID still alive after SIGTERM; killing"
      kill -KILL "$OLD_PID" 2>/dev/null || true
      for _ in $(seq 1 10); do
        old_alive "$OLD_PID" || break
        sleep 0.05
      done
    fi
  fi
fi

# Desktop-launched sessions may not have cargo on PATH.
export PATH="$HOME/.cargo/bin:$PATH"
cd "$ROOT"

notify_fail() {
  echo "[$STAMP] dev-reload failed: $1"
  notify "Dev reload failed — see $LOG"
}

# 1. Build the latest client.
echo "[$STAMP] building hippocompass-client"
if ! cargo build -p hippocompass-client; then
  notify_fail "cargo build -p hippocompass-client"
  exit 1
fi

# 2. Reinstall into the installed dev channel (preserves user data), pinning
# the installer to the debug binary we just built.
CLIENT_BIN="$ROOT/target/debug/hippocompass"
if [[ ! -x "$CLIENT_BIN" ]]; then
  notify_fail "built client not found at $CLIENT_BIN"
  exit 1
fi
echo "[$STAMP] installing freshly built client"
if ! HIPPOCOMPASS_CLIENT_BIN="$CLIENT_BIN" "$ROOT/packaging/install.sh"; then
  notify_fail "packaging/install.sh"
  exit 1
fi

# 3. Relaunch detached through the launcher (starts server if unhealthy).
# Do not inherit a caller-provided client override into the new process; the
# launcher should pick up the freshly installed client. Keep HIPPOCOMPASS_ROOT.
unset HIPPOCOMPASS_CLIENT_BIN
LAUNCHER="$HOME/.local/bin/hippocompass-launch"
if [[ ! -x "$LAUNCHER" ]]; then
  LAUNCHER="$ROOT/packaging/hippocompass-launch"
fi
if [[ ! -x "$LAUNCHER" ]]; then
  notify_fail "launcher not found"
  exit 1
fi

echo "[$STAMP] relaunching via $LAUNCHER"
setsid -f "$LAUNCHER" </dev/null >/dev/null 2>&1 9>&-

echo "[$STAMP] dev-reload complete"
