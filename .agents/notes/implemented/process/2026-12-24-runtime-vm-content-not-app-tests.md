---
status: implemented
category: process
topic: runtime VM content is not application test scope
scope:
  - "AGENTS.md"
  - ".agents/notes/implemented/process/2026-12-24-runtime-vm-content-not-app-tests.md"
  - "crates/host/tests/**"
  - "scripts/proof/**"
  - "scripts/dev/fast-content-check.py"
decided: 2026-12-24
supersedes: []
superseded_by: []
---

# Runtime VM content is not application test scope

## Problem

The user's dictated request was: "No need to test, especially rust test for the runtime VM." After clarification, the user narrowed this to a standing rule for future work: Hippocompass application development still needs tests, but things created *inside* the application through the runtime VM — PsychoScript content shipped in the app, such as `scripts/proof/init.js`, script-authored `Element`/UI, and in-app operations like duplicating the existing proof card — are the product content itself, not application development. They are not tested or asserted by the application's Rust host test suite.

Existing conventions pushed the opposite for content changes: the user-level executor/builder/reviewer workflows expect focused tests and proof packages, root `AGENTS.md` listed `cargo test -p hippocompass-host` and the fast harness, and host tests hard-code proof-content details (`crates/host/tests/content.rs` asserted the single Element, `renderProof` props, `proof.*` key order and geometry, and press counts; `crates/host/tests/tools.rs` asserted `proof.*` keys, role, label, and located `proof.press`/`proof.card` in hold-menu tests; `scripts/dev/fast-content-check.py` asserted proof keys, geometry, labels, and counts). The duplicate-proof-card scope initially proposed updating those Rust tests and the harness for a proof-content change, which motivated this rule.

This decision is a process/testing-policy change only. It edits no code, tests, scripts, harness, Cargo/configuration, runtime behavior, or durable state. Per the user's choice, existing proof-content assertions are left frozen for now and their removal is a separate follow-up cleanup scope, not part of this change.

## Decision

**Boundary.** There are two layers:

- **Application development** — the Hippocompass host we build: host Rust and tooling (`crates/host/**`, including host-behavior tests, `Cargo.toml`/`.cargo/**`, host capabilities such as `@app/nodes`/`@app/tools`/`@app/camera`/`@app/config`, reload/lifecycle, UI, config/state, and the dev harness tooling itself), plus docs/tooling work. Normal testing expectations continue to apply to app-development changes.
- **Things created inside the application via the runtime VM** — PsychoScript content and script-authored behavior: `scripts/proof/**`, script-authored `Element`/UI, in-app operations such as copying an existing element or duplicating the proof card, and script contract *usage* in content. This is the thing itself, not application development. It is not added to or asserted by the app's Rust host test suite, and `cargo test -p hippocompass-host` is not required for content/script changes.

**Content/script changes.** For changes in the in-app content layer:

- no new or updated Rust host tests are added, and `cargo test` is not required;
- docs and `docs/changelog.md` still update factually when behavior described there changes, per the existing mechanical-doc-alignment rule;
- `scripts/dev/fast-content-check.py` stays untouched; in-app or headless sanity checks are optional, not required, and anything run is simply reported;
- this is not a hard prohibition: an explicit user request can still ask for tests or checks for a specific scope.

**Existing host tests.** Existing host tests that assert proof-content details (`crates/host/tests/content.rs`, `crates/host/tests/tools.rs`) are left untouched and frozen for now. When proof content changes, those assertions are not updated; expected stale or failing assertions are reported as known gaps. Host tests covering genuine app-development behavior (host contracts, runtime lifecycle, reload, capabilities, tools, camera, input) remain normal app-development tests.

**Follow-up cleanup scope (not part of this change).** A separate app-development scope removes proof-content assertions from host tests while keeping host-behavior coverage: remove or replace proof-specific assertions in `crates/host/tests/content.rs` and `crates/host/tests/tools.rs` (single-Element/props/key-order/geometry/press-count/label assertions) and decouple host-behavior tests from proof keys using host-test-owned synthetic scripts or minimal fixtures as needed. That cleanup is normal application-development work and is tested under normal app-development expectations. `scripts/dev/fast-content-check.py` stays untouched. No test edits are included in this test-policy scope.

**Recording.** Root `AGENTS.md` records one concise bullet under **Scope and knowledge**:

> - **Testing boundary:** App development — host Rust/tooling (`crates/host/**`, `Cargo.toml`/`.cargo/**`, capabilities, reload/lifecycle, UI, config/state, harness tooling) — keeps normal testing expectations. Things created inside the app via the runtime VM (PsychoScript content such as `scripts/proof/**`, script-authored `Element`s/UI and in-app operations, contract usage in content) are exempt: no new or updated Rust host tests and no `cargo test` requirement for content/script changes; docs/`docs/changelog.md` still update factually, `scripts/dev/fast-content-check.py` stays untouched and in-app/headless checks are optional. Existing proof-content assertions in host tests stay frozen; expected stale/failing ones are reported as gaps, not updated. Not a prohibition: an explicit user request can still ask for tests. Removing proof-content assertions from host tests is a separate follow-up scope.

`docs/promotion.md`, `README.md`, `docs/roadmap.md`, `docs/AGENTS.md`, and the harness are not edited: `docs/promotion.md` concerns promotion of script behavior to native Rust (application development), which this rule does not change, and README/roadmap state facts about available tests, not mandates. User-level role files (`~/.config/opencode/agents/{executor,builder,reviewer}.md`) are outside this repository scope and are not edited; their generic test/proof expectations remain until separately requested.

## Alternatives considered

- **Keep updating Rust host tests and the harness for proof-content changes (status quo)** — strongest case: the suite and harness stay green and proof content remains covered end to end. Rejected because the user explicitly said in-app content such as duplicating an element should not be in the application's tests; it is the thing itself, not app development.
- **Interpret the request broadly: no tests at all by default or a hard prohibition** — strongest case: simplest rule, least test overhead. Rejected by the user during alignment: application development still needs tests, and an explicit request can still ask for tests.
- **Exempt all `scripts/**` including the dev harness** — strongest case: uniform treatment of everything script-related. Rejected because `scripts/dev/fast-content-check.py` is application-development tooling, not in-app content; it is simply left untouched and optional rather than reclassified.
- **Leave content changes to optional best-effort testing with no boundary** — strongest case: executor discretion. Rejected because the user wanted a clear line: host Rust/tooling is app development; in-app VM content is exempt.
- **Remove proof-content assertions from host tests immediately in this scope** — strongest case: makes the suite match the rule at once with no stale tests. Rejected by the user in favor of recording the rule now and doing the host-test cleanup as a separate app-development scope, where it is tested under normal app-development expectations rather than mixed into a policy change.
- **Keep proof assertions but update them only mechanically when content changes** — strongest case: minimal churn and no stale tests. Rejected because it still couples application tests to in-app content details, which the rule is meant to stop.
- **Also update user-level agent role files to drop generic test expectations** — strongest case: one consistent instruction surface everywhere. Rejected because user-level global configuration is outside this repository's scope and would affect other repositories; it can be requested separately.
- **Amend `docs/promotion.md` "Proof expectations"** — strongest case: removes any surface mentioning required tests. Rejected because promotion targets native Rust host behavior (app development), where normal testing still applies; the section does not conflict.

## Consequences

- **Benefit:** future proof/content changes stay narrowly scoped — no Rust host test churn or `cargo test` requirement for in-app VM content — while host/application development keeps normal tests and review expectations. Docs and changelog still stay factual through mechanical doc alignment.
- **Cost / trade-off:** host tests that assert proof-content details are knowingly frozen and may fail or become stale after proof-content changes; results must report those as known gaps. Until the follow-up cleanup lands, the suite and rule are slightly out of sync, and reviewers/executors must judge the host-vs-in-app-content boundary (docs and capability contracts help). The cleanup scope must preserve host-behavior coverage when removing proof assertions. Root `AGENTS.md` gained one rule bullet; no runtime, code, test, harness, or durable-state behavior changed in this scope. Verification: `AGENTS.md` content matches the approved bullet, note links resolve, advisory note validation passes, and `git diff --check` is clean.
- **Related notes:** [Mechanical doc alignment for approved changes](../../implemented/process/2026-12-24-mechanical-doc-alignment.md), [Repository knowledge structure and decision notes](../../implemented/process/2026-12-24-knowledge-structure.md), [Isolated prebuilt-host fast headless harness](../../implemented/testing/2026-12-22-isolated-prebuilt-headless-harness.md), [Bounded Cargo build resources](../../implemented/process/2026-12-24-bounded-cargo-build-resources.md).
