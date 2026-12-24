---
status: proposed
category: testing
topic: host tests stop asserting proof content details
scope:
  - "crates/host/tests/**"
  - "README.md"
  - "docs/changelog.md"
decided: 2026-12-24
supersedes: []
superseded_by: []
---

# Host tests stop asserting proof content details

## Problem

The in-flight `test-policy` process proposal (separate scope, proposed note in flight) sets the policy that app-development tests for the host Rust/tooling stay normal, while in-app runtime-VM content (`scripts/proof/**` and script-authored Element/UI/ops) is exempt from host test assertions. As a follow-up cleanup (scope `host-test-cleanup`, confirmed by the user), the host test suite must stop asserting proof-content details while keeping host behavior coverage. `scripts/dev/fast-content-check.py` stays untouched (user decision Q2); this scope changes tests and only the mechanical doc consequences.

Today the host integration suite is coupled to `scripts/proof` and its content contract:

- `crates/host/tests/content.rs` defines proof-specific helpers/constants (`PRESS_WORLD`, `SPINNER_WORLD`, `proof_dir`, `config_text`, `assert_single_proof_element`, `assert_proof_view_layout`, `click_press`, `replace_press_text`) and 10 proof-fixture tests plus one synthetic config test that uses a `proof` config key. Assertions cover proof keys (`proof.world`/`card`/`spinner`/`press`/`label`), geometry, colors, labels, press counts, Element props/export (`renderProof`), log prefixes (`proof:enter`/`ready`/`exit`), and reload/lifecycle behavior.
- `crates/host/tests/tools.rs` defines `proof_state`/`config_text`/`copy_dir` to copy `scripts/proof` and has 5 proof-fixture tests asserting proof button/card geometry, labels, press counts, Element props/order, view keys, and retired `proof.surface`/`proof.menu` keys.
- `crates/host/tests/input_hooks.rs` uses `{"proof":1}` as an arbitrary generic config fixture key.
- Existing synthetic-script tests already cover most host contracts: `extensions.rs`, `nodes.rs`, `extensions_generation.rs`, `extensions_tools.rs`, `workspace.rs`, `camera.rs`, and the synthetic tests in `content.rs` exercise content/Element lifecycle, `@app/nodes` ops, tree-order rendering, generation cleanup, config signals, menu, tools, and camera behavior with test-owned scripts.

See [proof visual as content-owned Element node](../../implemented/architecture/2026-12-24-proof-visual-element-node.md), [generic Element scene node](../../implemented/architecture/2026-12-24-generic-element-node.md), [reload generation transactions](../../implemented/architecture/2026-12-23-reload-generation-transactions.md), and [isolated prebuilt-host fast harness](../../implemented/testing/2026-12-22-isolated-prebuilt-headless-harness.md). The in-flight [duplicate proof card](../feature/2026-12-24-duplicate-proof-card.md) proposal overlaps these test files because it plans proof-copy assertions in `content.rs`/`tools.rs`; coordinate ordering or let this cleanup remove any proof assertions it adds.

## Decision

Host tests no longer read `scripts/proof`, copy proof content, or assert proof keys, labels, colors, geometry, props, log prefixes, or lifecycle details. Host behavior coverage stays, using test-owned synthetic fixture scripts with generic `probe.*` keys under `crates/host/tests/` (small fixture scripts under `crates/host/tests/fixtures/` loaded with `include_str!`, plus inline variants where a test edits/reloads source, consistent with existing synthetic tests). No fixture is a clone of the proof visual; each supplies only the behavior under test.

**Proof-content-only tests removed** (host coverage already exists at the cited synthetic tests):

- `content.rs::proof_visual_is_single_content_owned_element_node` — proof Element shape/props/layout assertions; host Element attach/snapshot/render/world-transform/memoization and generation cleanup are covered by `extensions.rs::element_capability_ops_rendering_world_space_and_memoization`, `nodes.rs::element_node_host_attach_snapshot_lifecycle_render_and_missing_owner_log`, `nodes.rs::detach_content_removes_owned_elements_bottom_up_and_cleans_events`, and `extensions_generation.rs::element_generation_visibility_reload_cleanup_rollback_and_unmount`.
- `tools.rs::proof_mount_has_host_and_proof_keys_without_script_menu_workaround` — proof keys/props and retired proof-workaround assertions; host view order, Element nodes, and host menu are covered by the synthetic tests above and the menu tests below.

**Host-behavior tests re-pointed to test-owned fixtures** (rename where the name mentions proof; preserve each test's host behavior):

- `content.rs::empty_workspace_without_tool_has_no_content_vm_or_ui` — generic config key and minimal fixture mount/unmount (`probe.*` key) instead of proof config/key/log mount assertions.
- `content.rs::proof_mount_lifecycle_render_click_and_exit` → `content_mount_lifecycle_render_click_and_exit` — fixture content with one owned Element, lifecycle logs (`probe:enter`/`ready`/`exit`), button/press counter, middle-click non-press/non-pan, shutdown/drop single exit, native-only tree after unmount.
- `content.rs::host_camera_moves_proof_content_without_entering_vm` → `host_camera_moves_content_without_entering_vm` — fixture world-pinned box + `cameraInfo` query; keep camera get shape, layer transform, plain/Cmd wheel zoom, Shift wheel pan, middle drag, persisted state, camera poll, and VM-memo assertions.
- `content.rs::proof_content_rect_returns_after_equal_opposite_wheel_pairs` → `content_rect_returns_after_equal_opposite_wheel_pairs` — fixture world-pinned box; keep equal/opposite wheel cancellation and rendered-rect stability assertions.
- `content.rs::proof_config_changes_label_accent_loop_without_reload` → `content_config_changes_props_and_loop_without_reload` — fixture `config.changed` listener updating Element props via `setElement` and native spin loop; keep press-count preservation, no-reload, invalid-config retention, and recovery assertions with generic props/colors/keys.
- `content.rs::hot_reload_preserves_state_and_camera_and_recovers_from_syntax_error` — fixture hot-state counter + Element/lifecycle logs; keep reload count, old/new Element cleanup, state/camera/view-file preservation, failed-reload last-good, recovery, no-exit-on-reload, exit-on-unmount.
- `content.rs::initial_compile_failure_shows_error_card_and_recovers` — broken/fixed fixture source; keep error card/error state, no Element/enter on failed start, recovery count, enter/ready logs, and rendered recovery.
- `content.rs::native_animation_and_idle_poll_frames_do_not_enter_vm` — fixture native `loop` box; keep loop phase/pose progress, no VM calls, no idle logs, no reloads.
- `content.rs::camera_persists_with_content_and_survives_reload` — fixture world box + reload source marker; keep camera persistence, restored mount, and camera/view-file preservation across content reload.
- `content.rs::config_capability_get_and_signal_update_synthetic_script` — rename its synthetic config fixture key from `proof` to a generic test key; assertions unchanged.
- `tools.rs::hold_menu_over_proof_press_suppresses_press_and_quick_click_increments` → `hold_menu_over_content_press_suppresses_press_and_quick_click_increments` — fixture button/card content; keep quick click press, long-hold menu open/suppress, long hold over content card and background.
- `tools.rs::hold_menu_padding_outside_and_item_clicks` — fixture button content; keep padding click, outside press pass-through, overlapping item click consumption/no fall-through, item actions.
- `tools.rs::hold_menu_slow_press_stays_inside_menu_and_activates_items` — fixture button content; keep slow item/padding press, menu stability, release activation, no content press.
- `tools.rs::inactive_hold_menu_does_not_suppress_proof_press_and_reactivation_restores` → `inactive_hold_menu_does_not_suppress_content_press_and_reactivation_restores` — fixture button; keep inactive no-menu/ordinary press and reactivated suppression.
- `input_hooks.rs::pass_through_hooks_receive_envelope_and_native_default_runs_once` — change generic config fixture `{"proof":1}` to `{"probe":1}`; behavior unchanged.

Remove proof-specific helpers/constants in `content.rs`/`tools.rs` and replace with generic fixture writers/helpers in `tests/common/mod.rs` (or local helpers); retain generic existing helpers (`click_key`, `assert_error_surface_fits`, `data_f64`, `menu_keys_present`, etc.). Do not change `crates/host/src/**`, `scripts/proof/**`, or `scripts/dev/fast-content-check.py`. Mechanically align docs: update the README test count (currently 123; expected 121 after removing the two tests) and add a forward `docs/changelog.md` entry; `docs/history.md` and the proof contract in `docs/scripting.md` stay unchanged. Verification: `cargo test -p hippocompass-host` passes with the updated count, a grep of `crates/host/tests/**` finds no `scripts/proof`/`proof.*` test assertions, and the fast harness remains byte-identical with its 15 scenarios still passing if run.

## Alternatives considered

- **Delete all proof-dependent tests without replacement (option a)** — strongest case: smallest suite and zero fixture maintenance, since proof content is exempt. Rejected because several host behaviors are only integrated here (content-owned Element button press and middle-click non-press, hold-menu suppression/fall-through over content, content camera/reload/hot-state/error-card integration, config-to-Element prop updates, native loop idle without VM). Keeping those host behaviors in small test-owned fixtures avoids expanding unrelated test files.
- **Use proof only where it is genuinely the fixture, trimming proof assertions (option c)** — strongest case: exercises real shipped proof content end-to-end with the least fixture code. Rejected because host tests would still copy/read `scripts/proof`, and any proof content change (such as the in-flight duplicate card) would still break host tests through keys, geometry, props, labels, or lifecycle; the policy exemption requires the host suite to stop asserting proof details entirely.
- **Replace proof with a copy of the proof visual in test fixtures (option b broadly)** — strongest case: mechanical rename preserving the current tests' shape. Rejected because it duplicates the proof content contract into the host suite and keeps the same coupling to visual details; small test-owned fixtures with generic `probe.*` keys test host behavior without recreating proof.
- **Move proof-content checks into a new opt-in content test binary/tier** — strongest case: explicit separation of content vs host checks. Rejected because `scripts/dev/fast-content-check.py` already covers proof content (15 scenarios, untouched per Q2) and adding a new tier is unrequested tooling; content details stay out of host tests.
- **Add synthetic replacements for the two removed tests to keep the 123 count** — strongest case: no README test-count edit and same test total. Rejected because the host contracts are already covered by synthetic tests; duplicate tests would be maintenance cost only, so update the count mechanically (123 → 121).
- **Keep `proof` as a generic config key in synthetic tests** — strongest case: zero churn in those two tests. Rejected because the cleanup's grep check and clarity are simpler with generic `probe` keys; behavior is identical.

## Consequences

- **Benefit:** Host tests are decoupled from `scripts/proof` keys, geometry, labels, colors, Element props, and log prefixes; proof content edits no longer require host test updates; host behavior coverage remains via test-owned synthetic fixtures; boundary matches the `test-policy` decision while leaving the fast content harness untouched.
- **Cost / trade-off:** 13 proof-fixture host tests are rewritten or renamed, 2 proof-content-only tests are removed, and 2 synthetic tests get generic config keys; helper code plus fixture scripts are added under tests. Test count becomes 121 and README/changelog need mechanical sync; reviewers must confirm each preserved host assertion still targets host behavior. The in-flight duplicate-proof-card proposal overlaps `content.rs`/`tools.rs` and must be sequenced or have its proof assertions removed here; the in-flight `test-policy` note reference/link must be reconciled when its path is fixed.
- **Verification plan:** `cargo test -p hippocompass-host` passes with 121 tests; `rg` over `crates/host/tests/**` finds no `scripts/proof`/proof-content assertion references (renamed tests included); `scripts/proof/**`, `scripts/dev/fast-content-check.py`, and `crates/host/src/**` are unchanged; formatting/diff checks are clean.
