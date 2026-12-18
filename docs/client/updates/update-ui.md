# Update UI behavior

Update presentation is driven by pure rules in
`crates/client/src/core/update.rs` and the reducer in
`crates/client/src/core/state.rs`. The imperative shell (`shell/updater.rs`,
`shell/view.rs`, `shell/app.rs`) only feeds snapshots in and executes requested
effects.

Related: [Self-update architecture](architecture.md) ·
[Build channels and update identity](channels.md).

## Surfaces

There are two update surfaces, plus the dev badge fallback:

1. **Top-bar update chip** (`update-chip`) — resting/version control, manual
   check entry point, progress/problem status. Rendered in the top bar when
   `update_chip(...)` returns a chip, otherwise falls back to
   `build_badge(build_channel, version)`.
2. **Corner update button** (`update-corner-button`) — floating pill pinned to
   the top-right corner below the top bar (`TOP_H + 12px`, right `18px`). It is
   rendered only when `corner_update_button(...)` returns a chip: an update has
   actually been detected/downloading/installing. In-progress variants have no
   press handler; actionable variants (amber) call `update_clicked`.
3. **Dev badge** — for non-`stable` builds (`channel != "stable"`), the top bar
   shows a non-clickable `v<version> · <channel>` badge when the updater itself
   renders nothing (`Disabled`). This makes local dev builds visibly distinct
   from release builds.

Update status never adds messages, notices, or error items to the conversation
transcript. Manual failures are represented by a compact top-bar
`UpdateProblem`; automatic failures remain silent in the resting chip.

## Top-bar chip and corner button by phase

`UpdateState` carries `phase`, `current_version`, `target_version`,
`progress_percent`, and `error`.

| Phase | Top-bar chip | Tone | Top-bar action | Corner button |
| --- | --- | --- | --- | --- |
| `Disabled` | none (if channel is non-stable and version non-empty, dev badge takes over) | — | — | none |
| `Idle` | `v<current>` (or `Check updates` when current is empty) | Faint | Check | none |
| `Checking` (automatic) | `v<current>` (or `Check updates`) | Faint | Check | none |
| `Checking` (manual check pending) | `Checking for updates…` | Faint | None | none |
| `Downloading` | `Updating <target> · <pct>%` (or `Updating… · <pct>%` if no target) | Accent | None | `Downloading update · <pct>%` (non-clickable) |
| `UpToDate` | `Up to date` | Faint | Check | none |
| `Installed(v)` | `Update <v> installed · Restart` | Accent | None | none |
| `Ready(v)` | `Update <v> · Restart` | Accent | Install | `Update to <v> · Restart` (Install) |
| `DownloadRequired(v)` | `Download <v>` | Accent | Install | `Download update <v>` (Install) |
| `Installing(v)` | `Installing <v>…` | Accent | None | `Installing <v>…` (non-clickable) |
| `Error(message)` | `v<current>` (or `Check updates`) unless a manual problem overrides it | Faint | Check | none |

Notes:

- `current_version` comes from the updater snapshot's installed version.
- `progress_percent` is the snapshot progress fraction flattened to
  `0..=100` (missing progress displays `0%`).
- The corner button appears only for `Ready`, `DownloadRequired`, `Downloading`,
  and `Installing`; idle/checking/error/installed states stay in the top bar.

## Manual problems and retries

`UpdateProblem` is a compact top-bar override:

| Problem | Top-bar label | Tone | Click action |
| --- | --- | --- | --- |
| `None` | (normal phase chip) | — | — |
| `CheckFailed` | `Update check failed · Retry` | Error | `Check` |
| `ApplyFailed` | `Update failed · Retry` | Error | `Check` |

Transition rules in the reducer:

- Clicking a chip with action `Check` while the phase is not `Checking`,
  `Downloading`, or `Installing` sets `manual_check_pending = true`, clears
  `update_problem`, and emits `Effect::CheckUpdate`.
- Clicking a chip with action `Install` (only possible in `Ready` or
  `DownloadRequired`) emits `Effect::InstallUpdate`.
- `ServerMsg::Update(state)` with `UpdatePhase::Error(_)` sets
  `UpdateProblem::CheckFailed` **only if** `manual_check_pending` is true.
  Automatic errors do not set a problem and simply fall back to the resting
  version chip with no transcript notice.
- `ServerMsg::UpdateError(_)` (apply handoff failure) clears
  `manual_check_pending` and sets `UpdateProblem::ApplyFailed`.
- `ServerMsg::Update(state)` with `Disabled`, `UpToDate`, `Installed(_)`,
  `Ready(_)`, or `DownloadRequired(_)` clears both `manual_check_pending` and
  `update_problem`.
- Repeated manual clicks replace the single compact problem state rather than
  accumulating errors.

## Click effects

`UiEvent::UpdateChipClicked` (top-bar chip and actionable corner button both
route through `app::update_clicked`) consults `update_chip`:

- `UpdateAction::Check` -> guard against in-flight phases, mark manual check
  pending, clear problem, emit `Effect::CheckUpdate`.
- `UpdateAction::Install` -> emit `Effect::InstallUpdate` when phase is `Ready`
  or `DownloadRequired`.
- `UpdateAction::None` -> no effect.

The shell executes these effects against `UpdaterHandle::check()` and
`UpdaterHandle::install()`. Install/restart/handoff mechanics are covered in
[Self-update architecture](architecture.md#5-install-and-restart).

## Tests

Pure behavior is covered by client unit tests:

- `core::update::tests`: chip labels/tones/actions, manual pending emphasis,
  manual problem chips, automatic error fallback, non-clickable dev badge,
  corner button visibility and labels.
- `core::state::tests`: manual check without transcript changes, ready-install
  effect, manual vs automatic error handling, retry clearing the problem, and
  avoiding duplicate check requests.
