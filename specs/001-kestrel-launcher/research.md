# Phase 0 Research: Kestrel

**Feature**: [spec.md](./spec.md) | **Plan**: [plan.md](./plan.md) | **Date**: 2026-12-22

All crate versions and publish dates were read from the crates.io API on 2026-12-22. Publish
dates are not commit dates; where ongoing maintenance matters, the decision says so.

Items marked **(verify)** are platform behaviours that are well established but were not
re-tested against the current macOS release in this research pass. Each one has a spike task
in [plan.md](./plan.md). They are recorded as open risks, not as settled facts.

---

## D-01: Implementation language

**Decision**: Rust, single language, no Swift.

**Rationale**: The owner directed it. More usefully, nothing in the research turned up a
capability with no Rust path — every macOS API Kestrel needs is reachable through the `objc2`
family or a small `extern "C"` block. The performance budgets (SC-001..SC-007) rule out a
garbage-collected or interpreted runtime for the interaction path, and a single toolchain keeps
the build to `cargo` with no Xcode project.

**Alternatives considered**: Swift throughout — the path of least resistance for AppKit, rejected
because the owner asked for Rust and because the budgets do not require it. A Swift shell over a
Rust core is covered separately in D-02.

---

## D-02: UI layer

**Decision**: Pure Rust against AppKit through `objc2` 0.6.5 and `objc2-app-kit` 0.3.2. A real
`NSPanel` (borderless, non-activating) with an `NSVisualEffectView` background, an `NSTextField`
for the query and an `NSTableView` for results. No Rust GUI toolkit.

**Rationale**:
- Native text rendering, vibrancy, Dark Mode and the accessibility tree come free. Every Rust GUI
  toolkit draws into a window it owns, so each of those has to be fought for or given up.
- `NSWindowCollectionBehavior::CanJoinAllSpaces | FullScreenAuxiliary` is how a panel appears over
  a full-screen application (FR-002). AppKit does this; toolkits improvise.
- `objc2` is the layer the rest of Rust-on-macOS already sits on — `winit` and `wgpu` depend on it,
  which is where its ~206M downloads come from. The `objc2-app-kit` bindings are generated from the
  macOS SDK headers, so API coverage tracks the SDK rather than a maintainer's spare time.
- The closest public prior art for this exact window is `tauri-nspanel` 2.1.1, which exists
  specifically because launcher-style panels need `NSPanel` rather than `NSWindow`.

**Alternatives considered**:

| Option | Why rejected |
| --- | --- |
| egui 0.38 / iced 0.14 / slint 1.19 | Each owns its window and event loop, so the `NSVisualEffectView` blur, native text and accessibility tree are lost or must be rebuilt. All route through `winit`, producing an `NSWindow`, not a non-activating `NSPanel`. |
| gpui 0.3 | Closest on performance and uses Core Text, but its API churns with Zed's needs and nothing is documented for a non-activating panel. |
| cacao 0.3.2 | Abandoned — last release 2023-08-01, still built on the pre-`objc2` `objc` crate. |
| Swift/SwiftUI shell over a Rust core via uniffi 0.33 or swift-bridge | Genuinely viable, and the FFI cost is negligible (nanoseconds per call; a 20-row result set is microseconds to copy — irrelevant against a 50 ms budget). Rejected on the owner's single-language directive, not on technical merit. Kept as the documented fallback if the AppKit-in-unsafe-Rust cost proves worse than estimated. |

**Strongest argument against this decision**: Kestrel will be written in hand-rolled `unsafe` Rust
against AppKit, with no Interface Builder, no SwiftUI previews, and a pre-1.0 binding family that
has taken a breaking minor bump roughly once a year. Delegates, data sources and target-action all
need `define_class!` boilerplate. `NSTableView` cell reuse, retain/release errors and main-thread
violations fail at runtime, not at compile time. Nearly every AppKit example in existence is Swift
or Objective-C and must be translated by hand.

**Mitigation**: keep the AppKit surface to one thin `kestrel-ui` crate — panel, text field, table,
data source — and keep all logic in safe Rust behind a channel. If that crate grows past roughly
1,500 lines, that is the signal to revisit the Swift-shell option.

**Open risk — RESOLVED 2026-12-22 by spike S-01.** No measured hotkey-to-visible-window numbers
were found for *any* stack, Rust or Swift, so the 100 ms budget rested on reasoning. It has now
been measured on the target machine.

### S-01 measured result

`crates/kestrel-bench/src/bin/spike_panel.rs`, release build, 200 samples per budget, three
consecutive runs:

| Budget | Measured p50 | Measured p95 | Worst sample | Limit | Headroom at p95 |
| --- | --- | --- | --- | --- | --- |
| SC-001 summon → field accepting input | 0.61–0.62 ms | 0.75–0.85 ms | 3.64 ms | 100 ms | **~120×** |
| SC-002 keystroke → results rendered | 0.003 ms | 0.004–0.005 ms | 0.05 ms | 50 ms | **~10 000×** |

**Verdict: PASS. D-02 stands; pure Rust on AppKit via objc2 is confirmed as the UI layer.**

What the spike actually built: a borderless, non-activating `NSPanel` with
`CanJoinAllSpaces | FullScreenAuxiliary`, an `NSVisualEffectView` background, an `NSTextField` and
an `NSTableView` — created once, then shown and hidden 200 times with first-responder handed to the
field each time.

**First summon after launch: 21–25 ms**, measured separately and deliberately excluded from the
samples. This is the window server's one-time work for a panel that has never been shown. It is
paid once per launch and belongs to SC-003 (cold launch < 1 s), not to SC-001. Reporting it inside
the steady-state p95 would have hidden it; reporting it separately is what makes it legible.

**Two findings that change the D-02 counter-argument:**

1. **The `unsafe` burden is far lower than predicted.** D-02's strongest counter-argument assumed
   "almost all calls are `unsafe`". In practice `objc2-app-kit` 0.3.2 exposes
   `initWithContentRect_styleMask_backing_defer`, `setCollectionBehavior`, `setLevel`,
   `addSubview`, `makeFirstResponder` and `reloadData` as **safe typed methods**. The spike
   contains **zero `unsafe` blocks**, and the workspace lint `unsafe_code = "warn"` combined with
   `-D warnings` proves it rather than asserting it.
2. ~~**No `define_class!` subclass was needed** for the panel to take key status.~~
   **RETRACTED 2026-12-22 — this was wrong.** The spike called `makeKeyWindow()` and discarded
   the result, and its silence was mistaken for evidence. When the production panel asserted key
   status instead of assuming it (`crates/kestrel-bench/src/bin/verify_panel.rs`), the check
   **failed**: a borderless `NSPanel` returns false from `canBecomeKeyWindow` by default, and
   `NonactivatingPanel` does not change that. A `define_class!` subclass overriding
   `canBecomeKeyWindow` and `canBecomeMainWindow` **is required**, and task T025 is real work
   rather than the formality this entry claimed.

   The failure mode this nearly shipped is the quiet kind: the panel appears, looks correct, and
   every keystroke goes to the application underneath it. Finding 1 above still stands for the
   spike, but the production panel does carry one `unsafe` block — sending the superclass
   initializer to a subclass allocation, which the typed bindings cannot express. It has a SAFETY
   comment stating the three conditions that make it sound.

   **The lesson is cheap here and expensive later: a call whose return value is discarded proves
   nothing.** Every remaining AppKit task should assert the state it intends to establish.

**What this measurement does not cover**, stated so the PASS is not read as broader than it is:
the Carbon hotkey callback latency (measured separately would require synthesizing a key press,
which would measure the simulation); a real matcher rather than a stand-in filter; a populated
table with a live data source; and behaviour under memory pressure or with many displays attached.
Those arrive with their own tasks.

---

## D-03: Global hotkey

**Decision**: Carbon `RegisterEventHotKey`, via `global-hotkey` 0.11.0 (tauri-apps, published
2026-12-03). Require ⌘ or ⌃ in any user-assigned combination.

**Rationale**: It is the only mechanism that **requires no permission at all** and **consumes** the
key combination so the frontmost application never sees it. That combination is what makes
Principle V satisfiable — Kestrel's core summon-type-launch loop works on a machine where the user
has granted nothing. The alternatives both fail one half: `NSEvent.addGlobalMonitorForEvents` can
only observe, never swallow, and needs Accessibility trust anyway; `CGEventTap` can intercept but
needs Input Monitoring at minimum, and the system disables taps that are slow or time out.

**Known limits**: modifier-only triggers (double-tap ⌘) are not expressible. Option-only and
Shift-only combinations do not fire reliably on recent macOS, hence the ⌘/⌃ requirement. Combinations
the system already owns will conflict, which FR must surface at assignment time.

**Alternatives considered**: `rdev` 0.5.3 — unmaintained since 2023-06-26, CGEventTap-based, rejected.
`livesplit-hotkey` 0.8.1 — maintained but uses an event tap on macOS, so it inherits the permission
requirement for no gain.

---

## D-04: Window management

**Decision**: the Accessibility API (`AXUIElement`), bound through `objc2-application-services`,
with a hand-written safe wrapper. Do not depend on `accessibility` / `accessibility-sys` 0.2.0
beyond reference — it is thin and slow-moving (last publish 2025-03-22).

**Approach**: frontmost PID from `NSWorkspace.frontmostApplication` →
`AXUIElementCreateApplication(pid)` → `kAXFocusedWindowAttribute` → read and write
`kAXPositionAttribute` / `kAXSizeAttribute` via `AXValueCreate`.

**Rationale**: there is no other public API for moving another application's window.

**Critical details that shape the implementation**:
- Detect non-resizable windows with `AXUIElementIsAttributeSettable`, and **read the size back
  after setting it** — many applications clamp to a minimum or snap to a grid (Terminal does).
  FR-038 requires reporting this rather than silently failing.
- Set position → size → position again on multi-display moves, because a resize can push the
  window off-screen (FR-035).
- AX coordinates are top-left-origin global; Cocoa's are bottom-left. This mismatch is a
  guaranteed source of bugs and belongs in one conversion function.
- Accessibility trust is cached per process and tied to **code signature plus path**. An unsigned
  or re-signed dev build loses the grant. This makes stable local signing a prerequisite task,
  not a packaging afterthought.
- There is no notification when trust is granted; poll `AXIsProcessTrustedWithOptions`.

**Expected failures**: `kAXErrorCannotComplete` on sandboxed, hung or Electron applications;
full-screen spaces cannot be moved at all.

---

## D-05: Clipboard monitoring — **WITHDRAWN 2026-12-22**

Superseded by the removal of clipboard history from scope. Kept as a record of what was
investigated, not as a live decision.

**What it decided**: poll `NSPasteboard.generalPasteboard.changeCount` on a ~500 ms timer, with a
privacy filter skipping items marked `org.nspasteboard.ConcealedType`, `TransientType`,
`AutoGeneratedType` or the legacy `com.agilebits.onepassword`.

**Why it is gone**: Kestrel no longer records clipboard history, so there is nothing to poll for.
It still writes the current pasteboard item (FR-018, calculation results) and reads it (FR-030,
the `{clipboard}` snippet placeholder), both on explicit user action. Neither needs a timer,
a change counter, or a privacy filter.

**What this retired**: the entire open risk R-02, which was the highest-severity unknown in the
plan — recent macOS releases have been adding pasteboard *read* privacy prompts for background
applications, and a prompt firing on every copy would have made the clipboard story unshippable
as designed. Removing the feature removed the question rather than deferring it. Spike S-02 is
cancelled.

**If clipboard history ever returns to scope**, this decision and R-02 both come back with it, and
S-02 must run before any implementation.

---

## D-06: Keyword expansion and text insertion

**Decision**: listen-only `CGEventTap` for keystroke observation (Input Monitoring permission),
`CGEventPost` for backspaces, and `CGEventKeyboardSetUnicodeString` chunked to ≤20 UTF-16 units
for short insertions (Accessibility permission). For long or rich bodies, fall back to
save-pasteboard → write → ⌘V → restore after ~100-300 ms. Mark the temporary item
`org.nspasteboard.TransientType` so that *other* clipboard managers the owner runs do not record
it. Kestrel keeps no history of its own to protect, but borrowing a user's pasteboard without
marking the borrowed item would pollute whatever tool does.

**Rationale**: no maintained crate does this acceptably; `rdev` and `enigo` are both poor fits.
Hand-roll on `objc2-core-graphics`. Derive characters with `CGEventKeyboardGetUnicodeString` rather
than mapping keycodes, so the user's keyboard layout is respected.

**This is the least reliable feature in the product**, and the plan treats it as such:
- Secure Event Input (password fields, some terminals, 1Password) blocks the tap entirely. Detect
  with `IsSecureEventInputEnabled()` and degrade visibly rather than silently.
- Input-method composition breaks rolling-buffer logic. **Vietnamese Telex input is specifically
  affected** — directly relevant to this owner.
- Electron, JetBrains, VM and Remote Desktop applications drop or reorder fast synthetic events.
  Inter-event delays are required, and per-application workarounds are likely.
- Tap timeouts (`kCGEventTapDisabledByTimeout`) must be detected and the tap re-enabled.

**Consequence for the plan**: Story **P3**'s keyword-expansion half is scheduled last within P3,
and FR-032's global disable plus per-application exclusion list is not a nicety — it is the escape
hatch for applications where this cannot be made to work.

**Amended 2026-12-22**: the applications listed above that implement their own text input are now
**outside FR-029's guarantee** entirely. Kestrel detects whether the focused field uses the
system's standard text input and declines to expand when it does not, rather than attempting and
mis-typing. The exclusion list ships pre-populated. This converts an open-ended per-application
tuning burden into a bounded, testable promise — and a declined expansion is strictly better than
a botched one, because a mis-typed line in someone's editor is worse than no expansion at all.

### S-04 measured result (2026-12-22) — **PARTIAL**, three fields still need a human

`crates/kestrel-bench/src/bin/probe_expansion.rs`, listen-only. It types nothing and changes
nothing; it reports what the tap receives and what the focused field turns out to be.

| Observation | Result | How |
| --- | --- | --- |
| Accessibility granted | yes | `AXIsProcessTrusted` |
| Event tap creation | succeeds | `CGEventTapCreate` returned a port |
| Terminal (WezTerm) focused field | `NonStandard` → expansion declined | `AXRole` was not one of the four system text roles |
| System-standard text field | **not yet measured** | needs a human to focus one and type |
| Password field | **not yet measured** | same |
| Vietnamese Telex session | **not yet measured** | same |

**The finding that matters is a trap, not a number.** Creating an event tap succeeds whether or
not Input Monitoring has been granted: macOS returns a valid port and then silently delivers
nothing. So `Tap::start()` returning `Some` is *not* evidence that expansion works, and any
check built on it would be reporting its own optimism. The only honest test is counting what
arrives, which is why the probe reports a key-event count rather than a started/not-started flag.

This is the same mistake recorded against the panel spike, in a new costume: there, a call whose
return value was discarded proved nothing; here, a return value that *is* checked still proves
less than it appears to. Both share a root — treating "the API did not refuse me" as "the thing
works".

The terminal result is the one that was cheap to get, and it is the expected one: a terminal
draws its own text area, reports a role outside the four AppKit text roles, and is therefore
declined. That is FR-029 behaving as designed rather than a limitation.

**Second measurement, 2026-12-22**, by a throwaway probe that built a real window with an
`NSTextField` and an `NSSecureTextField`. It settled one point and ruled one out, then was
deleted: keeping it would have meant allowing `unsafe` in `kestrel-bench`, and it could only have
re-measured what is written here.

| Observation | Result |
| --- | --- |
| A real `NSSecureTextField` raises secure input | yes |
| A plain `NSTextField` does not | yes |
| How a standard field is classified | **not answerable by this method** |

Secure input is a system-wide flag, so any process can ask; that point of S-04 is now measured
rather than assumed, and `insertion::secure_input_active()` agrees with AppKit.

The classification point is the interesting failure. The probe made its own window key, had its
own text field accept first responder, read its own `AXRole` successfully — and
`AXFocusedUIElement` on itself still returned nothing. **macOS does not reliably vend a process
its own accessibility tree.** Every setup step inside the process checked out, so no amount of
further work inside it would help.

That is a limit of the *test*, not of the classifier: expansion and window management both act on
some other application, which is the case the classifier is built for and the only case that
matters. But it does mean the standard-field answer needs two processes, so it stays with the
points that need a person.

**A correction this produced**: the probe first reported this as a classifier FAIL, and the first
explanation written down blamed TCC — that `AXIsProcessTrusted` had lied. It had not;
`accessibility_works()` was added to corroborate the claim with a real query and it passed. The
claim was true and the query that failed was a different one. Corroborating a permission claim
with an actual read is kept anyway, because it is strictly better than trusting a claim and costs
one AX read on a throttled poll — but the reason recorded for it is now the one the evidence
supports.

**Third measurement, 2026-12-22** (`probe_field_kind`), which settled the terminal point:

| Observation | Result |
| --- | --- |
| Frontmost application | `be.zenjoy.zentty` (a terminal) |
| Accessibility claimed / answers | true / true |
| Walk | `Role("AXScrollArea")` |
| Classified | `NonStandard` → declined |

This is a genuine cross-process inspection: run from a shell, the terminal stays frontmost, so the
classifier is reading a different process — the case it is built for and the one self-inspection
could not produce. The role is `AXScrollArea`, which is not one of the four AppKit text roles, so
the field is declined. That is FR-029 behaving as designed.

Worth separating from the earlier terminal observation: that one also said `NonStandard`, but
nothing distinguished "AX answered and the role was wrong" from "AX failed and Unknown was
coerced". `diagnose()` now shows the walk reached `Role(..)`, so the answer is known to be an
answer rather than a silence.

**Fourth measurement, 2026-12-23 — the standard field, and the bug it exposed.**

The owner typed `@@` in a real application and nothing expanded, in every application, with the
tap reporting itself created and enabled and the log empty. The cause was the tap's location:
`CGEventTapLocation::HIDEventTap`. There an event is still raw hardware — the window server has
not applied the keyboard layout — so `CGEventKeyboardGetUnicodeString` returns nothing and every
keystroke decodes to `None`. The buffer never filled, no keyword could match, and every layer
downstream behaved correctly on an empty buffer.

Moved to `SessionEventTap`, which sees events after layout and input-method processing. The owner
then typed `@@` in a system-standard field and it expanded. **That point is now measured.**

Worth keeping: the unit tests passed throughout, because they build a `CGEvent` and set its
unicode payload themselves. Setting the thing under test is how a test survives the bug it was
meant to catch — the same shape as the emoji chunking bug and `SecItemDelete`, which also passed
everything until something real ran through them.

### D-23: a probe that proves the API and not the integration

`probe_files` showed the index returning six real files in 153ms, and file search still sat at
"Searching files…" forever when the owner used it. The probe passed because it did two things the
launcher did not: it turned the run loop, and it polled the same running query again without
re-sending it.

The launcher redrew only on `take_dirty()`, so after the first poll returned `Gathering` nothing
asked again — the answer arrived and no one was listening. Adding a poll alone would not have
fixed it: `refresh_files` called `set_query` every time, and `set_query` retires the running query
and starts another, so each poll would have restarted gathering and the panel would have shown the
same frozen message for a different reason.

Both halves are now in the launcher: poll while gathering, and send to the index only when the
text actually changed. `probe_files --resend` reproduces the second half on demand — it times out
at five seconds where the default mode finishes in under 200ms, which is the regression evidence
this fix has instead of a unit test. A unit test would need a fake index, and T019's traits were
deferred precisely because nothing substitutes fakes here.

Worth naming plainly: this is the fourth green result in this project that proved less than it
looked, and the first one I built myself to prevent exactly that. Testing the API is not testing
the caller.

### D-24: Spotlight hides what the app may not read, and the panel called it "no matches"

File search found `~/keys/shoplive-release.keystore` and reported "No files match this search"
for `~/Downloads/shoplive-1212.txt`, a file that is plainly there. `probe_files` found it every
time, because a probe launched from a terminal searches with the terminal's access.

Spotlight filters results by the caller's permission. `Info.plist` declared no folder usage
strings, so macOS never asked for Downloads, Desktop or Documents, and the index returned nothing
for all three. Nothing failed; the count was simply zero.

Two separate wrongs. The app could not ask: fixed by declaring the three usage descriptions, which
is what makes macOS prompt at all. And the app lied about why: zero hits and a locked folder are
indistinguishable from inside the query, so an empty result now checks whether those folders can
be read and names the ones that cannot.

The hypothesis was tested before it was believed. The first guess — that the poll immediately
after `set_query` claimed the gathering had finished — was wrong, and `probe_files` printing the
state of that first poll said so: it is `Gathering` every time. The second guess, that sending a
query per keystroke corrupted the last one, was also wrong; `--type` reproduces the keystrokes and
still finds the file. What the probe cannot reproduce is its own privileges, which is the one
difference that mattered.

### D-25: a TCC grant does not reach a process that already asked

Declaring the folder usage strings made macOS prompt, the owner allowed Downloads, and file
search still returned nothing. Quitting and relaunching fixed it: the grant does not reach a
Spotlight connection the process opened before the answer existed.

Terminal is the control that settles what was needed. It cannot read `TCC.db`, so it has no Full
Disk Access — and `probe_files`, running under it, finds files in Downloads every time. Folder
access is sufficient for metadata queries; Full Disk Access is not required, and asking for it
would have been both wrong and far more than FR-013 needs.

The install instructions now say to relaunch after granting, because nothing in the panel can
tell the owner that the permission they just gave will not apply until it does.

### D-26: SC-011 asks applications for something they do not give

SC-011 wants layout commands within one point of the correct target for 100% of resizable
windows. Measured against the applications actually running: 21 of 35 placements honoured,
with three refusing.

What the three do, from the harness's own numbers on a two-display arrangement whose second
display sits at negative y:

- **TextEdit** lands at 673x439 for every layout, the size it already was. It does not resize.
- **System Settings** is always 740 points wide, whatever it is asked. Its height follows
  exactly, so only the width is fixed.
- **Finder** asks 1131 and gets 1129, a flat two-point shortfall on that display.

Every requested rect was arithmetically correct for its visible frame; `kestrel-core`'s layout
tests prove that arithmetic with no application in the way. "Resizable" in SC-011 can only mean
`AXSize` reports itself settable, and all three report exactly that and then clamp. FR-038 already
says an application may clamp, snap or refuse, so SC-011 contradicts it: no launcher can pass that
line, and padding the count to reach 100% would be reporting the applications' behaviour as the
launcher's.

The harness now reports placements honoured and names what each refusing application did, and says
SC-011 fails as written rather than claiming a pass. Same shape as D-21, where SC-006's "100
commands" could not be reproduced against nine.

Three faults in the harness were fixed before this conclusion was trusted, each of which had made
the number worse than the truth: it tested non-resizable windows that SC-011 excludes, it counted
any adjustment as a failure rather than applying the one-point tolerance the criterion grants, and
`display_of(...).unwrap_or(0)` gave windows on no display the primary's target and then reported
the resulting thousand-point move as a placement error. 16/40 became 21/35.

### D-30: the owner was right, I was wrong twice, and the keystroke path is gone

The hole in the owner's inserted snippet (D-27) was real. I reverted the fix for it after
`verify_insertion` passed three times, which proved only that one shape of text survived.

`verify_placeholders` reproduces it: it builds quickstart 3b's snippet, inserts it, types a
sentinel at the caret and reads the document back through AppleScript. **Baseline: 0 of 8 runs
intact.** The failure signature matches the owner's screenshot — a twenty-unit run missing from
the middle, with `Ợ` (U+1EE2) arriving as `â` (U+00E2), its high byte gone.

Measured, in order, each against eight runs:

| Change | Intact |
| --- | --- |
| none | 0/8 |
| 8ms between chunks | 0/8 |
| no caret move, no second insert | 0/6 |
| pasteboard above one event | 8/8 |
| pasteboard always | 8/8 |

So pacing was never the answer, and neither was the caret. Pushing further: with the pasteboard
disabled entirely, **eleven insertions from four to sixty units each delivered nothing** — while
`Cmd-V` arrived every time. The difference is not length. `tap_key` posts a real key code;
`send_chunk` posts key code 0 carrying a unicode string, and a unicode-string event is handed to
whatever input method is active. This machine has an IMK input method selected
(`com.amazon.inputmethod.codewhisperer`, with `imklaunchagent` running). It swallows them.

That also explains why the same probe passed earlier in the session and failed consistently later
with no code change in between: the input method's state changed, not Kestrel.

**The keystroke path is deleted**, not demoted. Nothing selects it any more, and shipping it
unreachable would be the thirteenth instance of the defect this project keeps producing. Going
with it: `chunk_units`, `MAX_UNITS_PER_EVENT`, `PASTE_THRESHOLD`, and the surrogate-splitting
hazard they existed to manage — pasting does not chunk, so a surrogate pair cannot be cut in half.

The cost is stated plainly: every insertion now borrows the pasteboard for about 220ms and
restores it. `Cmd-V` is not paste in every context, but the one context that matters — a terminal
— is already classified `NonStandard` and declined before insertion is reached.

What I did wrong, twice: shipped a fix against a hypothesis I had not measured, then reverted it
against three runs of a test that could not fail. Both times the instrument came after the
conclusion. The table above is what deciding should have looked like from the start.

### D-29: SC-012 measured against someone who had never seen the code

Quickstart 6c asks for an extension built from the two contract documents alone, working inside
thirty minutes, with any reach for the source counted as a documentation bug. I cannot sit that
test — I wrote both the contracts and the implementation, and cannot un-know either. So it was
given to an agent with no prior context, forbidden from opening `crates/`, `examples/`, or any
other file under `specs/`.

**Result: four minutes, working through a pipe, seventeen gaps.** `initialize`, `command.run`,
an unknown method, malformed input and `shutdown` all answered correctly on the first try. SC-012's
time budget is not the binding constraint; the documents are good enough to get something running
fast, and not good enough to get it right.

The three worth fixing immediately, now fixed:

- **Concurrency was promised and never specified.** §4.5 and §4.6 describe cancellation and
  shutdown-while-running, and §8's only complete example is a blocking read loop that cannot
  answer either. A stranger's extension passes the pipe test and fails the harness. §4.5 now
  states that Kestrel keeps one request in flight, that a sequential extension is conformant if
  it checks stdin between units of work, and that §8's example specifically cannot answer a
  cancellation.
- **§8 silently requires `jq`.** macOS does not ship it. Without it every line writes
  `command not found` to stderr and nothing to stdout — from the host's side, indistinguishable
  from a hang. The section now says so and points at Python, which macOS does ship.
- **The manifest's validation section pointed into `crates/`.** The document promises you never
  need Kestrel's source and then sends you there for the schema. It now says plainly that no
  download, URL or CLI hands you that file, so an author working from the two documents cannot
  run the check the section describes at all.

The rest — undefined working directory, undefined argv, `show-items` and `show-message` payloads
named but not defined, `data.preference` for `-32001`, what happens when the handshake's command
list disagrees with the manifest's — are recorded in the test's report and remain open.

Worth keeping: the tester reported the three moments it wanted to look at the source. Those three
are the ones that cost real time. A gap nobody notices is cheaper than a gap that stops someone,
and only a person who does not already know the answer can tell you which is which.

### D-28: `apps::launch` cannot tell a launch from a refusal

`NSWorkspace::openURL` returns `true` for `/System/Applications/System Settings.app`, and
`apps::launch` treats that boolean as success. `probe_launch` prints it so the belief is visible
rather than implied.

Measured on this machine, `openURL` does the right thing: it launches the application cold and
brings it forward when it is already running, confirmed by watching the frontmost process change
from Finder to System Settings. So nothing here is broken that could be observed from a terminal.

What is recorded is the gap, not a bug: the only signal `launch` has is a boolean that this
project has already been fooled by four times — `makeKeyWindow`'s discarded return, a valid event
tap port from a refused permission, `MDQueryExecute` proving only that a search began,
`AXIsProcessTrusted` true while every query failed. If `openURL` ever returns `true` without
launching, Kestrel reports success and the owner sees nothing happen, with no log line and no
message.

Deliberately not fixed. The owner reported System Settings failing to open from the panel and it
could not be reproduced, so any verification added now would be machinery built against a
hypothesis — which is exactly what D-27 cost. The honest position is to know the blind spot is
there and wait for a reproduction that names it.

### D-27: a bug I could not reproduce, and a fix I reverted

The owner's screenshot of an inserted snippet appeared to show a hole in the text: the body's
`{clipboard}, con trỏ ở đây{c` read back as `{clipbo…ursor}`. The missing run counted twenty
characters, every one inside the BMP, which is exactly `MAX_UNITS_PER_EVENT`. One whole posted
event looked like it had never arrived, and `CGEvent::post` returns no status, so nothing could
have reported it.

That reasoning was good enough to write a fix — two milliseconds between chunks — and wrong.

`verify_insertion` settles it without a person: it drives TextEdit through AppleScript, inserts
forty numbered groups so a dropped event names itself by its gap, reads the document back and
compares exactly. With the pacing removed entirely it passes three runs out of three, and passes
again with Vietnamese and with an emoji straddling the chunk boundary. No event is being lost on
this machine.

`kestrel_core::snippets::resolve` was the second suspect and is also innocent: it makes one pass
over the body and pushes the clipboard in verbatim without rescanning it, which
`counts_utf16_units_after_inserting_clipboard_text_verbatim` already pins.

So the pacing is reverted. It was unproven machinery on the path every expansion takes, added
against a hypothesis that measurement then contradicted — the exact thing the scope rule forbids,
and I wrote it anyway because the arithmetic was persuasive.

What the evidence actually is: an OCR reading of a wrapped line in a screenshot. That is not
strong enough to found a change on, and treating it as though it were is how the twenty-character
coincidence turned into a commit. The question is now back with the owner, who can see the real
document.

Kept from the episode: `verify_insertion`, which is the first thing in this project that measures
insertion end to end without needing someone to watch; and the knowledge that the debug binary
has no Accessibility grant, so it silently inserts nothing — TCC binds to the binary path, and a
`cargo run` without `--release` measures the permission, not the code.

**Fifth and final measurement, 2026-12-23 — Telex, and an application with its own text input.**

The owner ran expansion with the Vietnamese Telex input method active and reported it behaving as
quickstart 3d requires, and typed `cc` in opencode — an application with its own text input — where
it correctly did not expand. D-06 predicted uneven results inside the guaranteed set and an
input-method session breaking the rolling buffer; neither showed up here.

This was always the point that needed a person. macOS does not vend a process its own
accessibility tree, so no probe can focus a second application and type into it; every attempt to
close this from inside one measured the probe.

**S-04 scoreboard: closed.** Secure field, terminal, standard field, Telex session and an
application with its own text input are all measured. Both of those need a second application the probe cannot focus for itself.

**To finish this spike**: run `cargo run --release -p kestrel-bench --bin probe_expansion`, then
within the 20-second window focus each of the three remaining fields in turn and type, including
`kestrelprobe` to watch a keyword complete. A non-zero key-event count also settles whether Input
Monitoring is granted, which nothing else here can establish.

---

## D-07: File search

**Decision**: the `MDQuery` C API from CoreServices, bound via `objc2-core-services` or a small
hand-written `extern "C"` block (roughly ten symbols).

**Rationale**: the spec already decided to use the OS index rather than building one (Assumptions).
`MDQuery` is markedly simpler from Rust than `NSMetadataQuery`, which needs a running main run loop
plus KVO and notification plumbing. Use `kMDQueryWantsUpdates` and `MDQueryStop` to cancel stale
queries on each keystroke.

**Caveats**: user input must be escaped inside query strings (`"…"cdw`). No TCC prompt for querying
the index, but *opening* results in protected folders (Desktop, Documents, Downloads) may need
consent. Spotlight can be disabled per volume, so an empty-index state must be designed, not
assumed away.

**Alternatives considered**: existing Rust spotlight crates — all abandoned.

---

## D-08: Secret storage

**Decision**: `security-framework` 3.7.0 directly, using `SecItem` / generic password APIs. Namespace
each extension's secrets by service name, e.g. `com.kestrel.ext.<id>`.

**Rationale**: satisfies FR-049. No permission prompt for items the application itself created.
`keyring` 4.2.0 is the cross-platform wrapper over the same thing, and this project is macOS-only
forever, so the abstraction buys nothing.

**Caveat**: keychain items are ACL'd to the code signature. Consistent local signing is required or
dev builds will trigger "allow access" prompts — the same prerequisite D-04 surfaced.

---

## D-09: Application discovery

**Decision**: scan the standard bundle directories (`/Applications`, `/Applications/Utilities`,
`/System/Applications`(+`/Utilities`), `/System/Library/CoreServices`, `~/Applications`,
`/System/Cryptexes/App/…` for Safari), read names from `Info.plist` via `NSBundle` with localized
names from `NSFileManager.displayNameAtPath`, and watch for changes with `notify` 9.0.1 (FSEvents),
debounced because installers write bundles incrementally.

**Rationale**: satisfies FR-012 with no permission required. Icons via `NSWorkspace.iconForFile`,
cached to disk. `LSCopyApplicationURLsForBundleIdentifier` resolves a bundle ID to a URL when
needed.

**Alternatives considered**: a Spotlight live query on
`kMDItemContentType == 'com.apple.application-bundle'` also catches applications in non-standard
locations and delivers its own update notifications. Rejected as the primary mechanism because it
inherits every Spotlight-disabled failure mode from D-07 for the one feature that must never fail.
Worth adding later as a supplementary source.

---

## D-10: Fuzzy matching

**Decision**: `nucleo-matcher` 0.3.1 used **directly**. Not the `nucleo` wrapper.

**Rationale**: `nucleo-matcher` is a Smith-Waterman-style aligner using the fzf v2 scoring model —
bonuses for word boundaries, camelCase and consecutive characters, with affine gap penalties
(distinct open and extend costs). It normalizes case and diacritics, operates on graphemes, and
returns matched character indices for UI highlighting (FR-009, and the result rendering).

The `nucleo` wrapper adds a lock-free multithreaded streaming worker designed for corpora of
millions. Kestrel's corpus is roughly 500 items. Carrying threads and a notify callback for that
would be complexity with no payoff — a direct violation of Principle VII.

Expected cost: tens of microseconds per pass over ~500 short strings. The 50 ms budget (SC-002)
will be spent on rendering, not matching.

**Alternatives considered**:

| Option | Why rejected |
| --- | --- |
| `fuzzy-matcher` 0.3.7 (SkimMatcherV2) | Frozen since 2020-10-04. Slower. Unicode handling is per-`char` with no normalization. |
| `sublime_fuzzy` 0.7.0 | Frozen since 2020-12-19. Subsequence scoring only, no real alignment. |
| `frizbee` 0.13.0 | Actively maintained, SIMD, and offers typo tolerance (`max_typos`) — genuinely attractive for a launcher, where "safri" → Safari is a real use case. Rejected for v1 because its API changes often at 0.13 and its scoring is tuned for code completion. Recorded as the designated fallback. |

**Strongest counter-argument**: `nucleo-matcher` has had no release since 2024-02-20 and is still
0.x. **Rebuttal**: it is a small, pure-algorithm crate with no I/O and no unsafe, pinned and
maintained in-tree by Helix. If it were ever abandoned, vendoring it is a day's work.

### S-03 measured result (2026-12-22)

`crates/kestrel-bench/benches/matcher.rs`, criterion, 100 samples per case, 500-item corpus of
realistic application names:

| Query | Full-corpus pass |
| --- | --- |
| 1 character | 8.20 µs |
| 2 characters | 8.74 µs |
| 3 characters | 7.21 µs |
| 4 characters | 7.32 µs |
| 6 characters | 7.13 µs |
| no match at all | 5.19 µs |

**Verdict: PASS, by roughly 6 000×.** The 50 ms budget (SC-002) is spent on rendering, exactly as
D-10 predicted. Using `nucleo-matcher` directly rather than the threaded `nucleo` wrapper is
confirmed: a synchronous full pass costs microseconds, so threads would buy nothing.

**One finding worth keeping**: the worst case is a *short* query, not a long one. A single
character is the slowest pass (8.20 µs) because almost everything matches and must be scored,
while a query matching nothing is the fastest (5.19 µs) because scoring rejects early. The
intuition that longer queries cost more is backwards here. It changes nothing at this scale, but
it would matter if the corpus ever grew by orders of magnitude.

---

## D-11: Ranking

**Decision**: tiered matching first, then a frecency score within each tier.

```
tier    = exact | alias | prefix | word-boundary | scattered       (compared first)
usage   = score * 2^(-(now - last_used) / half_life) + 1           (half_life = 7 days, updated lazily on use)
final   = match_score_normalized * (1 + α * ln(1 + usage))
          + β * exact_prefix_bonus
          + γ * alias_hit
```

Separately, a **per-query override table**: "this exact query string led the user to this item"
pins the learned result (FR-010, FR-011, and acceptance scenario 5 of Story P1).

**Rationale**: the lazy-decay form stores one float plus one timestamp per item and updates in
O(1) on use, with no periodic aging sweep — the cheapest thing that satisfies FR-010. Published
alternatives were surveyed:

| Source | Model |
| --- | --- |
| zoxide | +1 per access, multiplied at query time by a recency bucket (×4 under 1 h, ×2 under 1 day, ×0.5 under 1 week, ×0.25 older); global rescale when the total exceeds a cap |
| z (rupa) | `10000 * rank * (3.75 / ((0.0001 * dt + 1) + 0.25))`, with a ×0.99 sweep when the total exceeds 9000 |
| autojump | `w = sqrt(w² + 10²)` per visit — diminishing returns, no time decay |
| Mozilla Places | `visit_count × average(transition_bonus × recency_bucket_weight)` over the 10 most recent visits |

Exact constants above are from knowledge of those projects and should be checked against source
before being quoted anywhere authoritative; the **model** is what matters here, and the chosen
exponential form is a continuous version of zoxide's buckets.

**Strongest counter-argument**: multiplicative frecency lets a heavily-used item with a weak match
outrank an exact match — the single most irritating failure mode a launcher has.
**Mitigation**: that is exactly why tier is compared *before* score, not blended into it.

---

## D-12: Storage

**Decision**: `rusqlite` 0.44.0 with the `bundled` feature, `journal_mode=WAL`,
`synchronous=NORMAL`, one transaction per record.

**Rationale**: satisfies SC-018 (forced termination mid-write loses at most the in-flight record)
with a mechanism that has decades of adversarial testing behind it. Gives secondary indexes and
time-ordered queries for free — both of which would otherwise be hand-rolled. Bundling costs
~1-1.5 MB of binary and a `cc` invocation, which is trivial with Xcode command-line tools already
present.

**Amended 2026-12-22**: the original form of this decision also sent clipboard images to a
content-addressed blob store on disk, to keep SC-006 reachable. With clipboard history out of
scope there is no binary payload at all — every stored value is text, and the blob store, its
write-ordering rule and its garbage collector are all deleted. FTS5, listed above as a benefit,
likewise has no consumer left ([D-13](#d-13-clipboard-history-search--withdrawn-2026-12-22)).
Neither removal weakens the choice: `rusqlite` was justified by crash durability and indexing,
and both still apply to snippets, Quicklinks, usage and aliases.

**Alternatives considered**:

| Option | Why rejected |
| --- | --- |
| `redb` 5.0.1 | Pure Rust, no C toolchain, equally crash-safe with a copy-on-write B-tree. Genuinely close. Rejected because every secondary index, time-ordered query and text search would be hand-written — work SQL does for free. |
| `sled` 0.34.7 | The 1.0 rewrite never shipped, last release 2024-10-11, still beta, with a known memory footprint problem. Rejected outright. |
| serde JSON / TOML files | Rewrites the whole file on every change and holds the dataset in RAM. Fails SC-006 and SC-018 together. Acceptable only for hand-editable preferences. |

---

## D-13: Clipboard history search — **WITHDRAWN 2026-12-22**

Superseded by the removal of clipboard history from scope.

**What it decided**: a linear fuzzy scan over in-memory previews rather than SQLite FTS5, on the
reasoning that 1,000 entries at ~1 KB is ~1 MB of text and scans sub-millisecond.

**Why it is gone**: there is no clipboard history to search.

**What survives**: the conclusion that **FTS5 is not needed anywhere in Kestrel**. Clipboard
history was its only candidate consumer; snippets and Quicklinks are matched by the same in-memory
`nucleo-matcher` pass as applications and commands ([D-10](#d-10-fuzzy-matching)). The `rusqlite`
choice in [D-12](#d-12-storage) is unaffected — it was justified by crash durability (SC-018) and
by secondary indexes, never by full-text search.

Spike S-03 remains, reduced to benchmarking the launcher corpus alone.

---

## D-14: Extension transport protocol

**Decision**: JSON-RPC 2.0 *message semantics* carried as **newline-delimited JSON (NDJSON)** over
the child's stdin/stdout. stderr is free-form log text, captured by the host. Host side:
`tokio_util::codec::FramedRead` + `LinesCodec::new_with_max_length(4 MiB)`, decoded with
`serde_json` 1.0.157.

**Rationale**: FR-052 requires a language-agnostic protocol, which makes author effort the
dominant criterion. An extension needs only "read a line, parse JSON, print JSON, flush" — about
ten lines in bash with `jq`, Python, Go, Swift or Node. No length counting, no binary library. A
newline can never appear inside a frame because JSON encoders escape newlines in strings. JSON-RPC
semantics give request IDs, notifications and standard error codes without needing a JSON-RPC
library on either side; roughly 50 lines of serde structs cover the host.

Prior art for exactly this shape: the MCP stdio transport is JSON-RPC 2.0 over newline-delimited
JSON, with plugin servers in every major language — the strongest available evidence that authors
find the pattern easy.

**Alternatives considered**:

| Option | Why rejected |
| --- | --- |
| LSP-style `Content-Length` framing | Robust and binary-safe, but every author must implement header parsing and byte counting, and miscounting UTF-8 bytes versus characters is *the* classic LSP client bug. NDJSON gives the same guarantees for JSON payloads. |
| MessagePack (`rmp-serde` 1.3.1) | Smaller and faster, but requires a library in every language and cannot be tested by hand with `echo`. Payloads here are dozens of rows; the speed gain is irrelevant. |
| `jsonrpsee` 0.26.2 | A server framework for HTTP/WebSocket. Large dependency for something `serde_json` already does. |
| Ad-hoc JSON with no envelope | Marginally simpler now; request IDs, cancellation and error codes would all be reinvented later. |

**Strongest counter-argument**: NDJSON breaks if an extension writes anything else to stdout — a
stray `print()` or a library banner. (Content-Length framing breaks identically.)
**Mitigation, written into the contract**: stdout is reserved for protocol frames; a line that
fails to parse is logged and skipped rather than fatal, which is the forgiving choice for authors;
"log to stderr" is stated prominently in the author guide. Binary data such as icons is passed as
file paths, not base64.

---

## D-15: Extension process supervision

**Decision**: `tokio` 1.55 `process::Command`, each extension spawned into **its own process group**
(`process_group(0)`, or `process-wrap` 11.1.0), with one supervisor task per process owning stdin
writes, stdout frame decoding, stderr drain and `wait()`. Every call wrapped in
`tokio::time::timeout`. Termination is SIGTERM to the group → ~500 ms grace → SIGKILL to the group.

**Rationale**: this is what Principle VI requires. The specific pitfalls it avoids:

1. **Pipe deadlock** — a child blocks once it fills the ~64 KiB pipe buffer. stdout *and* stderr
   must be drained concurrently from the moment of spawn, and `wait()` must never be called before
   the readers run. stderr goes into a bounded ring buffer (last 64 KiB) so a log flood cannot
   exhaust host memory.
2. **Zombies** — always `.await` `child.wait()`; set `kill_on_drop(true)` as a backstop.
3. **Orphaned grandchildren** — `Child::kill()` signals only the direct child. A shell script that
   spawned `curl` leaves it running. Killing the process group is the fix.
4. **Exit classification** — clean (`success()`), error (`code() == Some(n≠0)`), crash
   (`signal() == Some(sig)`), hung (timeout fired while alive), protocol death (stdout EOF while
   alive). All five are distinct states the UI must be able to report (FR-047).
5. **`pre_exec` safety** — only async-signal-safe calls in that closure (`setrlimit`, `setpgid`,
   `close`); no allocation, no locks, because the child forked from a multithreaded tokio process.

The UI thread never awaits an extension; results arrive over channels, with a per-extension
semaphore and a global cap on concurrent extension processes.

**Alternatives considered**: `std::process` with threads — workable but timeouts and cancellation
would be rebuilt by hand, and the project already needs async. `async-process` 2.6.0 (smol) — fine
in isolation, rejected to avoid running two runtimes. `command-group` 5.0.1 — superseded by
`process-wrap`, last publish 2023-11-18.

**Honest limitation, to be documented in the contract**: a descendant that calls `setsid()` or
`setpgid()` leaves the group and cannot be reliably tracked. macOS has no cgroup equivalent
available to an unprivileged application. Kestrel kills the extension's process group; processes an
extension *deliberately* detaches are outside its control.

---

## D-16: Extension resource limits — **CONSTITUTION CONFLICT**

**Decision**:
- CPU time: `RLIMIT_CPU` in `pre_exec`. Works on macOS.
- File descriptors: `RLIMIT_NOFILE`. Core dumps: `RLIMIT_CORE=0`. Both work.
- Wall clock: `tokio::time::timeout`. Works.
- **Memory: a polling watchdog, not a limit.** Sample `proc_pid_rusage(pid, RUSAGE_INFO_V2+)` →
  `ri_phys_footprint` every 250-500 ms; terminate the process group if the footprint stays over
  budget across consecutive samples.

### S-05 measured result (2026-12-22) — D-16's conclusion confirmed, its mechanism corrected

`crates/kestrel-bench/src/bin/spike_rlimit.rs`, run on the target machine.

**Test A — can a child's address space be capped?**

```
GETRLIMIT soft=9223372036854775807 hard=9223372036854775807
SETRLIMIT_FAILED Invalid argument (os error 22)
ALLOCATED 256 MiB and touched every page
```

The child was asked to cap itself at 64 MiB, then allocated and *touched* 256 MiB regardless.

**This is a stronger result than D-16 predicted.** The research below says macOS *accepts*
`setrlimit(RLIMIT_AS, …)` and then silently fails to enforce it. The measurement shows it does not
even accept it: the call fails outright with `EINVAL`, and the default limit is `RLIM_INFINITY`
with no way to lower it. The conclusion is unchanged and the reasoning is now firmer — there is no
hard memory cap for a child process, and the failure is loud rather than silent, which at least
means an implementation cannot mistakenly believe a cap is in place.

**Test B — is the watchdog mechanism viable?**

```
proc_pid_rusage returned 0; ri_phys_footprint = 129 MiB
```

A live child holding 128 MiB reported 129 MiB. `proc_pid_rusage` with `RUSAGE_INFO_V2` is readable
for a spawned child with no entitlement, and the figure tracks real allocation closely enough to
drive the T119 watchdog.

**Consequences:**

1. Plan deviation **C-01 stands and is now measured, not asserted**. Extension memory can only be
   monitored and terminated, never prevented.
2. Constitution Principle VI still needs the v1.1.0 amendment drafted in plan.md.
3. The spike required `unsafe` for the FFI calls, which the workspace forbids outside
   `kestrel-ui` and `kestrel-platform`. The exemption is file-local, carries its reason in the
   source, and is recorded here rather than applied silently — probing raw syscall behaviour is
   the spike's subject, not an incidental cost.

---

**Rationale**: `RLIMIT_AS` / `RLIMIT_DATA` / `RLIMIT_RSS` are *accepted* by `setrlimit` on macOS
but **not effectively enforced** — `malloc` uses `mmap`, and the kernel does not enforce RSS.
**(Corrected by S-05 above: on the measured release `setrlimit` rejects the call entirely with
`EINVAL`. The practical outcome — no hard cap — is the same.)**
macOS offers no cgroups. Jetsam memory limits are entitlement-gated and unavailable to an ordinary
application. `RLIMIT_NPROC` is per-*user*, not per-process-tree, so using it would throttle the
owner's own shell.

`ri_phys_footprint` is the same number Activity Monitor shows as "Memory", needs no entitlement for
a child you spawned, and is therefore the honest mechanism available.

**The conflict**: Constitution Principle VI states that an extension which "crashes, hangs, **leaks
memory**, or exceeds its execution time budget MUST leave the launcher responsive". Crash, hang and
time budget are enforceable. A memory leak is **detectable and punishable, but not preventable** —
between two samples an extension can allocate without bound, pushing the system into memory
compression or swap.

**What the plan does about it**: this is recorded in plan.md's Complexity Tracking as a deviation,
and the plan recommends amending the constitution to v1.1.0 so Principle VI says what is true:
*"Memory growth is monitored and violators are terminated within one sampling interval; macOS
offers no hard memory limit for a child process."* The launcher itself stays responsive regardless,
because the pressure lands on the child — the principle's actual intent survives; only its
enforcement claim needs correcting.

---

## D-17: Extension sandboxing

**Decision**: **no sandbox in v1**, documented plainly. The security boundary is user trust at
install time: show the manifest, show what the extension declares, require explicit confirmation.

**Rationale**:
- `sandbox_init` / `sandbox-exec` seatbelt profiles still work and are used internally by Apple,
  Chromium and Firefox, but SBPL is undocumented, private, can change without notice, and fails
  opaquely. It also breaks interpreters — a Python or Node extension needs a long list of file-read
  allowances. **(verify)**
- App Sandbox entitlements apply only to code-signed bundles and are *inherited* by children. If
  Kestrel were sandboxed, every extension would inherit a sandbox too restrictive to be useful —
  it would block running arbitrary user executables, which is the entire feature.
- Endpoint Security requires entitlements from Apple. Unavailable.

**Strongest counter-argument**: without a sandbox, an extension runs with the user's full
privileges. That is the same trust model as Alfred workflows, shell plugins and VS Code extensions
— the norm for local developer tools — but it should be stated rather than glossed over.

**Important clarification this forces**: Principle VI is about **stability** (crash, hang, runaway
memory), **not security**. The spec and the extension contract must both say so explicitly, so no
one later mistakes process isolation for a security boundary.

**Optional later**: an opt-in experimental seatbelt profile for extensions that declare no network
and no filesystem needs.

---

## D-18: Extension manifest format

**Decision**: TOML (`kestrel-extension.toml`), parsed with `toml` 1.2.3 + serde with
`#[serde(deny_unknown_fields)]`. Publish a JSON Schema generated by `schemars` 1.2.3 from the same
Rust types so editors can validate and autocomplete. Invariants the type system cannot express
(unique command IDs, preference defaults matching their declared type) go in a `validate()`
function, which is also what satisfies FR-050.

**Rationale**: TOML has comments, no indentation traps, and is the Rust-ecosystem norm. Arrays of
tables (`[[commands]]`) read naturally for command lists. JSON stays on the wire (D-14) where
machines write it; TOML is for the file a human hand-authors.

**Alternatives considered**: JSON — universal and better served by schema tooling, rejected for a
hand-authored file because it has no comments and is unforgiving about trailing commas. YAML —
rejected outright: `serde_yaml` is deprecated (0.9.34+deprecated, 2024-03-25), the community forks
are fragmented, and YAML's implicit typing has well-known traps.

**Strongest counter-argument**: the most comparable launcher ecosystems use JSON manifests, so
authors may arrive expecting it. **Rebuttal**: the `schemars`-generated schema serves both formats,
and accepting `kestrel-extension.json` as an equivalent is a small later addition. Supporting both
in v1 would be two code paths for one job — Principle VII.

---

## D-19: Updating, against a non-negotiable no-network rule — **added 2026-12-22**

**The conflict**: FR-060 says Kestrel "MUST update itself through a user-initiated or
user-approved mechanism". Principle I says any outbound socket in the launcher process is a bug by
definition, and names an extension the owner installed as the only permitted source of network
traffic. SC-016 tests exactly that. A launcher that fetches a version manifest satisfies FR-060 and
breaks Principle I; these cannot both hold.

**Decision**: the launcher never fetches anything. `kestrel update` prints the running version and
hands the releases page to the browser. The browser makes the connection; the launcher makes none.

**Rationale**: Principle I is marked NON-NEGOTIABLE and its own rationale anticipates this exact
situation — that exceptions "arrive as a convenience inside an unrelated change". An update check is
precisely that convenience. FR-060's substance is consent, not a built-in downloader, and consent is
better served by the owner going to look than by a dialogue in front of a download that was going to
happen anyway.

**Cost, stated plainly**: Kestrel cannot tell the owner that a newer version exists. It can only
report what they are running and where to look. An owner who never checks never learns. That is a
real loss and it is accepted deliberately, because the alternative is a socket in the launcher that
SC-016 would have to be weakened to permit.

**What would change this**: a packaging channel that updates without the launcher doing anything —
Homebrew, or the Mac App Store. Either moves the fetch to a process that is not Kestrel, satisfying
both rules without a compromise.

---

## D-20: What the memory watchdog actually guarantees — **measured 2026-12-22**

**The limitation**: an extension that floods memory is *terminated*, not *prevented*. S-05
established why — macOS rejects `setrlimit(RLIMIT_AS)` with EINVAL, so there is no hard ceiling to
set. The watchdog samples `ri_phys_footprint` every 250 ms and then follows the ordinary
termination path: SIGTERM, 500 ms grace, SIGKILL.

**Measured**: after a confirmed overshoot, a flooding child held its connection for **443 ms**
before dying. That is detection latency plus part of the grace period, and it is the expected
shape rather than a defect.

**Why this is written down**: task T132 originally expected the kill "within roughly one sampling
interval". One interval is the *detection* cost, not the bound. The conformance test asserts
detection plus grace plus a scheduling margin, because asserting the narrower figure would assert
a guarantee the supervisor never made — and the obvious way to make such a test pass is to delete
the SIGTERM grace, which would be a real regression dressed as a fix.

**What an extension can therefore do**: allocate freely for up to roughly three quarters of a
second past its budget. On a machine already under memory pressure that is enough to matter. The
mitigation is the budget itself being conservative, not the watchdog being fast.

---

## S-06: SC-005 measured over its real interval — **2026-12-22**

`cargo run --release -p kestrel-bench --bin idle 600`, launcher idle with the panel closed and a
corpus of 300 applications, 200 snippets, 200 Quicklinks and the 9 built-in commands:

| Criterion | Budget | Measured | |
| --- | --- | --- | --- |
| SC-005 CPU | < 1% of one core over 10 min | **0.545%** (3.272 s CPU over 600.008 s) | PASS |
| SC-006 memory | < 150 MB resident | **18.6 MB** peak physical footprint | PASS |

**Why the full interval mattered.** A 5-second sample of the same build reported 1.134% and
failed. That was not a regression and not noise: it was the cost of starting up — discovering
applications, building the corpus — divided by a window too short to amortise it. The harness
says so itself, refusing to claim SC-005 from a short run. The 600-second measurement is the one
the criterion asks for, and it comes in at just over half the budget.

Worth keeping as a pattern rather than a one-off: a short sample of a startup-heavy process
measures startup, not steady state, and reporting it as the criterion would have sent someone
hunting a CPU leak that is not there.

---

## D-21: SC-006's corpus condition cannot be reproduced — **measured 2026-12-22**

**What SC-006 says**: while idle with a full corpus loaded — at least 300 applications, 100
commands, and 200 snippets and Quicklinks — resident memory stays under 150 MB.

**What was measured** (`cargo run --release -p kestrel-bench --bin idle`), with the launcher
padded to 300 applications, 200 snippets and 200 Quicklinks: **19.1 MB peak physical footprint**,
against a 150 MB limit. The memory criterion holds with roughly eight times the margin.

**What could not be reproduced**: the 100 commands. Kestrel has **nine** system commands — sleep,
lock screen, empty trash, toggle appearance, toggle hidden files, eject, restart, shut down, quit
all. There is no source of 91 more until extensions are installed, and an extension's commands
arrive only with an extension.

**Why this is not "fixed"**: the harness could have been pointed at 91 Quicklinks and told to
count them as commands, and it was not — it reports `9/100 native commands (command-file links
are not native commands)` and fails that line rather than passing a fiction. The number being
asserted is memory, and the corpus is the condition it is asserted under; padding the condition
with items of the wrong kind would make the measurement describe something that does not exist.

**What this leaves open**: whether 91 additional commands would move 19 MB meaningfully. On the
measured shape — a command is a short title, a stable id and no body — it plainly would not; the
200 snippets and 200 Quicklinks carry far more text between them. But that is reasoning, not a
measurement, and it is recorded as reasoning.

---

## D-22: `SecItemDelete` removes one item per call — **measured 2026-12-22**

Uninstalling an extension promises that nothing is left behind, including its stored credentials.
An extension's preference keys change across versions, so the only reliable sweep is by service,
which `security-framework` cannot express: `PasswordOptions` always carries an account. The query
is therefore built by hand against `SecItemDelete`.

**What the probe found.** Two secrets stored under one service, one under another; sweep the first
service:

| Observation | Result |
| --- | --- |
| The other service survived | yes — the query is correctly scoped |
| Every key of the swept service gone | **no** — one deleted, one left |

`SecItemDelete` deletes a single matching item per call on macOS. Adding
`kSecMatchLimit: kSecMatchLimitAll` changed nothing; macOS ignores the match limit here. The call
is now repeated until `errSecItemNotFound`, bounded so an API that kept reporting success without
deleting could not spin.

**Why this needed running rather than reading.** It compiled, clippy passed, and the whole test
suite was green — the bug lives entirely in what the OS does with a dictionary. The dangerous
failure mode would have been the opposite one: a query missing its service attribute matches
*every* generic password in the login keychain. That is why the probe checks a bystander service
first, and why the check that mattered most is the one that passed.

**What was shipping before the probe.** Uninstall would have deleted one credential and silently
left the rest, while reporting success — breaking its own guarantee in the quietest possible way.

---

## Summary of open risks

| ID | Risk | Severity | Spike |
| --- | --- | --- | --- |
| ~~R-01~~ | **Resolved 2026-12-22 by spike S-01.** Measured on the target machine: SC-001 p95 0.75-0.85 ms against a 100 ms budget, SC-002 p95 0.004-0.005 ms against 50 ms. D-02 stands. | — | S-01 done |
| ~~R-02~~ | **Retired 2026-12-22.** Recent-macOS pasteboard read prompts firing for a background agent. Was the highest-severity risk in the plan. Removing clipboard history from scope removed the question outright rather than deferring it; spike S-02 is cancelled. Returns if clipboard history ever returns. | — | — |
| ~~R-03~~ | **Measured 2026-12-22 by spike S-05.** Stronger than predicted: `setrlimit(RLIMIT_AS)` fails with `EINVAL` outright; the default is `RLIM_INFINITY` and cannot be lowered. `ri_phys_footprint` confirmed readable (129 MiB observed for a 128 MiB child), so the T119 watchdog is viable. Still needs the constitution v1.1.0 amendment. | Medium — doc change, not a code change | S-05 done |
| R-04 | Keyword expansion is unreliable under Secure Input and under IME composition (including Vietnamese Telex) | **Reduced 2026-12-22** — FR-029 now guarantees expansion only where the system's standard text input is used, so applications implementing their own input are out of scope rather than an open-ended tuning burden. Remaining risk is mitigated by FR-032's shipped exclusion list and global disable. **S-04 partially measured 2026-12-22**: Accessibility granted, terminal correctly declined; the standard field, password field and Telex session still need a human to type. Tap creation was found to prove nothing about event delivery | S-04 (partial) |
| R-05 | `objc2-*` crates are pre-1.0 with roughly annual breaking bumps | Low — budget one upgrade per year | — |
| R-06 | Accessibility and Keychain grants are bound to code signature; unsigned dev builds lose them | Medium — makes stable local signing a prerequisite, not an afterthought | — |
