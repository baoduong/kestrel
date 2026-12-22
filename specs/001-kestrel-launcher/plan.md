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

Two findings from Phase 0 materially shape this plan and are not hidden in an appendix:

1. **No measured hotkey-to-window latency figures exist publicly for any stack**, Rust or Swift.
   The 100 ms budget is defensible engineering reasoning, not a cited number. Spike S-01 measures
   it before the architecture is locked.
2. **macOS cannot hard-limit a child process's memory.** `RLIMIT_AS` is accepted by `setrlimit`
   and then not enforced, and there is no cgroup equivalent. Constitution Principle VI promises
   something the platform does not offer. This is recorded in Complexity Tracking with a
   recommended constitution amendment rather than papered over.

## Technical Context

**Language/Version**: Rust (2024 edition, current stable toolchain). No Swift, no Objective-C
source files, no Xcode project.

**Primary Dependencies**:

| Area | Choice | Version | Decision |
| --- | --- | --- | --- |
| Objective-C runtime bridge | `objc2` | 0.6.5 | [D-02](./research.md) |
| AppKit / Foundation bindings | `objc2-app-kit`, `objc2-foundation` | 0.3.2 | D-02 |
| CoreGraphics / ApplicationServices / CoreServices bindings | `objc2-core-graphics`, `objc2-application-services`, `objc2-core-services` | 0.3.2 | D-04, D-06, D-07 |
| Global hotkey | `global-hotkey` (Carbon `RegisterEventHotKey`) | 0.11.0 | D-03 |
| Fuzzy matching | `nucleo-matcher` (used directly, not `nucleo`) | 0.3.1 | D-10 |
| Storage | `rusqlite`, feature `bundled` | 0.44.0 | D-12 |
| Secrets | `security-framework` | 3.7.0 | D-08 |
| Filesystem watching | `notify` (FSEvents) | 9.0.1 | D-09 |
| Async runtime (extension host only) | `tokio` | 1.55 | D-15 |
| Child process groups | `process-wrap` | 11.1.0 | D-15 |
| Protocol encoding | `serde_json`, `tokio-util` `LinesCodec` | 1.0.157 / 0.7.20 | D-14 |
| Manifest parsing | `toml` + `serde`, schema via `schemars` | 1.2.3 / 1.2.3 | D-18 |
| Low-level syscalls | `libc`, `nix` | 0.2.192 / 0.32.0 | D-16 |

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

Constitution v1.0.0, seven principles. Both evaluations recorded.

| # | Principle | Initial (pre-research) | Post-design | How the design satisfies it |
| --- | --- | --- | --- | --- |
| I | Local-Only, Account-Free | PASS | **PASS** | No networking crate appears anywhere in the dependency table. Storage is a local SQLite file plus local blobs. The only process permitted to open a socket is a user-installed extension, and because extensions are separate processes, launcher traffic is trivially distinguishable from extension traffic — which is exactly what makes SC-016 verifiable by monitoring the launcher PID alone. |
| II | Latency Is a Feature | PASS | **PASS, pending S-01** | Panel pre-created at launch and only shown on hotkey; matching is a synchronous sub-millisecond pass over an in-memory corpus; the extension host is the only async subsystem and never blocks the interaction path. **Caveat:** no public measurement exists for any stack (R-01), so this is reasoned rather than proven. Spike S-01 must pass before the architecture is locked. |
| III | Keyboard-Complete | PASS | **PASS** | Every capability in the spec is reachable via the panel's text field and the action menu. The design adds no mouse-only path. `NSTableView` is driven by arrow keys and Return. |
| IV | Original Work | PASS | **PASS** | Kestrel's name, panel design, result layout and copy are its own. The extension protocol (D-14) and manifest (D-18) are designed from first principles for this project; FR-052a and FR-064 forbid emulating any third-party launcher's extension API, and nothing in the design does. No third-party assets, interface text or code enter the repository. Research studied published platform APIs and open-source crates only. |
| V | Permission Denial Degrades One Feature | PASS | **PASS** | Deliberately reinforced by D-03: the Carbon hotkey requires **no permission at all**, so summon-type-launch and the calculator work on a machine where the user has granted nothing. Accessibility gates only window management and text insertion; Input Monitoring gates only keyword expansion; Full Disk Access affects only file-search coverage. Each is requested at first use of its own feature and polled for grant, since macOS sends no notification. |
| VI | Extensions Cannot Take Down the Launcher | PASS | **PARTIAL — see Complexity Tracking C-01** | Crash, hang, time-budget overrun, protocol death and CPU overrun are all enforceable and enforced (process groups, tokio timeouts, `RLIMIT_CPU`, concurrent pipe drain, bounded stderr). **Memory is monitored and punished, not prevented** — macOS offers no hard memory limit for a child process. The launcher stays responsive regardless, so the principle's intent holds; its enforcement claim does not. |
| VII | Owner-Verifiable, Owner-Sized | PASS | **PASS, strengthened** | Three places the design deliberately chose the smaller option and recorded why: `nucleo-matcher` instead of the threaded `nucleo` wrapper (corpus is ~500 items, not millions); no FTS5 anywhere, since its only candidate consumer is gone; no sandbox in v1 instead of a seatbelt profile that would break interpreter-based extensions. The 2026-12-22 removal of clipboard history is this principle working as intended — the owner does not use the feature, so building it would have been infrastructure for a user who does not exist. |

**Gate result: PASS with one documented deviation (C-01).** No unjustified conflict blocks this
plan.

### Required follow-up outside this plan

Principle VI's wording should be amended to match what macOS can enforce. Recommended constitution
amendment, **v1.0.0 → v1.1.0** (MINOR — guidance materially clarified, nothing permitted that was
previously forbidden):

> An extension that crashes, hangs, exceeds its CPU or wall-clock budget, or violates the protocol
> MUST leave the launcher responsive and MUST NOT affect any other extension. Extension memory
> growth MUST be monitored, and an extension exceeding its memory budget MUST be terminated within
> one sampling interval. macOS provides no hard memory limit for a child process; Kestrel therefore
> guarantees detection and termination, not prevention. Process isolation here is a **stability**
> boundary, not a **security** boundary — an extension runs with the user's full privileges.

This is a documentation fix, not a design change. Run `/speckit.constitution` to apply it.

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
└── tasks.md                       # Phase 2 — created by /speckit.tasks, not here
```

### Source Code (repository root)

```text
Cargo.toml                         # workspace root
crates/
├── kestrel-app/                   # binary: NSApplication bootstrap, LSUIElement, wiring
│   └── src/main.rs
├── kestrel-ui/                    # ONLY crate allowed to contain unsafe AppKit calls
│   └── src/
│       ├── panel.rs               # NSPanel: borderless, non-activating, CanJoinAllSpaces
│       ├── query_field.rs         # NSTextField + delegate
│       ├── result_list.rs         # NSTableView + data source
│       └── effect.rs              # NSVisualEffectView, appearance following
├── kestrel-core/                  # pure safe Rust: no objc2, no I/O. Unit-testable alone.
│   └── src/
│       ├── corpus.rs              # searchable item set
│       ├── matcher.rs             # nucleo-matcher wrapper, tiering
│       ├── ranking.rs             # frecency + per-query override (D-11)
│       └── calc.rs                # expression evaluation + unit conversion
├── kestrel-store/                 # rusqlite: schema, migrations, blob GC
├── kestrel-platform/              # macOS system APIs, each behind a trait for test fakes
│   └── src/
│       ├── hotkey.rs              # global-hotkey / Carbon
│       ├── apps.rs                # bundle discovery + FSEvents (D-09)
│       ├── clipboard.rs           # read/write the CURRENT item only — no polling, no history
│       ├── windows.rs             # AXUIElement move/resize (D-04)
│       ├── insertion.rs           # CGEventTap + CGEventPost (D-06)
│       ├── spotlight.rs           # MDQuery (D-07)
│       ├── keychain.rs            # security-framework (D-08)
│       └── permissions.rs         # TCC state polling, per-feature gating
├── kestrel-ext/                   # extension host: supervisor, protocol, manifest
│   └── src/
│       ├── protocol.rs            # NDJSON + JSON-RPC envelopes (D-14)
│       ├── manifest.rs            # TOML parse + validate() + schemars (D-18)
│       ├── supervisor.rs          # spawn, process group, drain, classify exit (D-15)
│       └── limits.rs              # RLIMIT_CPU, phys_footprint watchdog (D-16)
└── kestrel-bench/                 # criterion benchmarks for the SC budgets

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

## Spikes — run before locking the architecture

These exist because Phase 0 produced reasoned conclusions where measurements were unavailable.
They are deliberately small and each has a binary outcome.

| ID | Spike | Answers | If it fails |
| --- | --- | --- | --- |
| **S-01** | Pre-created `NSPanel` + `NSVisualEffectView` via objc2. Stamp `mach_absolute_time` at hotkey callback and at first-responder-accepting-input. Also stamp keystroke → `reloadData` return. | R-01: is the 100 ms / 50 ms budget real on this stack? | Re-open D-02; evaluate the Swift-shell fallback before writing feature code. |
| ~~S-02~~ | **Cancelled 2026-12-22.** Probed whether a background agent triggers a pasteboard privacy prompt. It existed only to decide whether clipboard history was shippable; that story is out of scope, so the question no longer has a consumer. | — | — |
| **S-03** | `criterion` benchmark: `nucleo-matcher` over a synthetic 500-item corpus. | D-10: is the sub-millisecond estimate right? | Reconsider `frizbee`. |
| **S-04** (reduced 2026-12-22) | Keyword expansion against a system-standard text field, a terminal, a password field, and a Vietnamese Telex input session. Applications that implement their own text input are out of FR-029's guarantee and out of this spike. | R-04: is expansion reliable within the guaranteed set? | Narrow FR-029 further, or cut keyword expansion and keep launcher insertion only. |
| **S-05** | Verify `RLIMIT_AS` non-enforcement and confirm `proc_pid_rusage` / `ri_phys_footprint` readability for a spawned child on the target release. | D-16: is the watchdog the right mechanism? | If a hard limit turns out to be available, C-01 disappears and Principle VI stands unamended. |

**S-01 now gates the rest of the work on its own.** Removing clipboard history retired R-02,
which had been the highest-severity unknown in the project — the risk that a macOS pasteboard
privacy prompt would make an entire user story unshippable. That question is simply gone, not
deferred. S-01 (latency) is the remaining gate, because a negative result there changes the UI
architecture and a UI change after five stories are built is a rewrite.

## Implementation Order

Derived from the spec's story priorities, adjusted for what the research showed to be risky.

| Phase | Scope | Stories | Notes |
| --- | --- | --- | --- |
| 0 | Spikes S-01, S-03, S-05 | — | Must complete before feature code. S-01 first. |
| 1 | Workspace skeleton, `.app` bundle with `LSUIElement`, **stable local code signing** | — | Signing is a prerequisite, not packaging: Accessibility and Keychain grants are bound to the signature (D-04, D-08, R-06). Unsigned rebuilds silently lose both. |
| 2 | Panel + hotkey + app discovery + matcher + ranking | **P1** | The MVP. Ships usable on its own with zero permissions granted. |
| 3 | Calculator and unit conversion | **P2** | Pure `kestrel-core`, no new permission, no new dependency. |
| 4 | SQLite store, then snippets: management and launcher insertion first, keyword expansion last | **P3** | Now the first story needing durable storage, so it carries the schema and migration work. Split deliberately — insertion is reliable, expansion is not (D-06). |
| 5 | Window management | **P4** | First feature requiring Accessibility. Exercises the permission-degradation path for real. |
| 6 | System commands and Quicklinks | **P5** | Completes the v1 scope. |
| 7 | Extension host, protocol, manifest, reference extensions, conformance harness | **P6** | Post-v1. Contracts are written now so the architecture does not need rework. |

## Complexity Tracking

| Violation | Why Needed | Simpler Alternative Rejected Because |
| --- | --- | --- |
| **C-01: Principle VI is only partially enforceable.** Extension memory is monitored by polling `ri_phys_footprint` every 250-500 ms and terminating violators, rather than being capped. | macOS accepts `RLIMIT_AS`/`RLIMIT_DATA`/`RLIMIT_RSS` via `setrlimit` and then does not enforce them — `malloc` uses `mmap` and the kernel does not enforce RSS. There are no cgroups. Jetsam limits are entitlement-gated and unavailable to an ordinary application. `RLIMIT_NPROC` is per-*user*, so using it would throttle the owner's own shell. Polling `ri_phys_footprint` is the same figure Activity Monitor reports and needs no entitlement for a child the app spawned. | A hard limit was the simpler and preferred design. It does not exist on this platform. The alternative of *claiming* enforcement while implementing a watchdog was rejected outright: a constitution that asserts an unenforceable guarantee is worse than one that states the real boundary. Recommended fix is the v1.1.0 amendment above, not a code change. |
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
