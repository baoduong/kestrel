# Implementation Plan: Kestrel — Keyboard-First macOS Launcher

**Branch**: `001-kestrel-launcher` | **Date**: 2026-12-22 | **Spec**: [spec.md](./spec.md)

**Research**: [research.md](./research.md) | **Data model**: [data-model.md](./data-model.md) |
**Contracts**: [contracts/](./contracts/) | **Quickstart**: [quickstart.md](./quickstart.md)

## Summary

Kestrel is a background macOS agent with no Dock icon. A global hotkey summons a pre-created,
borderless, non-activating panel; the user types; a ranked list of applications, commands,
snippets, Quicklinks and extension results appears; Return runs the top action and the panel
dismisses. Everything is local — no account, no network, no telemetry.

The technical approach is a single Rust workspace with no Swift and no Xcode project. The UI is
real AppKit driven through generated `objc2` bindings, so native text, vibrancy and the
accessibility tree come free and the panel can legitimately float over full-screen spaces. The
interaction path is kept synchronous and allocation-light: the panel is created once at launch and
only shown on hotkey, and matching runs a Smith-Waterman aligner over an in-memory corpus of
roughly 500 items, which costs tens of microseconds. Persistence is SQLite in WAL mode with image
blobs kept on disk. Extensions are separate processes speaking JSON-RPC-shaped newline-delimited
JSON over stdio, each supervised in its own process group.

Two findings from Phase 0 materially shape this plan. Both began as reasoning and are now
**measured**; the spikes that settled them ran on 2026-12-22 and are recorded in
[research.md](./research.md).

1. **No measured hotkey-to-window latency figures existed publicly for any stack**, Rust or Swift,
   so the 100 ms budget was reasoning rather than evidence. Spike S-01 produced the evidence:
   summon p95 **0.75-0.85 ms** against 100 ms, keystroke-to-render p95 **0.004-0.005 ms** against
   50 ms. Decision D-02 stands and risk R-01 is closed. The spike contains **no `unsafe` blocks
   at all**, because `objc2-app-kit` exposes the AppKit methods it needed as safe typed calls.

   A second claim made here on 2026-12-22 — that no `define_class!` subclass was required for the
   panel to take key status — has been **retracted**. The spike called `makeKeyWindow()` and threw
   away the result; asserting it in the production panel showed it fails. A subclass overriding
   `canBecomeKeyWindow` is required (task T025), and the production panel carries one `unsafe`
   block with a SAFETY comment. See research.md D-02.
2. **macOS cannot hard-limit a child process's memory**, and spike S-05 found the situation
   starker than expected: `setrlimit(RLIMIT_AS, …)` does not merely go unenforced, it **fails with
   `EINVAL`**, the default limit is unbounded and cannot be lowered, and a child told to cap itself
   at 64 MiB allocated and touched 256 MiB. Constitution v1.1.0 amended Principle VI to match,
   so this plan no longer carries a deviation.

## Technical Context

**Language/Version**: Rust (2024 edition, current stable toolchain). No Swift, no Objective-C
source files, no Xcode project.

**Primary Dependencies**:

`✅` means the crate is in a `Cargo.toml` today. The rest are selected but not yet pulled in;
each arrives with the task that first needs it, so the dependency graph stays justified.

| Area | Choice | Version | In use | Decision |
| --- | --- | --- | --- | --- |
| Objective-C runtime bridge | `objc2` | 0.6.5 | ✅ | [D-02](./research.md) |
| AppKit / Foundation bindings | `objc2-app-kit`, `objc2-foundation` | 0.3.2 | ✅ | D-02 |
| CoreGraphics / ApplicationServices / CoreServices bindings | `objc2-core-graphics`, `objc2-application-services`, `objc2-core-services` | 0.3.2 | | D-04, D-06, D-07 |
| Global hotkey | `global-hotkey` (Carbon `RegisterEventHotKey`) | 0.11.0 | | D-03 |
| Fuzzy matching | `nucleo-matcher` (used directly, not `nucleo`) | 0.3.1 | ✅ | D-10 |
| Storage | `rusqlite`, feature `bundled` | 0.44.0 | | D-12 |
| Secrets | `security-framework` | 3.7.0 | | D-08 |
| Filesystem watching | `notify` (FSEvents) | 9.0.1 | | D-09 |
| Async runtime (extension host only) | `tokio` | 1.55 | | D-15 |
| Child process groups | `process-wrap` | 11.1.0 | | D-15 |
| Protocol encoding | `serde_json`, `tokio-util` `LinesCodec` | 1.0.157 / 0.7.20 | | D-14 |
| Manifest parsing | `toml` + `serde`, schema via `schemars` | 1.2.3 / 1.2.3 | | D-18 |
| Low-level syscalls | `libc` | 0.2.192 | ✅ | D-16 |
| Benchmarking | `criterion` (dev-dependency) | 0.7.0 | ✅ | S-03 |

**Storage**: SQLite (WAL, `synchronous=NORMAL`, one transaction per record) at
`~/Library/Application Support/Kestrel/kestrel.db`. Every stored value is text — there is no
binary payload store, because clipboard history was its only consumer and is out of scope.
Extension secrets live in the macOS Keychain, never in the database or any file.

**Testing**: `cargo test` for unit and integration tests. `criterion` for the budget benchmarks in
Performance Budgets. A conformance harness for the extension protocol that deliberately exercises
crash, hang, memory flood, stdout garbage and a forked grandchild. Latency instrumentation uses
`mach_absolute_time` stamps.

**Target Platform**: macOS, Apple Silicon and Intel, built as a universal `.app` bundle with
`LSUIElement` set. Minimum supported version is the current macOS release and the two preceding
major releases.

**Project Type**: Native desktop application — a background agent plus a floating panel UI, with a
multi-crate Cargo workspace.

**Performance Goals**: SC-001 hotkey → field accepting input < 100 ms p95. SC-002 final keystroke →
ranked results rendered < 50 ms p95. SC-003 cold launch → first query servable < 1 s. SC-004
calculation result within one display frame.

**Constraints**: SC-005 < 1% of one CPU core while idle over 10 minutes. SC-006 < 150 MB resident
with the full corpus loaded. Offline-capable with zero outbound connections from the launcher
process (Principle I). Fully usable with no OS permissions granted (Principle V).

**Scale/Scope**: one user, one machine. Corpus ~300 applications + ~100 commands + user snippets,
Quicklinks and aliases. v1 ships Stories P1-P5; P6 (extensions) is designed now so the
architecture accommodates it and built after.

## Constitution Check

*GATE: evaluated before Phase 0 research, re-evaluated after Phase 1 design.*

Constitution **v1.1.0**, seven principles. Three evaluations recorded: before Phase 0 research,
after Phase 1 design, and after Phase 0 spikes measured what had previously only been reasoned.

| # | Principle | Initial (pre-research) | Post-design | How the design satisfies it |
| --- | --- | --- | --- | --- |
| I | Local-Only, Account-Free | PASS | **PASS** | No networking crate appears anywhere in the dependency table. Storage is a local SQLite file plus local blobs. The only process permitted to open a socket is a user-installed extension, and because extensions are separate processes, launcher traffic is trivially distinguishable from extension traffic — which is exactly what makes SC-016 verifiable by monitoring the launcher PID alone. |
| II | Latency Is a Feature | PASS | **PASS — measured 2026-12-22** | Panel pre-created at launch and only shown on hotkey; matching is a synchronous sub-millisecond pass over an in-memory corpus; the extension host is the only async subsystem and never blocks the interaction path. The earlier caveat is withdrawn: spike S-01 measured summon p95 **0.75-0.85 ms** against 100 ms and keystroke-to-render p95 **0.004-0.005 ms** against 50 ms, and S-03 measured a full matcher pass at **5-9 µs**. Risk R-01 is closed. |
| III | Keyboard-Complete | PASS | **PASS** | Every capability in the spec is reachable via the panel's text field and the action menu. The design adds no mouse-only path. `NSTableView` is driven by arrow keys and Return. |
| IV | Original Work | PASS | **PASS** | Kestrel's name, panel design, result layout and copy are its own. The extension protocol (D-14) and manifest (D-18) are designed from first principles for this project; FR-052a and FR-064 forbid emulating any third-party launcher's extension API, and nothing in the design does. No third-party assets, interface text or code enter the repository. Research studied published platform APIs and open-source crates only. |
| V | Permission Denial Degrades One Feature | PASS | **PASS** | Deliberately reinforced by D-03: the Carbon hotkey requires **no permission at all**, so summon-type-launch and the calculator work on a machine where the user has granted nothing. Accessibility gates only window management and text insertion; Input Monitoring gates only keyword expansion; Full Disk Access affects only file-search coverage. Each is requested at first use of its own feature and polled for grant, since macOS sends no notification. |
| VI | Extensions Cannot Take Down the Launcher | PASS | **PASS as of constitution v1.1.0** | Crash, hang, time-budget overrun, protocol death and CPU overrun are all enforceable and enforced (process groups, tokio timeouts, `RLIMIT_CPU`, concurrent pipe drain, bounded stderr). Memory is monitored and terminated, not prevented. This was a PARTIAL against constitution v1.0.0, whose wording implied memory enforcement the platform does not offer. Spike S-05 measured the reality, the v1.1.0 amendment matched the principle to it, and the design now complies as written rather than by exemption. |
| VII | Owner-Verifiable, Owner-Sized | PASS | **PASS, strengthened** | Three places the design deliberately chose the smaller option and recorded why: `nucleo-matcher` instead of the threaded `nucleo` wrapper (corpus is ~500 items, not millions); no FTS5 anywhere, since its only candidate consumer is gone; no sandbox in v1 instead of a seatbelt profile that would break interpreter-based extensions. The 2026-12-22 removal of clipboard history is this principle working as intended — the owner does not use the feature, so building it would have been infrastructure for a user who does not exist. |

**Gate result: PASS, no outstanding deviation.** Every principle is satisfied as written. The one
deviation this plan previously carried (C-01) was resolved on 2026-12-22, not waived.

### How the one deviation was closed

Against constitution v1.0.0 this plan carried a documented deviation: Principle VI listed memory
leaks alongside crashes and hangs as failures isolation MUST survive, which reads as a promise of
enforcement, while the design could only detect and terminate.

Rather than argue the point, spike S-05 measured it:

- `setrlimit(RLIMIT_AS, …)` fails outright with `EINVAL` on the target release.
- The default limit is unbounded and cannot be lowered.
- A child told to cap itself at 64 MiB went on to allocate and **touch** 256 MiB.
- `proc_pid_rusage` does report a child's physical footprint accurately (129 MiB observed for a
  128 MiB child), so the watchdog in T119 is viable.

The measurement was stronger than the research predicted — D-16 expected the call to be accepted
and silently ignored, not rejected. Constitution v1.1.0 then narrowed Principle VI to guarantee
detection and termination within one sampling interval, stated that prevention is unavailable on
this platform, and added that isolation here is a **stability** boundary rather than a **security**
one.

The sequence matters and is the pattern this project should keep: *measure, then amend, then
build.* The alternative — writing code against a principle the code cannot honour — is how a
project ends up believing it holds guarantees it does not.

## Project Structure

### Documentation (this feature)

```text
specs/001-kestrel-launcher/
├── spec.md                        # What and why (complete)
├── plan.md                        # This file
├── research.md                    # Phase 0: 18 decisions, 6 open risks
├── data-model.md                  # Phase 1: entities, schema, state transitions
├── quickstart.md                  # Phase 1: runnable validation scenarios
├── checklists/
│   └── requirements.md            # Spec quality checklist, 16/16
├── contracts/
│   ├── extension-protocol.md      # Phase 1: wire protocol for extension authors
│   └── extension-manifest.md      # Phase 1: manifest schema
└── tasks.md                       # 149 tasks, 9 phases. 9 done (T001-T009).
                                   # The operative execution list.
```

### Source Code (repository root)

`✅` marks what exists on disk today. Everything else is planned and named by a task in
[tasks.md](./tasks.md), which is the operative list.

```text
Cargo.toml                      ✅ workspace root, 7 members
rustfmt.toml  clippy.toml       ✅ format and lint config
scripts/check.sh                ✅ fmt + clippy -D warnings + test, one run
crates/
├── kestrel-app/                ✅ binary: NSApplication bootstrap, LSUIElement, wiring
│   └── src/
│       ├── main.rs             ✅ (stub; NSApplication bootstrap lands in T021)
│       ├── bus.rs                 channels between AppKit main thread and workers (T022)
│       ├── logging.rs             rotating file log, no in-app viewer (FR-065/066, T023)
│       └── update.rs              user-consented update check (FR-060, T140)
├── kestrel-ui/                 ✅ ONE of two crates allowed to use unsafe
│   └── src/
│       ├── panel.rs               NSPanel: borderless, non-activating, CanJoinAllSpaces
│       ├── query_field.rs         NSTextField + delegate
│       ├── result_list.rs         NSTableView + data source
│       ├── effect.rs              NSVisualEffectView, appearance following
│       ├── confirm.rs             confirmation gate for destructive commands (FR-040)
│       ├── extension_install.rs   install review and preference prompts
│       └── preferences.rs         preferences surface (FR-053)
├── kestrel-core/               ✅ pure safe Rust: no objc2, no I/O. Unit-testable alone.
│   └── src/
│       ├── corpus.rs              searchable item set
│       ├── matcher.rs             nucleo-matcher wrapper, tiering
│       ├── ranking.rs             frecency + per-query override (D-11)
│       ├── calc.rs                expression evaluation
│       ├── units.rs               unit conversion
│       ├── layouts.rs             window layout geometry
│       ├── snippets.rs            placeholder resolution
│       └── quicklinks.rs          argument substitution and encoding
├── kestrel-store/              ✅ rusqlite: schema, migrations
│   └── src/
│       ├── db.rs  migrations.rs   WAL connection, schema version gate
│       ├── usage.rs  aliases.rs   ranking state
│       ├── snippets.rs  quicklinks.rs  preferences.rs  extensions.rs
├── kestrel-platform/           ✅ macOS system APIs, each behind a trait for test fakes
│   └── src/
│       ├── hotkey.rs              global-hotkey / Carbon
│       ├── apps.rs                bundle discovery + FSEvents (D-09)
│       ├── clipboard.rs           read/write the CURRENT item only — no polling, no history
│       ├── windows.rs             AXUIElement move/resize (D-04)
│       ├── insertion.rs           CGEventTap + CGEventPost (D-06)
│       ├── spotlight.rs           MDQuery (D-07)
│       ├── keychain.rs            security-framework (D-08)
│       ├── permissions.rs         TCC state polling, per-feature gating
│       ├── system.rs              system commands (FR-039)
│       └── login_item.rs          start at login (FR-059)
├── kestrel-ext/                ✅ extension host: supervisor, protocol, manifest
│   └── src/
│       ├── protocol.rs            NDJSON + JSON-RPC envelopes (D-14)
│       ├── manifest.rs  schema.rs TOML parse + validate() + schemars (D-18)
│       ├── supervisor.rs          spawn, process group, drain, classify exit (D-15)
│       └── limits.rs              RLIMIT_CPU, phys_footprint watchdog (D-16)
└── kestrel-bench/              ✅ benchmarks and spikes for the SC budgets
    ├── benches/matcher.rs      ✅ S-03: full-corpus pass, 5-9 µs
    └── src/bin/
        ├── spike_panel.rs      ✅ S-01: summon and render latency
        └── spike_rlimit.rs     ✅ S-05: child memory limits

examples/extensions/               # reference extensions proving language-agnosticism
├── hello-bash/
├── hello-python/
└── hello-rust/

tests/
├── integration/                   # cross-crate: corpus → match → rank → render model
└── conformance/                   # extension harness: crash, hang, memory flood, stdout
                                   # garbage, forked grandchild
```

**Structure Decision**: A Cargo workspace with one strict rule — **`unsafe` and `objc2` are
confined to `kestrel-ui` and `kestrel-platform`.** `kestrel-core` is pure safe Rust with no
platform dependency, so the matcher, ranker and calculator are unit-testable without a window
server, a running app or any permission. That boundary is what makes the Phase 0 mitigation for
D-02 enforceable: if `kestrel-ui` grows past roughly 1,500 lines, the hand-rolled-AppKit cost has
exceeded its estimate and the Swift-shell fallback should be reconsidered. Each `kestrel-platform`
module sits behind a trait so integration tests can substitute fakes.

## Spikes — Phase 0 complete

These existed because Phase 0 produced reasoned conclusions where measurements were unavailable.
Each had a binary outcome. **All architecture-gating spikes ran on 2026-12-22 and passed.**

| ID | Status | Result |
| --- | --- | --- |
| **S-01** panel latency | ✅ **PASS** | Summon → field accepting input p95 **0.75-0.85 ms** (budget 100 ms); keystroke → `reloadData` p95 **0.004-0.005 ms** (budget 50 ms). Three consecutive runs, 200 samples each. D-02 stands; R-01 closed. First summon after launch, 21-25 ms, measured and reported separately as cold-start work. |
| ~~S-02~~ | **Cancelled** | Probed whether a background agent triggers a pasteboard privacy prompt. Existed only to decide whether clipboard history was shippable; that story left scope, so the question lost its consumer. |
| **S-03** matcher | ✅ **PASS** | Full synchronous pass over a 500-item corpus: **5-9 µs**. D-10 confirmed — `nucleo-matcher` used directly, no threaded wrapper. Counter-intuitive finding recorded: a one-character query is the *slowest* case, not the longest. |
| **S-04** keyword expansion | ⏳ **Deferred to Story P3** (task T080a) | Not an architecture gate. It needs a working expansion implementation to test, so it belongs to the story that builds one. Reduced on 2026-12-22 to the FR-029 guaranteed set. |
| **S-05** memory limits | ✅ **PASS** | `setrlimit(RLIMIT_AS)` fails with `EINVAL`; default unbounded and unlowerable; a child capped at 64 MiB allocated and touched 256 MiB. `proc_pid_rusage` reports 129 MiB for a 128 MiB child, so the T119 watchdog is viable. R-03 closed; constitution amended to v1.1.0. |

**The architecture is now locked.** S-01 was the last gate: a negative result there would have
re-opened D-02 and changed the UI layer, and a UI change after five stories are built is a rewrite
rather than a refactor. It passed with roughly 120× headroom, so feature work can proceed without
that hanging over it.

Risk R-02 — a macOS pasteboard privacy prompt making an entire user story unshippable — was the
highest-severity unknown in the project and was **retired rather than deferred** when clipboard
history left scope.

## Implementation Order

Derived from the spec's story priorities, adjusted for what the research showed to be risky.

Phase numbering here matches [tasks.md](./tasks.md) phases 1-9 offset by one: plan Phase 0 and
Phase 1 together are tasks.md Phase 1 (setup and spikes), and plan Phase *n* is tasks.md Phase
*n+1* thereafter. The task list is the operative document for execution.

| Phase | Scope | Stories | Notes |
| --- | --- | --- | --- |
| 0 ✅ | Spikes S-01, S-03, S-05 | — | **Complete 2026-12-22.** All passed; architecture locked. |
| 1 | Workspace skeleton ✅, `.app` bundle with `LSUIElement`, **stable local code signing** | — | Workspace, lint config and quality-gate script are done (T001-T003). Signing is a prerequisite, not packaging: Accessibility and Keychain grants are bound to the signature (D-04, D-08, R-06). Unsigned rebuilds silently lose both. |
| 2 | Panel + hotkey + app discovery + matcher + ranking | **P1** | The MVP. Ships usable on its own with zero permissions granted. |
| 3 | Calculator and unit conversion | **P2** | Pure `kestrel-core`, no new permission, no new dependency. |
| 4 | SQLite store, then snippets: management and launcher insertion first, keyword expansion last | **P3** | Now the first story needing durable storage, so it carries the schema and migration work. Split deliberately — insertion is reliable, expansion is not (D-06). Spike S-04 runs here. |
| 5 | Window management | **P4** | First feature requiring Accessibility. Exercises the permission-degradation path for real. |
| 6 | System commands and Quicklinks | **P5** | Completes the v1 scope. |
| 7 | Extension host, protocol, manifest, reference extensions, conformance harness | **P6** | Post-v1. Contracts are written now so the architecture does not need rework. |

## Complexity Tracking

| Violation | Why Needed | Simpler Alternative Rejected Because |
| --- | --- | --- |
| ~~**C-01**~~ **RESOLVED 2026-12-22 — no longer a deviation.** Extension memory is monitored by polling `ri_phys_footprint` every 250-500 ms and terminating violators, rather than being capped. | Spike S-05 measured the platform: `setrlimit(RLIMIT_AS, …)` fails with `EINVAL`, the default limit is unbounded and cannot be lowered, and a child told to cap itself at 64 MiB allocated and **touched** 256 MiB. There are no cgroups; Jetsam limits are entitlement-gated; `RLIMIT_NPROC` is per-*user* and would throttle the owner's own shell. `proc_pid_rusage` reported 129 MiB for a 128 MiB child, confirming the watchdog figure is accurate. | A hard limit was the simpler and preferred design; it does not exist on this platform. *Claiming* enforcement while implementing a watchdog was rejected outright. The fix was **constitution v1.1.0**, which narrowed Principle VI to guarantee detection and termination rather than prevention. The design now complies as written, so this row is history rather than an open exemption. |
| **C-02: Two supervision mechanisms for extension lifetime** — process groups for termination plus a separate polling watchdog for memory. | They solve different problems. Process-group kill handles crash, hang and timeout, including grandchildren. The watchdog is the only available answer to memory growth, per C-01. | A single mechanism would be simpler. Neither one alone covers both failure classes on macOS. |
| **C-03: An async runtime (`tokio`) exists solely for the extension host**, while the interaction path stays synchronous. | Extension supervision genuinely needs concurrent stdout/stderr draining, per-request timeouts and cancellation. Rebuilding those on threads is the documented path to pipe deadlocks and zombies (D-15). | Making the whole application async was rejected: the interaction path is a synchronous sub-millisecond matcher feeding an AppKit main thread, and wrapping it in a runtime would add scheduling latency against the tightest budget in the project (SC-002) for no gain. |

### Acknowledged limitations, to be documented in user-facing text

These are not violations; they are honest boundaries the contracts must state so no one mistakes
them for defects or for guarantees.

- An extension that deliberately calls `setsid()` detaches from its process group and escapes
  Kestrel's termination. macOS offers no subtree containment to an unprivileged application.
- There is **no security sandbox** in v1. An extension runs with the user's full privileges. The
  trust boundary is the install-time confirmation, where the manifest and its declarations are
  shown. Process isolation is a stability mechanism, not a security one.
- Keyword expansion cannot work under Secure Event Input, and is unreliable under input-method
  composition and in applications with their own key handling.
- File search quality is bounded by the system index. Files excluded from it are not findable, and
  an index-disabled volume yields an empty state rather than results.
