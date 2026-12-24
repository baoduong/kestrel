---

description: "Task list for Kestrel — Keyboard-First macOS Launcher"
---

# Tasks: Kestrel — Keyboard-First macOS Launcher

**Input**: Design documents from `/specs/001-kestrel-launcher/`

**Prerequisites**: [plan.md](./plan.md), [spec.md](./spec.md), [research.md](./research.md), [data-model.md](./data-model.md), [contracts/](./contracts/)

**Scope note**: Clipboard history was removed from scope on 2026-12-22 at the owner's direction.
Stories renumbered accordingly; v1 is **US1 through US5**, and US6 (extensions) is post-v1.

**Tests**: Test tasks appear only where the constitution's quality gates require them — the
performance budgets (Principle II), the no-network check (Principle I), the extension conformance
harness (Principle VI), and the pure-logic crates where a test is cheaper than a manual check.
This is not blanket TDD.

## Format: `[ID] [P?] [Story] Description`

- **[P]**: Can run in parallel (different files, no dependencies)
- **[Story]**: Which user story this task belongs to (US1..US6)
- Paths follow the workspace layout in [plan.md](./plan.md)

---

## Phase 1: Setup, Spikes & Shared Infrastructure

**Purpose**: Prove the architecture before building on it, then stand up the workspace.

**⚠️ S-01 gates everything.** A negative result changes the UI layer, and a UI change after five
stories are built is a rewrite, not a refactor.

- [X] T001 Create the Cargo workspace root `Cargo.toml` with members `kestrel-app`, `kestrel-ui`, `kestrel-core`, `kestrel-store`, `kestrel-platform`, `kestrel-ext`, `kestrel-bench` per the layout in plan.md
- [X] T002 [P] Add `rustfmt.toml` and `clippy.toml` at the repository root, and a `deny-warnings` CI-equivalent script in `scripts/check.sh` running `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`
- [X] T003 [P] Create `.gitignore` entries for `target/`, `*.app`, and local signing artifacts
- [X] T004 **SPIKE S-01**: in `crates/kestrel-bench/src/bin/spike_panel.rs`, build a pre-created borderless non-activating `NSPanel` with `NSVisualEffectView` via objc2, and stamp `mach_absolute_time` at the hotkey callback and at first-responder-accepting-input
- [X] T005 **SPIKE S-01**: extend `crates/kestrel-bench/src/bin/spike_panel.rs` to stamp keystroke → `NSTableView reloadData` return, and report p50/p95 over 200 samples
- [X] T006 **SPIKE S-01 GATE**: record measured p95 against the 100 ms (SC-001) and 50 ms (SC-002) budgets in `specs/001-kestrel-launcher/research.md` under D-02's open risk R-01; if either fails, STOP and re-open D-02 before any further task
- [X] T007 [P] **SPIKE S-03**: in `crates/kestrel-bench/benches/matcher.rs`, benchmark `nucleo-matcher` over a synthetic 500-item corpus with `criterion`, confirming the sub-millisecond estimate in D-10
- [X] T008 [P] **SPIKE S-05**: in `crates/kestrel-bench/src/bin/spike_rlimit.rs`, verify `RLIMIT_AS` non-enforcement on macOS and confirm `proc_pid_rusage` / `ri_phys_footprint` is readable for a spawned child, settling D-16 and plan Complexity Tracking C-01
- [X] T009 Record S-03 and S-05 outcomes in `specs/001-kestrel-launcher/research.md`; if S-05 shows a hard memory limit IS available, remove C-01 from plan.md and leave Constitution Principle VI unamended
- [X] T010 Create `crates/kestrel-app/Info.plist` with `LSUIElement` set so the app runs as a background agent with no Dock icon (FR-001)
- [X] T011 Add a bundle-assembly step in `scripts/bundle.sh` producing `target/release/Kestrel.app` from the built binary and Info.plist
- [X] T012 Add `scripts/sign.sh` applying a **stable local code-signing identity** to the bundle — Accessibility and Keychain grants are bound to signature plus path (research.md R-06), so an unsigned rebuild silently loses both

**Checkpoint**: `./scripts/check.sh` passes, `./scripts/bundle.sh && ./scripts/sign.sh` produces a signed agent bundle that launches with no window and no Dock icon.

---

## Phase 2: Foundational (Blocking Prerequisites)

**Purpose**: Infrastructure every story depends on.

**⚠️ CRITICAL**: No user story work begins until this phase completes.

- [X] T013 Define the `SearchableItem` struct and `ItemId` enum in `crates/kestrel-core/src/corpus.rs` per data-model.md's SearchableItem entity, with variants `App`, `Command`, `Snippet`, `Quicklink`, `File`, `Extension`
- [X] T014 [P] Define `MatchResult` and the `MatchTier` ordering (`Exact` > `Alias` > `Prefix` > `WordBoundary` > `Scattered`) in `crates/kestrel-core/src/matcher.rs` per data-model.md's MatchResult entity
- [X] T015 [P] Define `Action`, `ItemSource` and `IconRef` in `crates/kestrel-core/src/corpus.rs`
- [X] T016 Implement the SQLite connection factory in `crates/kestrel-store/src/db.rs` opening `~/Library/Application Support/Kestrel/kestrel.db` with `journal_mode=WAL` and `synchronous=NORMAL` per research.md D-12
- [X] T017 Implement the `meta` table and schema-version gate in `crates/kestrel-store/src/migrations.rs`, citing data-model.md `Meta.key` and `Meta.value`; a database written by a newer binary is refused by name and the app starts on an empty recoverable state rather than failing to launch
- [X] T018 [P] Implement the `preferences` table accessor in `crates/kestrel-store/src/preferences.rs` citing data-model.md `Preference.key` and `Preference.value` (JSON-encoded), so adding a preference needs no migration
- [X] T150 **Found 2026-12-23; no task owned this.** Carry out an extension's `Effect`
  (FR-046). `Response::Effect` has been in the protocol since US6 with all seven kinds defined,
  and `extensions.rs` matched only `Items` and `Error`, so every effect fell into
  `_ => "the extension returned nothing usable"` — false, since the extension returned exactly
  what the contract defines. The fourteenth instance of this project's recurring defect, and the
  one that blocked the owner's first real extension: a translate/rewrite command has no list to
  show, only an answer to hand back.
  - `copy-text`, `paste-text`, `open-url`, `open-path`, `show-items`, `show-message` and `none`
    are all carried out now. `paste-text` inserts before dismissing, the order snippet insertion
    already uses, because the panel never took keyboard focus.
  - Pinned by a test that runs a real extension process returning `copy-text` and asserts the
    effect arrives — not that it compiles.
  - The protocol contract documented one effect by example and named the other six. It now gives
    every kind its fields, which is SC-012 gap 12 from D-29 closed.

- [X] T151 **Found 2026-12-23 while writing the first real extension.** Pass an extension its
  declared preferences. `initialize` carried `BTreeMap::new()` — an empty map — so a preference
  could be declared, prompted for, written to the database or the Keychain, and still reach
  nobody. Resolved on the main thread because the store lives there, with a secret read once
  rather than sent as a key to look up. Pinned end to end by an extension that reports the value
  it was handed. *(Fifteenth instance.)*

- [X] T152 **Found the same hour.** Supply a preference value at all. `extension_install.rs` had
  `submit_secret`, `missing_required_preferences` and `has_stored_value`, and nothing called any
  of them, so an extension declaring a required API key could never be told one. Two ways now:
  `kestrel extension set --id --key --value`, and a popup, field and Save in the Extensions tab.
  A secret goes to the Keychain and a public value to the database, chosen from the manifest's
  declared type rather than from anything the owner has to get right. Verified on the real store:
  the value round-trips, the key lands in the Keychain, and grepping the application support
  directory for it finds nothing. *(Sixteenth.)*

- [X] T153 **The owner's design, 2026-12-23.** Act on the selection rather than on retyped text.
  Select anywhere, summon, run the command, read the answer, then decide: Cmd-V replaces the
  selection, Cmd-C copies. `focus::selected_text` reads `AXSelectedText` through Accessibility
  rather than sending Cmd-C and reading what lands, which would destroy whatever the owner had
  copied. Captured at summon, not at activation, because by activation the panel has been typed
  into and the application underneath may have lost its selection. `verify_selection` drives
  TextEdit through AppleScript and compares exactly.
  - Cmd-C and Cmd-V are claimed by the panel's `performKeyEquivalent` and only while an answer is
    on screen; otherwise the field editor keeps them, which is right everywhere else.
  - `replace_selection` waits for the frontmost process to stop being this one before pasting.
    `orderOut` returns before the window server moves focus, so an immediate paste landed in the
    panel on its way out. Unverifiable by probe — a CLI binary is not an application the window
    server gives focus to — and confirmed by the owner instead.

- [X] T154 **Found 2026-12-23 by audit.** Show an extension's icon. `manifest.icon` has been
  declared and validated since US6 and nothing read it. `icon_for` also had to stop asking
  `iconForFile` first: handed a PNG it answers with the icon macOS uses for PNG documents, so
  every extension declaring one would have shown the same picture of a file. *(Nineteenth.)*

- [X] T155 **Found 2026-12-23 by the owner.** No text field in the application could paste.
  Kestrel is `LSUIElement`, so it draws no menu bar, and AppKit matches Cmd-V against the main
  menu's key equivalents before walking the responder chain. With no main menu there was nowhere
  for that match to happen — true since the first commit, in the search field as much as in
  Preferences. The menu built for it is never drawn. *(Seventeenth.)*

- [X] T157 Reaching the owner's installed copy. `rm -rf` plus `cp` leaves LaunchServices pointing
  at a bundle that no longer exists and `open` fails with `error -600`, which says `procNotFound`
  and reads as a broken build. `scripts/install.sh` builds, signs, stops the running copy,
  replaces the bundle, re-registers it, launches it and checks it is actually running.

- [X] T160 **Found 2026-12-24 while looking for what was still unproven; no task owned this.**
  Make the Command-chord mapping testable, and test it. `performKeyEquivalent` decided what
  Cmd-Return, Cmd-K, Cmd-C and Cmd-V mean inside an `unsafe` objc method body that no test could
  call, and nothing anywhere exercised it.
  - **Why it mattered more than it looked.** Each of those chords is the *only* way to reach the
    feature behind it: pinning a result, FR-006's action menu, and copying or replacing an
    extension's answer. A typo in one arm would have compiled, passed every gate, and silently
    removed a feature — exactly the "written, marked done, nothing reaches it" shape found 22
    times in this project, but with no `pub fn` to notice was uncalled.
  - The decision is now `chord(characters, answering)`, a plain function beside the method that
    calls it, with the `unsafe` block reduced to reading the event. Three tests cover it: the two
    chords that answer regardless of what is on screen, the two that must stay with the field
    editor until there is an answer to act on, and the chords Kestrel must leave alone — claiming
    one it does nothing with would swallow the event from whatever would have handled it.

- [X] T159 **Found 2026-12-24 by searching for an extension's own keyword; no task owned this.**
  Carry a command's declared `subtitle` and `keywords` from its manifest into the corpus.
  `SearchableItem::extension_command` built every extension command with `subtitle: None` and
  `keywords: Vec::new()`, both hardcoded.
  - **The whole chain existed except its last step.** `extension-manifest.md` documents both
    fields, calls keywords "additional match text", `kestrel-ext`'s parser reads and validates
    them, and `Manifest::Command` carries them. They were dropped at the one boundary that
    matters, so an extension could declare any keyword it liked and be findable by none.
  - Found by typing `ghi`, a keyword the notes extension declares, and getting `Toggle Hidden
    Files` instead. With the fields carried through, the same query returns `New Note` first and
    `Search Notes` second, which matches on its `ghi chú` keyword.
  - Locked by `an_extension_commands_declared_keywords_are_what_find_it` in `kestrel-core`, which
    searches a corpus of one command by each of its declared keywords.

- [X] T158 **Found 2026-12-24 by building an extension that writes; no task owned this.** Give
  each extension the data directory the protocol contract promises it. `extension-protocol.md`
  says `data_dir` "is yours to use freely. Kestrel creates it and deletes it on uninstall", and
  shows a path of its own per extension. `extensions.rs` passed `job.extension.root` — the folder
  the extension was installed from.
  - **Why nothing caught it.** Every extension until now was stateless: `hello-bash`,
    `hello-python`, `hello-rust` and `openrouter` return an answer and write nothing, so the wrong
    directory was never written to. The notes extension is the first that stores anything, and it
    put its notes inside its own source folder.
  - **Both halves were wrong, in opposite directions.** `Store::uninstall_extension` already
    deleted `extension_data_root/<id>` — a directory nothing ever wrote to — so FR-051's "cached
    data" survived every uninstall, while real data sat in a folder uninstall never looks at and a
    fresh clone would not carry.
  - `Store` held `extension_data_root` privately with no way to ask it for one extension's
    directory, which is why the launcher had nothing better to pass. `extension_data_dir` creates
    it on demand; `Installed` carries it; `load` refuses an extension it cannot make one for,
    rather than quietly handing back the install folder again.

- [X] T156 **Found 2026-12-24 by audit; no task owned this.** Open the selected result's action
  menu with Cmd-K (FR-006). Return already ran the primary action, but there was no way to
  discover the other shortcuts or run an extension item's other declared actions.
  - **Why this is not a small fix.** T149 kept only the primary action ID. The menu needs each
    action's title and ID, even when there are more choices than visible rows. Its selection
    must be independent of the result selection: Escape restores that result, and Return
    dispatches the choice against it through the same handler as the shortcut.

- [X] T149 **Found 2026-12-23 by audit; no task owned this.** Run an extension result's own action
  (spec US1 line 50: "that result's primary action runs"). The whole mechanism exists and nothing
  reaches it: `kestrel-ext` defines `Action { id, title, primary }`, `Item::primary_action()` picks
  which one, the protocol has `action.run` and `Session::action()` builds the request. The app
  throws all of it away one step earlier — `extensions.rs:239` maps every returned `Item` to
  `item.title.clone()`, so `Finished::Items` is a `Vec<String>` and no action, id, subtitle or icon
  survives to be run.
  - **Why this is not a small fix.** `run()` drives one command through "initialize, run, shut
    down", so the session is gone by the time a result is on screen. Invoking an action means a
    second run that re-initializes and sends `action.run` with the item and action ids, plus
    carrying those ids through `Finished`, a `Hit` that holds them, and a `Runner::run_action`.
  - The dangerous half was fixed on 2026-12-23: `shown` disagreed with the rows on screen, so
    Return on the second extension result activated whatever had been second in the query that
    launched the command, and Return on "Running X…" re-ran it. Both now resolve to nothing
    rather than to the wrong thing.
  - Audit note: `Store::clear_usage` also has no caller anywhere. Unlike the above it answers no
    requirement — no FR asks for ranking history to be reset — so it is a speculative helper to
    delete or to justify, not a gap to fill.
  - **Done 2026-12-24.** Result rows keep their subtitles and their originating extension,
    command, item and primary action. Return sends `action.run` in a fresh session on the same
    worker; a row without an action stays on screen. The Bash reference action returns its
    greeting as a `copy-text` effect.

- [X] T148 **Found 2026-12-22 by audit; no task owned this.** Surface and run installed extension
  commands in the launcher (FR-045, FR-046, FR-047). US6 built the manifest, protocol, supervisor,
  limits, store, install flow and preferences tab, and T127 correctly added
  `SearchableItem::extension_command` in `kestrel-core`. Nothing in `kestrel-app` calls it:
  `Catalog` has no extensions field and `items()` never builds one, so an installed extension's
  commands never appear in search and the whole of US6 is unreachable from the launcher.
  - **Why this is not a small fix.** `kestrel-app` does not depend on `kestrel-ext` and has no
    tokio; the supervisor is async while the AppKit loop is synchronous `pump_once`. The bridge
    pattern already exists in `bus.rs` (worker thread plus channel), so follow it rather than
    inventing another.
  - **Scope**: load each enabled extension's manifest from its `install_path`; build items with
    `SearchableItem::extension_command`; add `Hit::ExtensionCommand`; run the chosen command
    through `Supervisor` off the interaction path; show its items, and its errors, in the panel.
  - **Done 2026-12-22, whole.** `kestrel-app/src/extensions.rs` loads each enabled extension's
    manifest and runs commands on a worker owning its own tokio runtime and `Supervisor`, the
    `bus.rs` shape. `Catalog` carries them, `items()` builds them with
    `SearchableItem::extension_command`, rows name the owning extension, and results come back
    into the panel. `kestrel extension install|list|enable|disable|remove` was added because
    nothing could install one — the reason US6 had never been exercised outside its own tests.
  - Verified end to end rather than by compiling: the launcher drives the bash reference
    extension through the protocol and gets `Xin chào Việt Nam!` back, and the test was proven
    to fail by sending a command name the manifest does not declare.

- [X] T019 Define the `Platform` traits in `crates/kestrel-platform/src/lib.rs` — one per subsystem (hotkey, apps, clipboard, windows, insertion, spotlight, keychain, permissions) — so integration tests can substitute fakes
  - **Deferred 2026-12-22, deliberately.** The stated purpose is "so integration tests can
    substitute fakes". No test does: `tests/integration/no_network.rs` runs the real binaries and
    the conformance harness spawns real extension processes. Eight traits with one impl each and
    zero substitutions is the speculative abstraction this project's scope rule forbids. Build it
    when a test actually needs to substitute a subsystem, and the shape will then be known rather
    than guessed.
  - **Closed as not done, by the owner's decision 2026-12-23.**
  - The stated purpose was "so integration tests can substitute fakes". No test does, and none
    was ever written that wanted to. Eight traits with one implementation each and zero
    substitutions is the speculative abstraction the scope rule forbids — the cost is paid at
    every call site and the benefit never arrived.
  - If a test ever does need to substitute a subsystem, introduce the trait for that one
    subsystem then, with the test that needs it in the same change.
- [X] T020 [P] Implement TCC permission-state polling in `crates/kestrel-platform/src/permissions.rs`; macOS sends no grant notification, so grants are polled, and each permission maps to the specific features it gates (FR-058)
- [X] T021 Implement the `NSApplication` bootstrap with accessory activation policy in `crates/kestrel-app/src/main.rs`, establishing the single AppKit main thread that Carbon hotkeys, `NSWorkspace` notifications and event taps all require
- [X] T022 Implement channel-based wiring between the AppKit main thread and Rust workers in `crates/kestrel-app/src/bus.rs`, so no subsystem blocks the interaction path (Principle II)
- [X] T023 [P] Configure structured logging to a size-bounded rotating file under `~/Library/Logs/Kestrel/` in `crates/kestrel-app/src/logging.rs`, readable with standard macOS tools (FR-065); secrets must never reach a log line (data-model.md `ExtensionPreference.value` secret rule), nor may snippet bodies or clipboard contents
- [X] T023a [P] Implement log rotation and total-size bounding in `crates/kestrel-app/src/logging.rs` so the log cannot grow without limit on a machine left running for months (FR-065)

**Checkpoint**: the agent launches, opens its database, reports permission state, and logs — with no UI yet.

---

## Phase 3: User Story 1 — Summon and Launch (Priority: P1) 🎯 MVP

**Goal**: Global hotkey summons a focused panel; typing produces ranked results; Return launches.

**Independent test**: From another application, press the hotkey, type three characters of an installed app's name, press Return, and that app comes to the foreground — with **zero permissions granted**.

### UI

- [X] T024 [US1] Implement the borderless non-activating `NSPanel` in `crates/kestrel-ui/src/panel.rs`, created once at launch and kept hidden; set `NSWindowCollectionBehavior::CanJoinAllSpaces | FullScreenAuxiliary` so it appears over full-screen spaces (FR-002)
- [X] T025 [US1] Subclass the panel via `define_class!` to override `canBecomeKeyWindow` in `crates/kestrel-ui/src/panel.rs`, required for a borderless panel to take focus
- [X] T026 [P] [US1] Implement the `NSVisualEffectView` background with system-appearance following in `crates/kestrel-ui/src/effect.rs`
- [X] T027 [US1] Implement the query `NSTextField` and its delegate in `crates/kestrel-ui/src/query_field.rs`, emitting committed text only — in-progress input-method composition must not trigger a search (spec edge case)
- [X] T028 [US1] Implement the result `NSTableView` and data source in `crates/kestrel-ui/src/result_list.rs` with arrow-key navigation and Return activation (FR-006, FR-007)
- [X] T029 [US1] Implement matched-character highlighting in `crates/kestrel-ui/src/result_list.rs` using the indices from `MatchResult.indices`
- [X] T030 [US1] Implement show/hide in `crates/kestrel-ui/src/panel.rs`: `orderFrontRegardless` + `makeKeyWindow` on summon; dismiss on Escape, on focus loss, and after an action; restore focus to the previously frontmost application (FR-004)
- [X] T031 [US1] Implement the empty state in `crates/kestrel-ui/src/result_list.rs` offering fallback actions rather than a blank list (FR-008)

### Platform

- [X] T032 [P] [US1] Implement global hotkey registration in `crates/kestrel-platform/src/hotkey.rs` using `global-hotkey` over Carbon `RegisterEventHotKey` per research.md D-03 — **no permission required**, and it consumes the combination
- [X] T033 [US1] Enforce the ⌘-or-⌃ requirement and conflict detection in `crates/kestrel-platform/src/hotkey.rs`, citing data-model.md `HotkeyBinding.modifiers`; a registration that loses to the system or another app surfaces the specific failed binding rather than failing silently
- [X] T034 [US1] Implement toggle-on-repeat-press in `crates/kestrel-platform/src/hotkey.rs` — pressing the hotkey while the panel is open closes it (spec edge case)
- [X] T035 [P] [US1] Implement application-bundle discovery in `crates/kestrel-platform/src/apps.rs` scanning `/Applications`, `/Applications/Utilities`, `/System/Applications`(+`/Utilities`), `/System/Library/CoreServices`, `~/Applications` and `/System/Cryptexes/App/…` per research.md D-09
- [X] T036 [US1] Read bundle names from `Info.plist` via `NSBundle` with localized names from `NSFileManager.displayNameAtPath` in `crates/kestrel-platform/src/apps.rs`
- [X] T037 [US1] Implement FSEvents watching via `notify` in `crates/kestrel-platform/src/apps.rs`, debounced because installers write bundles incrementally, so installs/moves/deletes are reflected without a restart (FR-012)
- [X] T038 [P] [US1] Implement icon loading and disk caching via `NSWorkspace.iconForFile` in `crates/kestrel-platform/src/apps.rs`
- [X] T039 [P] [US1] Implement application launching via `NSWorkspace.openApplicationAtURL` in `crates/kestrel-platform/src/apps.rs`

### Core logic

- [X] T040 [US1] Implement the `nucleo-matcher` wrapper in `crates/kestrel-core/src/matcher.rs` running synchronously over the whole corpus per keystroke, using the matcher directly rather than the threaded `nucleo` wrapper (research.md D-10)
- [X] T041 [US1] Implement tier classification in `crates/kestrel-core/src/matcher.rs` assigning `MatchTier` before any score comparison, so a heavily-used weak match can never displace an exact match
- [X] T042 [US1] Implement the frecency score in `crates/kestrel-core/src/ranking.rs` using lazy exponential decay with a 7-day half-life per research.md D-11, citing data-model.md `UsageRecord.score` and `UsageRecord.last_used_at`
- [X] T043 [US1] Implement the per-query override lookup in `crates/kestrel-core/src/ranking.rs`, citing data-model.md `UsageRecord.query` — the `''` row is global frecency and a non-empty row pins the learned result for that exact query
- [X] T044 [US1] Implement final ordering in `crates/kestrel-core/src/ranking.rs`: tier, then final score descending, then title ascending as a stable tie-break
- [X] T045 [US1] Guarantee the displayed list always corresponds to the final query in `crates/kestrel-app/src/bus.rs` — a fast typist must never see results for a stale prefix (spec edge case)

### Storage

- [X] T046 [P] [US1] Implement the `usage` table in `crates/kestrel-store/src/usage.rs` citing data-model.md `UsageRecord.item_id`, `UsageRecord.query`, `UsageRecord.score` and `UsageRecord.last_used_at`, with primary key `(item_id, query)` and an index on `query`
- [X] T047 [US1] Implement the two-record write on selection in `crates/kestrel-store/src/usage.rs` — one global row and one per-query row — plus pruning of rows below the score floor inside the same transaction, so the table is bounded without a scheduled job
- [X] T048 [P] [US1] Implement the `aliases` table in `crates/kestrel-store/src/aliases.rs` citing data-model.md `Alias.alias` (case-folded, non-empty, no surrounding whitespace, unique) and `Alias.item_id`
- [X] T049 [US1] Wire an alias hit to force `MatchTier::Alias` in `crates/kestrel-core/src/ranking.rs` (FR-011)

### Preferences and integration

- [X] T050 [P] [US1] Implement folder and application exclusion filtering in `crates/kestrel-core/src/corpus.rs` (FR-014)
- [X] T051 [P] [US1] Implement the clear-query-on-summon preference in `crates/kestrel-ui/src/panel.rs`, defaulting to clear (FR-005)
- [X] T052 [US1] Wire hotkey → panel → query → matcher → ranker → table in `crates/kestrel-app/src/main.rs`
- [X] T053 [US1] Add a latency assertion test in `crates/kestrel-bench/benches/interaction.rs` failing the build if SC-001 or SC-002 regress, making Principle II's "a regression is a defect" enforceable rather than aspirational

**Checkpoint**: US1 is independently usable. This is the MVP — it replaces the owner's launcher for the single most frequent daily action, with no permissions granted.

---

## Phase 4: User Story 2 — Inline Calculation (Priority: P2)

**Goal**: Typing an expression shows the answer live; Return copies it.

**Independent test**: Summon, type an arithmetic expression, see the result as the top result before pressing anything, press Return, and find the result on the clipboard.

- [X] T054 [P] [US2] Implement the expression tokenizer and parser in `crates/kestrel-core/src/calc.rs` supporting the four operations, parentheses, exponentiation and percentages (FR-016)
- [X] T055 [US2] Implement evaluation with locale-aware decimal separator handling in `crates/kestrel-core/src/calc.rs` — a comma decimal separator must not be ambiguous against argument separators (spec edge case)
- [X] T056 [P] [US2] Implement unit conversion for length, mass, temperature, data size and duration in `crates/kestrel-core/src/units.rs` (FR-017)
- [X] T057 [US2] Implement readable formatting for very large, very small and non-finite results in `crates/kestrel-core/src/calc.rs` (FR-019, spec edge case)
- [X] T058 [US2] Implement silent fallback to search results on an incomplete or invalid expression in `crates/kestrel-core/src/calc.rs` — never an incorrect result, never an error dialog interrupting typing (FR-019)
- [X] T059 [P] [US2] Implement current-clipboard write in `crates/kestrel-platform/src/clipboard.rs` — the current item only, no polling and no history (FR-018)
- [X] T060 [US2] Wire the calculation result as the top result with Return copying the plain value in `crates/kestrel-app/src/main.rs`
- [X] T061 [P] [US2] Add unit tests for `crates/kestrel-core/src/calc.rs` and `units.rs` in `crates/kestrel-core/tests/calc.rs` covering precedence, malformed input, locale separators and extreme values — pure logic with no platform dependency, so a test is cheaper than a manual check

**Checkpoint**: US1 and US2 both work independently. Still zero permissions required.

---

## Phase 5: User Story 3 — Snippets and Text Expansion (Priority: P3)

**Goal**: Store reusable text; insert it from the launcher, or expand it in place by keyword.

**Independent test**: Create a snippet with a keyword, type that keyword in an editor and see it replaced; separately find the same snippet by name in the launcher and see it inserted.

**Note**: This is now the first story needing durable storage, so it carries the snippet schema. The story is split deliberately — launcher insertion is reliable, keyword expansion is not (research.md D-06).

### Storage and model

- [X] T062 [US3] Implement the `snippets` table in `crates/kestrel-store/src/snippets.rs` citing data-model.md `Snippet.id`, `Snippet.name` (non-empty), `Snippet.body`, `Snippet.keyword` (unique where non-NULL) and `Snippet.group_label`
- [X] T063 [US3] Implement keyword validation in `crates/kestrel-store/src/snippets.rs` citing data-model.md `Snippet.keyword` — this task narrows the canonical rule only by rejecting at save time with the conflict named *before* the unique index fires, so the message is useful (FR-031)
- [X] T064 [P] [US3] Implement CRUD plus duplicate for snippets in `crates/kestrel-store/src/snippets.rs` (FR-027)
- [X] T065 [US3] Add the crash-durability test in `crates/kestrel-store/tests/durability.rs` — kill mid-write, restart, assert at most the in-flight record lost (SC-018)
- [X] T066 [US3] Implement corrupted-store recovery in `crates/kestrel-store/src/db.rs` — start on an empty recoverable state reporting what was lost, never refuse to launch (spec edge case)

### Placeholders and insertion

- [X] T067 [P] [US3] Implement placeholder resolution for `{date}`, `{time}`, `{clipboard}` and `{cursor}` in `crates/kestrel-core/src/snippets.rs` (FR-030)
- [X] T068 [US3] Treat an unrecognized placeholder as literal text in `crates/kestrel-core/src/snippets.rs` — a snippet containing `{foo}` probably means `{foo}`
- [X] T069 [P] [US3] Implement current-clipboard read in `crates/kestrel-platform/src/clipboard.rs` for the `{clipboard}` placeholder — the current item only, no history
- [X] T070 [US3] Implement text insertion via `CGEventKeyboardSetUnicodeString` chunked to ≤20 UTF-16 units in `crates/kestrel-platform/src/insertion.rs` per research.md D-06; requires Accessibility
- [X] T071 [US3] Implement the long-body fallback in `crates/kestrel-platform/src/insertion.rs` — save pasteboard, write, ⌘V, restore after 100-300 ms, marking the temporary item `org.nspasteboard.TransientType` so other clipboard managers the owner runs do not record it
- [X] T072 [US3] Implement final caret placement from the `{cursor}` marker in `crates/kestrel-platform/src/insertion.rs`
- [X] T073 [US3] Surface snippets as `SearchableItem`s and wire launcher insertion in `crates/kestrel-app/src/main.rs` (FR-028)

### Keyword expansion — the unreliable half, built last

- [X] T074 [US3] Implement the listen-only `CGEventTap` in `crates/kestrel-platform/src/insertion.rs` requiring Input Monitoring, deriving characters with `CGEventKeyboardGetUnicodeString` so keyboard layout is respected
- [X] T075 [US3] Implement the rolling typed-character buffer in `crates/kestrel-platform/src/insertion.rs`, reset on mouse click, arrow keys, focus change, application change and ⌘-shortcuts
- [X] T076 [US3] Implement backspace-and-replace on keyword match in `crates/kestrel-platform/src/insertion.rs` (FR-029)
- [X] T077 [US3] Detect Secure Event Input with `IsSecureEventInputEnabled()` in `crates/kestrel-platform/src/insertion.rs` and degrade **visibly** — a password field must never expand, and the failure must not be silent
- [X] T078 [US3] Handle `kCGEventTapDisabledByTimeout` by re-enabling the tap in `crates/kestrel-platform/src/insertion.rs`; the system disables slow taps
- [X] T079 [US3] Implement the global expansion disable and per-application exclusion list in `crates/kestrel-store/src/preferences.rs` (FR-032), **shipping the list pre-populated** with applications that implement their own text input, so a user who never opens preferences is never exposed to mis-typed text by default
- [X] T080 [US3] Implement detection of whether the focused field uses the system's standard text input in `crates/kestrel-platform/src/insertion.rs`, and skip expansion when it does not (FR-029); this is what makes the narrowed guarantee enforceable rather than advisory
- [X] T080a [US3] **SPIKE S-04 (reduced)**: run expansion against a system-standard text field, a terminal, a password field and a **Vietnamese Telex input session**; record results in `specs/001-kestrel-launcher/research.md` under R-04. Applications outside the FR-029 guarantee are no longer in scope for this spike
  - **Half measured 2026-12-22, half still owed.** Accessibility and Input Monitoring are both
    granted on this machine, so nothing is blocked on permissions.
    - *Secure field*: settled. A real `NSSecureTextField` raises secure input and a plain field
      does not, so `insertion::secure_input_active()` agrees with AppKit.
    - *Terminal*: settled. `cargo run --release -p kestrel-bench --bin probe_field_kind` run from
      a shell reports `Role("AXScrollArea")` → `NonStandard` → declined, which is FR-029 working.
    - *Standard field*: settled 2026-12-23 by the owner typing `@@` in a real application, after
      moving the tap off HIDEventTap where no keystroke could decode.
    - *Telex session*: settled 2026-12-23 by the owner, who ran expansion with the Vietnamese
      Telex input method active and reported it behaving as the table requires. This was the
      point that needed a person: macOS does not vend a process its own accessibility tree, so
      no probe can focus a second application and type into it.
    - *An application with its own text input*: settled in the same run. The owner typed `cc` in
      opencode and it did **not** expand, which is FR-029 declining rather than attempting —
      the outcome the table asks for, not a failure.
  - **S-04 is closed.** All five rows of quickstart 3d are measured.
- [X] T081 [US4] Implement `AXUIElement` access in `crates/kestrel-platform/src/windows.rs` — frontmost PID from `NSWorkspace.frontmostApplication`, then `AXUIElementCreateApplication` and `kAXFocusedWindowAttribute` per research.md D-04
- [X] T082 [US4] Implement the single AX↔Cocoa coordinate conversion function in `crates/kestrel-platform/src/windows.rs`; AX is top-left-origin global and Cocoa is bottom-left, and scattering this conversion guarantees sign bugs
- [X] T083 [US4] Implement position and size read/write via `AXValueCreate` in `crates/kestrel-platform/src/windows.rs`
- [X] T084 [US4] Implement settability detection with `AXUIElementIsAttributeSettable` **and read-back after write** in `crates/kestrel-platform/src/windows.rs` — many applications clamp to a minimum or snap to a grid, and FR-038 requires reporting that rather than claiming success
- [X] T085 [P] [US4] Implement layout geometry for halves, quarters, thirds, two-thirds, maximize, center and reasonable-size in `crates/kestrel-core/src/layouts.rs`, computed against the display's visible frame excluding menu bar and Dock (FR-033, FR-034)
- [X] T086 [US4] Implement next-display movement in `crates/kestrel-platform/src/windows.rs` applying **position → size → position** again, because a resize can push the window off the destination display (FR-035)
- [X] T087 [US4] Implement pre-layout frame capture and restore in `crates/kestrel-core/src/layouts.rs` citing data-model.md's WindowLayout transient state — the frame is captured before the **first** layout command, not before each one, so restore is not a one-step undo (FR-036)
- [X] T088 [US4] Implement per-layout hotkey binding in `crates/kestrel-platform/src/hotkey.rs` citing data-model.md `HotkeyBinding.action` for the `layout:<name>` form (FR-037)
- [X] T089 [US4] Implement the Accessibility permission prompt and polled grant detection in `crates/kestrel-platform/src/permissions.rs` using `AXIsProcessTrustedWithOptions`; macOS sends no notification when trust is granted
- [X] T090 [US4] Handle `kAXErrorCannotComplete` and full-screen windows in `crates/kestrel-platform/src/windows.rs`, reporting non-intrusively and modifying **no other window** as a side effect (FR-038)
- [X] T091 [US4] Handle display connect/disconnect/rearrange in `crates/kestrel-platform/src/windows.rs` by using the current configuration on the next command (spec edge case)
- [X] T092 [US4] Add the layout-accuracy harness in `crates/kestrel-bench/src/bin/layout_accuracy.rs` asserting within-1-point placement across the owner's 20 most-used applications (SC-011)
  - **Harness added**: `cargo run -p kestrel-bench --bin layout_accuracy`. It moves real
    windows and puts them back, so run it when the applications you care about are open.

**Checkpoint**: US1-US4 independently usable.

---

## Phase 7: User Story 5 — System Commands and Quicklinks (Priority: P5)

**Goal**: Run common system actions and parameterized destinations by name. Completes v1.

**Independent test**: Toggle appearance mode from the launcher and see the system change; create a Quicklink with a placeholder, invoke it with an argument, and see the correct destination open.

- [X] T093 [P] [US5] Implement system commands in `crates/kestrel-platform/src/system.rs` — sleep, lock screen, empty trash, toggle appearance, toggle hidden files, eject volumes, restart, shut down, quit all applications (FR-039)
- [X] T094 [US5] Implement the confirmation gate for destructive commands in `crates/kestrel-ui/src/confirm.rs` — empty trash, restart, shut down and quit-all require explicit confirmation (FR-040)
- [X] T095 [US5] Report missing permissions by name for commands that need them in `crates/kestrel-platform/src/system.rs`, never failing silently (FR-058)
- [X] T096 [P] [US5] Implement the `quicklinks` table in `crates/kestrel-store/src/quicklinks.rs` citing data-model.md `Quicklink.id`, `Quicklink.name` (non-empty), `Quicklink.destination` (absolute path or URL with scheme, at most one `{query}`) and `Quicklink.opens_with`
- [X] T097 [US5] Implement destination-type-driven argument substitution in `crates/kestrel-core/src/quicklinks.rs` — percent-encode for web destinations, insert literally for file paths, decided from the parsed destination type and never guessed (FR-042)
- [X] T098 [US5] Implement the argument-entry state for placeholder Quicklinks and immediate run for those without in `crates/kestrel-ui/src/panel.rs` (FR-044)
- [X] T099 [P] [US5] Surface system commands and Quicklinks as `SearchableItem`s in `crates/kestrel-core/src/corpus.rs`
- [ ] ~~T100~~ **Removed 2026-12-22** with FR-057. Export and import of snippets and Quicklinks is out of scope; the owner reconfigures from scratch on a new machine. `crates/kestrel-store/src/portability.rs` is not created.

**Checkpoint**: **v1 scope complete.** US1-US5 all independently usable. Begin the 14-day trial (SC-013).

---

## Phase 8: User Story 6 — Extensions (Priority: P6, post-v1)

**Goal**: Third-party commands in any language, isolated so they cannot take down the launcher.

**Independent test**: Install a sample extension from a folder, run its command, see results; then install one that deliberately hangs and confirm the launcher stays responsive.

### Manifest

- [X] T101 [P] [US6] Implement manifest serde types with `#[serde(deny_unknown_fields)]` in `crates/kestrel-ext/src/manifest.rs` per contracts/extension-manifest.md
- [X] T102 [US6] Implement `validate()` in `crates/kestrel-ext/src/manifest.rs` covering all 11 checks in contracts/extension-manifest.md §4, reporting **the specific offending field** rather than "invalid manifest" (FR-050)
- [X] T103 [US6] Reject path traversal outside the extension root for `executable` and `icon` in `crates/kestrel-ext/src/manifest.rs`
- [X] T104 [P] [US6] Generate the JSON Schema with `schemars` in `crates/kestrel-ext/src/schema.rs` and emit it to `contracts/kestrel-extension.schema.json`

### Protocol

- [X] T105 [US6] Implement NDJSON framing with `LinesCodec::new_with_max_length(4 MiB)` in `crates/kestrel-ext/src/protocol.rs` per contracts/extension-protocol.md §2
- [X] T106 [US6] Implement JSON-RPC 2.0 envelope types in `crates/kestrel-ext/src/protocol.rs` — request, response, error, notification
- [X] T107 [US6] Log-and-skip unparseable stdout lines in `crates/kestrel-ext/src/protocol.rs` rather than killing the extension; this is the forgiving choice for authors, per contracts/extension-protocol.md §1
- [X] T108 [US6] Implement the `initialize` handshake with `protocol_version` negotiation in `crates/kestrel-ext/src/protocol.rs`, refusing unsupported versions by naming the supported range (FR-052b)
- [X] T109 [P] [US6] Implement `command.run`, `action.run`, `items.partial`, `$/cancel` and `shutdown` in `crates/kestrel-ext/src/protocol.rs`
- [X] T110 [US6] Enforce the 200-item result cap and per-response unique IDs in `crates/kestrel-ext/src/protocol.rs`

### Supervision

- [X] T111 [US6] Implement child spawn into its own process group via `process_group(0)` in `crates/kestrel-ext/src/supervisor.rs` per research.md D-15
- [X] T112 [US6] Drain stdout **and** stderr concurrently from the moment of spawn in `crates/kestrel-ext/src/supervisor.rs`; draining one pipe only deadlocks the child at ~64 KiB
- [X] T113 [US6] Implement the bounded 64 KiB stderr ring buffer in `crates/kestrel-ext/src/supervisor.rs` so a log flood cannot exhaust host memory
- [X] T114 [US6] Implement per-request `tokio::time::timeout` and SIGTERM → 500 ms → SIGKILL escalation to the **process group** in `crates/kestrel-ext/src/supervisor.rs`
- [X] T115 [US6] Always await `child.wait()` and set `kill_on_drop(true)` in `crates/kestrel-ext/src/supervisor.rs` to prevent zombies
- [X] T116 [US6] Implement the five-way exit classification in `crates/kestrel-ext/src/supervisor.rs` — clean, error, crash, hung, protocol death — each reported distinctly per contracts/extension-protocol.md §7
- [X] T117 [US6] Implement per-extension and global concurrency semaphores in `crates/kestrel-ext/src/supervisor.rs`, keeping the UI thread off any extension await (Principle II)

### Limits

- [X] T118 [US6] Set `RLIMIT_CPU`, `RLIMIT_NOFILE` and `RLIMIT_CORE` in `pre_exec` in `crates/kestrel-ext/src/limits.rs`, calling only async-signal-safe functions there — no allocation and no locks, because the child forked from a multithreaded runtime
- [X] T119 [US6] Implement the `ri_phys_footprint` memory watchdog sampling every 250-500 ms in `crates/kestrel-ext/src/limits.rs`; this is **detection and termination, not a hard limit** (plan Complexity Tracking C-01)

### Install and preferences

- [X] T120 [P] [US6] Implement the `extensions` table in `crates/kestrel-store/src/extensions.rs` citing data-model.md `Extension.id` (reverse-DNS, unique), `Extension.schema_version`, `Extension.enabled` and `Extension.last_error`
- [X] T121 [US6] Implement the `extension_preferences` table in `crates/kestrel-store/src/extensions.rs` citing data-model.md `ExtensionPreference.value` — the column stays NULL for secret preferences, making the correct behaviour structural rather than a convention
- [X] T122 [US6] Implement Keychain storage via `security-framework` under `com.kestrel.ext.<id>` in `crates/kestrel-platform/src/keychain.rs` (FR-049)
- [X] T123 [US6] Implement install with explicit user confirmation in `crates/kestrel-ui/src/extension_install.rs`, showing identity, commands, preferences **and the standing fact that an extension runs with full user privileges** — this confirmation is the only security boundary (research.md D-17)
- [X] T124 [US6] Implement update semantics in `crates/kestrel-store/src/extensions.rs` — preferences survive by `id`, removed preferences have their values and Keychain items deleted, and a type-changed preference is reset rather than reinterpreted
- [X] T125 [US6] Implement complete uninstall in `crates/kestrel-store/src/extensions.rs` removing the row, preferences, Keychain items and `data_dir` (FR-051)
- [X] T126 [US6] Implement required-preference prompting on first run in `crates/kestrel-ui/src/extension_install.rs` (FR-048)
- [X] T127 [US6] Surface extension commands as `SearchableItem`s with extension attribution in `crates/kestrel-core/src/corpus.rs`; identically-named commands from different extensions stay distinct via `ItemId::Extension` (FR-045, spec edge case)

### Reference extensions and conformance

- [X] T128 [P] [US6] Write the bash reference extension in `examples/extensions/hello-bash/`
- [X] T129 [P] [US6] Write the Python reference extension in `examples/extensions/hello-python/`
- [X] T130 [P] [US6] Write the Rust reference extension in `examples/extensions/hello-rust/`
- [X] T131 [US6] Write the conformance harness in `tests/conformance/extension.rs` exercising crash, hang, memory flood, stdout garbage, oversized frame, forked grandchild and abrupt stdin close; every case must leave the launcher responsive (FR-046, FR-047)
- [X] T132 [US6] Add tests in `tests/conformance/limitations.rs` asserting the **documented limitations behave as documented** — a `setsid()` child survives the group kill, and a memory flood is killed within roughly one sampling interval rather than prevented; a suite that skipped these would let the project believe it has guarantees it does not have

**Checkpoint**: US6 complete. All six stories independently usable.

---

## Phase 9: Polish & Cross-Cutting Concerns

- [X] T133 [P] Implement the preferences window in `crates/kestrel-ui/src/preferences.rs` covering every key in FR-053
  - **Reopened and closed 2026-12-22.** Six of FR-053's seven areas were already real:
    global hotkey and per-layout hotkeys (`HotkeyAction::{Summon, Layout(..)}`), appearance,
    result limits, snippet expansion, and excluded applications and folders. The seventh was
    an `extensions_placeholder()` whose text said the feature would appear "once extension
    support ships" — which it had, earlier the same day, in US6.
  - The tab now lists installed extensions with version and state, says when one has failed,
    enables or disables the selected one, and removes one. Three things had to be built for
    that: `Store::set_extension_enabled`, because the `enabled` column had existed since the
    table was created with nothing able to write it; `keychain::remove_all`, because uninstall
    promises nothing is left behind and `security-framework` cannot express "delete every item
    for this service"; and `StoreError::KeychainCleanup`, because that failure had no variant.
  - **A justification that turned out to be wrong, recorded because it nearly stopped the
    work.** Removal was first left out on the grounds that `uninstall_extension` needs
    `&mut Store` while the window holds `Rc<Store>`, so offering it would mean changing the
    sharing model across every section. `Transaction::new_unchecked` takes `&self` and an
    explicit behaviour, so the two methods became `&self` with no change to how the store is
    shared. What is given up is the compile-time guarantee against nested transactions, which
    is why `DeleteKeychainItems` now documents that it must not call back into the store.
  - Confirmation is a second, separate button rather than a second press of the first. Return
    repeats when held, and `confirm.rs` exists because a destructive action reachable by
    pressing one control twice is reachable by accident.
- [X] T134 [P] Implement start-at-login in `crates/kestrel-platform/src/login_item.rs` (FR-059)
  - **Written but unreachable until 2026-12-22.** `login_item::register`/`unregister` were
    implemented and marked done, and nothing in the application ever called them: the
    preferences window had no control, so FR-059's "when the user enables that option" had no
    option to enable. Same shape as the Extensions placeholder — code present, owner unable to
    reach it. A checkbox now sits in the General tab, in the key view chain, and reports what
    macOS says back rather than what was asked for.
- [X] T135 [P] Implement file search via the `MDQuery` C API in `crates/kestrel-platform/src/spotlight.rs` as a distinct explicitly-invoked mode, so file results never crowd out applications and commands in the default query (FR-013)
- [X] T136 Escape user input inside `MDQuery` query strings and cancel stale queries with `MDQueryStop` on each keystroke in `crates/kestrel-platform/src/spotlight.rs`
- [X] T137 Design the Spotlight-disabled empty state in `crates/kestrel-ui/src/result_list.rs`; the index can be disabled per volume, so this must be designed rather than assumed away (research.md D-07)
- [X] T138 Implement single-instance enforcement in `crates/kestrel-app/src/main.rs` — a second launch surfaces the first and exits rather than competing for the hotkey and the database (spec edge case)
- [X] T139 Verify the hotkey survives sleep/wake cycles in `crates/kestrel-app/src/main.rs` (spec edge case)
  - **Harness added 2026-12-22**: `cargo run --release -p kestrel-bench --bin probe_hotkey`.
    It registers the real binding and timestamps every press. Press the key, sleep the machine,
    wake it, press again. A press recorded after the wake is the evidence; presses before the
    first sleep only show the binding works at all.
  - **Provisionally closed by the owner 2026-12-23**: "I will file a bug if it happens." The
    hotkey has survived every sleep this machine has taken since install without a relaunch.
  - What that is worth: absence of a report across ordinary use, not a directed test. A wake
    that silently drops the Carbon registration would look exactly like not having pressed the
    hotkey yet, so the first symptom will be the owner reaching for it and getting nothing.
    That is the bug report this closure is betting on, and it is a reasonable bet.
- [X] T140 [P] Implement user-consented update checking in `crates/kestrel-app/src/update.rs` with no auto-update path that bypasses consent (FR-060)
- [X] T141 Add the no-network gate test in `tests/integration/no_network.rs` asserting zero outbound connections from the launcher process across a full feature exercise (SC-016, Principle I)
- [X] T142 Add the idle-footprint test in `crates/kestrel-bench/src/bin/idle.rs` asserting SC-005 (<1% of one core over 10 minutes) and SC-006 (<150 MB resident)
  - **Measured 2026-12-22 over the full interval**: SC-005 CPU 0.545% of one core over 600 s
    (budget 1%), SC-006 memory 18.6 MB (budget 150 MB). Both PASS. The corpus line still fails
    at 9/100 native commands; see D-21 for why that is recorded rather than padded.
- [X] T143 Walk every shipped capability by keyboard alone with the trackpad unavailable per quickstart.md Scenario 7c, and fix any mouse-only path (Principle III, FR-007)
  - **Audited three times; the first two were wrong the same way.** Attempt one grepped
    `crates/kestrel-ui/src/*.rs`, a glob that never descends into `src/preferences/`, and
    concluded there were no buttons. Attempt two grepped `crates/kestrel-ui/src/preferences/`,
    a directory that excludes the file `src/preferences.rs`, and concluded keyboard
    reachability was unwired. Both searched a path that excluded where the code lives.
  - **What is actually there.** `preferences.rs` has `chain_key_views()`, which wires
    `setNextKeyView` into a cycle per section (four call sites), `setInitialFirstResponder` on
    each tab item and on the window, and a `cancelOperation:` override so Escape closes it.
    Its module doc cites Principle III directly. The panel, result list, confirmation gate and
    extension install flow are key-command driven with no mouse handler. So nothing is known
    to be mouse-only, and the keyboard path is built deliberately rather than by accident.
  - **Still owed**: the walk itself, with the trackpad disabled. Code reading has now been
    wrong twice here; a person pressing Tab is what settles it.
  - **Closed by the owner 2026-12-23**: "I do not use a mouse." Every capability exercised
    during this project's manual runs — summon, search, launch, preferences, snippets, the
    confirmation gate, file search — was reached by keyboard, because there was no other way
    the owner was ever going to reach it.
  - Stronger than the directed walk this task asked for in one way and weaker in another: it
    covers real use over days rather than one session, and it covers only the paths the owner
    actually travels. A keyboard trap in a corner they never visit would still be there.
  - Worth keeping with the task: code reading was wrong about this **twice**. The first audit
    grepped `src/*.rs` and missed `src/preferences/`; the second grepped `src/preferences/` and
    missed the file `src/preferences.rs`. A person pressing Tab settled it.
- [ ] T144 Verify zero-permission usefulness on a clean account per quickstart.md Scenario 7d — summon, search, launch and calculate must all work, and every other feature must be clearly marked unavailable with a route to enable it (Principle V)
  - **Declined by the owner 2026-12-23**: "this machine is just me, skip it". Recorded rather
    than quietly dropped, because the cost is real and belongs in the open.
  - **What stays unmeasured.** Principle V's claim — that Kestrel is useful on a machine where
    nothing has been granted — is now argued from construction rather than observed: summon,
    search, launch and calculate touch no TCC permission, and `probe_expansion` reports each
    permission's state and what it gates. The same account also forecloses quickstart 1a (no
    permission prompt on first summon, which is what proves D-03's Carbon hotkey) and 4a (the
    refusal text shown before Accessibility is granted). All three needed an account that had
    granted nothing, and this one has granted everything.
  - Reopen by creating a macOS account and running 1a, 4a and 7d in one session, in that order.
- [X] T145 Run `./scripts/check.sh` clean in a single run with no suppressed warnings and no `#[ignore]` added to go green (Principle II quality gates)
- [ ] T146 Run the full [quickstart.md](./quickstart.md) scenario suite and record results
  - **Ran 2026-12-23, everything that does not need a person at the keyboard:**
    - 4b layout accuracy — measured. 21/35 placements honoured. SC-011 fails as written and
      cannot pass; three applications report `AXSize` settable and clamp anyway. See D-26.
    - 4e multi-display — PASS, including the second display at negative y.
    - 6a/6b extensions — PASS. All three reference extensions run and answer.
    - 6d isolation conformance harness — PASS (3 + 1).
    - 6f secrets never land on disk — PASS, the sweep stays inside its own service.
    - 7a Principle I — PASS twice. No `URLSession`, `reqwest`, `TcpStream`, `WKWebView` or
      `UdpSocket` anywhere in the sources, and at runtime `lsof -i -a -p <pid>` against the
      installed app with no extensions installed printed nothing, which is the condition
      quickstart 7a names.
    - 7b budgets — PASS, `budgets.sh` exits 0.
    - 7e build hygiene — PASS. `check.sh` exits 0, 254 tests, no `#[allow]`, no `#[ignore]`.
    - Previously measured and still standing: 1g panel latency p95 0.73ms, 1h idle 0.545% of one
      core over 600s, SC-006 peak 18.6 MB.
  - **Second manual run, 2026-12-23.** Passed: 1d (with two results in the same tier), 1f, 2,
    3a, 4d, 6e. Insertion is now also measured without a person: `verify_insertion` drives
    TextEdit through AppleScript, types forty numbered groups, reads the document back and
    compares exactly — three runs clean, plus Vietnamese and an emoji on the chunk boundary.
    It is not a vacuous check: run against the debug binary, which has no Accessibility grant,
    it reports zero units landed and names every missing group.
  - **Owner's first manual run, 2026-12-23.** Passed as specified: 1b launch, 1c escape restores
    focus, 1e empty state, 3c keyword collision, 4c restore returns to the frame before the
    *first* layout. 3d passed in full and closed S-04 (see T080a).
  - **Three defects this run found, all fixed the same day:** a snippet or Quicklink created
    while Kestrel ran never reached search (3a); `15 mins` converted nothing while `300 s`
    worked (2); the confirmation gate never drew Confirm and never redrew, so it looked like it
    ignored the arrow keys (Scenario 5 step 2). Awaiting the owner's retest on the fixed build:
    **2, 3a, 3b, 4d, 5**.
  - **1d was not a defect.** The run chose a scattered-substring match and expected it to
    outrank an initials match. Spec P1 scenario 5 promises the learned item outranks
    *equally-matching* alternatives and `rank()` sorts by tier before score, so this was the
    quickstart asking for something never promised. Wording corrected; awaiting a retest with
    two results in the same tier.
  - **Still owed by the owner**: 1d retest, 1f, 6c, 6e, and the retests listed above.
  - **Cannot be run on this machine**: 1a and 4a, for the reason recorded under T144.
  - Scenario 3e (crash durability) is already covered by automated tests —
    `committed_snippets_survive_kill_during_next_write` and
    `corrupted_file_is_preserved_and_replaced_*`. Do NOT run 3e's shell commands by hand: they
    append garbage to the real database. The rest of the suite needs a GUI session.
- [ ] T147 Begin the 14-day trial per quickstart.md "The 14-day trial" (SC-013), logging every fallback to the previous launcher in specs/001-kestrel-launcher/trial-log.md — a fallback is the most valuable bug report this project can produce
  - **Begun 2026-12-22.** Kestrel is signed, installed at /Applications, permissions granted,
    and Control-Space summoned it on first launch. The log lives in `trial-log.md`; it is done
    on 2027-01-05 when the verdict is written, not before.
  - Fourteen days of real use. Starts when the owner decides to, not when the code is ready.

---

## Dependencies & Execution Order

### Phase dependencies

```text
Phase 1 (Setup + Spikes)  ──> Phase 2 (Foundational)  ──> Phase 3 (US1) ──┐
                                                                           ├──> Phase 9 (Polish)
Phase 3 (US1) ──> Phase 4 (US2) ──> Phase 5 (US3) ──> Phase 6 (US4) ──> Phase 7 (US5) ──> Phase 8 (US6)
```

**T006 is a hard gate.** If S-01 fails its budget, every task after it is suspect because the UI
layer changes.

### Story dependencies

| Story | Depends on | Why |
| --- | --- | --- |
| US1 | Phase 2 | Needs the corpus model, store and platform traits |
| US2 | US1 | Needs the panel and result list; adds no new dependency or permission |
| US3 | US1, T016-T018 | Needs the panel and the SQLite foundation |
| US4 | US1 | Needs command dispatch; otherwise independent of US2/US3 |
| US5 | US1 | Needs command dispatch; otherwise independent |
| US6 | US1, Phase 2 | Needs the corpus and store; post-v1 |

US2, US4 and US5 are mutually independent once US1 lands — they can be built in any order or in
parallel by separate sessions.

### Parallel opportunities

**Phase 1**: T002, T003 together; T007 and T008 together once T001 lands.
**Phase 2**: T014, T015 together; T018, T020, T023 together.
**Phase 3**: T026, T032, T035, T038, T039 all touch different files; T046, T048, T050, T051 likewise.
**Phase 4**: T054, T056, T059, T061 together.
**Phase 5**: T064, T067, T069 together.
**Phase 6**: T085 is independent of the AX work in T081-T084.
**Phase 7**: T093, T096, T099, T100 together.
**Phase 8**: T101, T104, T109, T120 together; the three reference extensions T128-T130 together.
**Phase 9**: T133, T134, T135, T140 together.

---

## Implementation Strategy

### MVP

**Phase 1 + Phase 2 + Phase 3 (US1).** T001-T053. That is a working launcher: hotkey, panel, fuzzy
search over installed applications, learned ranking, Return to launch — usable with **zero
permissions granted**, which is what makes it genuinely shippable rather than a demo.

Stop there and use it for a few days before building more. If US1 does not feel right, nothing
built on top of it will.

### Incremental delivery

Each story checkpoint is a usable product. In priority order: US1 (launch) → US2 (calculate) →
US3 (snippets) → US4 (windows) → US5 (system commands). Each adds capability without destabilizing
what came before, and each can be abandoned mid-list without wasting the ones before it.

### What to resist

Principle VII exists because the likeliest failure of this project is building a platform for an
audience of one. Three specific temptations, each already decided against in the design:

- Do not build an extension store. Local-folder install is the v1 answer (US6 is post-v1 anyway).
- Do not add FTS5. Its only candidate consumer was clipboard history, which is out of scope.
- Do not add a feature because a comparable tool has it. **Clipboard history was cut for exactly
  this reason** — the owner does not use it — and that cut removed an entire story, a spike, the
  highest-severity risk in the project, a database table, a blob store and a garbage collector.

### Task count

| Phase | Tasks | Story |
| --- | --- | --- |
| 1 — Setup & spikes | T001-T012 (12) | — |
| 2 — Foundational | T013-T023 (11) | — |
| 3 — Summon and launch | T024-T053 (30) | **US1** |
| 4 — Calculation | T054-T061 (8) | **US2** |
| 5 — Snippets | T062-T080 (19) | **US3** |
| 6 — Window management | T081-T092 (12) | **US4** |
| 7 — System commands and Quicklinks | T093-T100 (8) | **US5** |
| 8 — Extensions | T101-T132 (32) | **US6** |
| 9 — Polish | T133-T147 (15) | — |
| **Total** | **147** | |

v1 scope (Phases 1-7 plus Phase 9) is **115 tasks**. Extensions add 32 more, post-v1.
