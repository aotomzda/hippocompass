# Hippocompass documentation

Topic guides for the desktop client, its self-updater, packaging, and
releases. For architecture and domain design see [`DESIGN.md`](DESIGN.md).

## Client interaction

- [Keyboard, modes, and commands](client/keybindings.md) — Vim-style Normal/
  Insert modes, panel focus, Plex and transcript navigation, the Space leader,
  the native command palette, mode indicator, and dev client reload.

## Client updates

- [Self-update architecture](client/updates/architecture.md) — `rune-update`
  service lifecycle, feed, verification, staging, install/restart handoff, CLI
  hooks, and data/scaffolding layout.
- [Build channels and update identity](client/updates/channels.md) — why local
  builds are `dev`, how official releases are `stable`, manifest identity
  enforcement, runtime/compile-time environment variables, and dev feed testing.
- [Update UI behavior](client/updates/update-ui.md) — top-bar chips, dev badges,
  floating corner update button, manual retry states, and the no-transcript-spam
  error policy.

## Client packaging

- [Desktop installation and launcher](client/packaging/installation.md) —
  installer layout, channel switching, data preservation, launcher behavior,
  and desktop integration.
- [Application icon](client/packaging/icon.md) — the current compass-and-
  hippocampus SVG icon, its design structure, palette, installation path, and
  how to update it.

## Releases

- [GitHub release workflow](releases/workflow.md) — the `Release client` Actions
  workflow, its tag/manual triggers, publishing steps, and verification
  checklist.
- [Release artifacts and manifest](releases/artifacts.md) — what
  `packaging/build-client-release.sh` builds, archive layout, `latest.json`
  schema, validation rules, and how the client verifies artifacts.
