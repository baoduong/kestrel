# Phase 1 Quickstart: Validating Kestrel

**Feature**: [spec.md](./spec.md) | **Plan**: [plan.md](./plan.md) | **Data model**: [data-model.md](./data-model.md)
**Contracts**: [extension-protocol.md](./contracts/extension-protocol.md), [extension-manifest.md](./contracts/extension-manifest.md)
**Date**: 2026-12-22

How to prove Kestrel works, from an empty checkout to a passing story. This is a run-and-verify
guide; implementation belongs in `tasks.md`.

Scenarios are ordered so each one is runnable as soon as its story lands. Every scenario names the
spec requirement it validates, so a failure points at a requirement rather than at a vague feeling.

---

## Prerequisites

| Need | Why |
| --- | --- |
| macOS, current release or one of the two preceding | Target platform |
| Rust stable toolchain | [D-01](./research.md) |
| Xcode command-line tools | `cc` for `rusqlite`'s bundled SQLite ([D-12](./research.md)) |
| A stable local code-signing identity | **Not optional.** Accessibility and Keychain grants are bound to code signature plus path ([D-04](./research.md), [D-08](./research.md)). Unsigned rebuilds silently lose both, and you will spend an afternoon debugging a permissions problem that is really a signing problem. |

```bash
xcode-select --install          # if not already present
rustc --version                 # confirm the toolchain
security find-identity -v -p codesigning   # confirm an identity exists
```

---

## Build and run

Installing is `./scripts/install.sh`. It builds, signs, replaces
`/Applications/Kestrel.app`, re-registers the bundle with LaunchServices and
launches it.

That last step is not ceremony. Replacing a bundle in place leaves
LaunchServices pointing at the bundle it last saw, and `open` then fails with
`_LSOpenURLsWithCompletionHandler() failed with error -600` — which says
`procNotFound` and means nothing anyone can act on. The binary is fine;
running it directly works. It looks like a broken build and is a stale index.

```bash
cargo build --workspace                 # debug
cargo build --workspace --release       # release; use this for any latency measurement
```

Debug builds are meaningless for the SC-001/SC-002 budgets. Measure release builds only.

```bash
# Produce and sign the bundle. LSUIElement in Info.plist is what keeps it out of the Dock (FR-001).
cargo run -p kestrel-app --release -- --bundle
codesign --force --sign "<your identity>" target/release/Kestrel.app
open target/release/Kestrel.app
```

Verify it started as an agent, not an application:

```bash
pgrep -l Kestrel        # expect a running process
# Expect: no Dock icon, no menu bar item, no window.
```

---

## Scenario 1 — Summon and launch (Story P1)

**Validates**: FR-001 through FR-012, SC-001, SC-002, SC-008
**Available after**: implementation phase 2
**Permissions required**: none. This is the point.

### 1a. Zero-permission operation

Run this **before granting anything**. Principle V says the core loop must work on a machine where
the user has granted nothing, and the Carbon hotkey ([D-03](./research.md)) is what makes that true.

1. Confirm Kestrel appears in no permission list yet:
   `System Settings → Privacy & Security → Accessibility` and `→ Input Monitoring`.
2. From a different application, press the summon hotkey.
3. **Expect**: the panel appears, centered, focused, with a blinking caret. No permission prompt.

If a permission prompt appears here, the hotkey is not using Carbon `RegisterEventHotKey` and
D-03 has been implemented wrong.

### 1b. Launch an application

1. Summon. Type three characters of an installed application's name.
2. **Expect**: a ranked list, best match selected, matched characters highlighted.
3. Press Return.
4. **Expect**: the application comes to the foreground; the panel dismisses; the query is cleared.

### 1c. Escape restores focus

1. Focus a text editor. Summon. Press Escape.
2. **Expect**: the panel dismisses, nothing runs, and the caret is back in the editor.

### 1d. Learned ranking

1. Type an ambiguous two-character query matching several applications.
2. Arrow down to another result **that matches the query the same way** — two results whose
   initials both match, say — and press Return.
3. Summon again, type the same two characters.
4. **Expect**: the item chosen in step 2 is now ranked first.

The qualifier matters and was missing here until 2026-12-23. Spec P1 scenario 5 promises the
learned item "ranks above **equally-matching** alternatives", and `rank()` sorts by match tier
before score, so a selection lifts an item within its tier and not across tiers. Choosing a
scattered-substring match and expecting it to outrank an initials match tests something the
spec never promised; it reads as a ranking failure and is not one.

This exercises the per-query override in the `usage` table, not just global frecency — see
[data-model.md](./data-model.md).

### 1e. Empty state

1. Type a query matching nothing.
2. **Expect**: an informative empty state offering fallbacks, not a blank list (FR-008).

### 1f. Live application discovery

1. With Kestrel running, install or move an application bundle.
2. Summon and search for it.
3. **Expect**: it is findable without restarting Kestrel (FR-012, via FSEvents).

### 1g. Latency measurement — the real gate

```bash
cargo run -p kestrel-bench --release -- latency --samples 200
```

**Expect**: `hotkey → field accepting input` p95 < 100 ms (SC-001);
`final keystroke → results rendered` p95 < 50 ms (SC-002).

This is spike **S-01** ([plan.md](./plan.md)). No public measurement exists for any stack, Rust or
Swift, so this number is unknown until you produce it. **If it fails, stop and re-open
[D-02](./research.md) before writing more feature code** — a UI-layer change after six stories are
built is a rewrite.

### 1h. Idle footprint

Leave Kestrel running, untouched, for 10 minutes.

```bash
ps -o %cpu,rss -p "$(pgrep Kestrel)"
```

**Expect**: CPU under 1% averaged (SC-005), RSS under 150 MB (SC-006).

---

## Scenario 2 — Calculation (Story P2)

**Validates**: FR-016 through FR-019, SC-004
**Available after**: implementation phase 3
**Permissions required**: none

1. Summon, type an arithmetic expression using parentheses and exponentiation.
   **Expect**: the result appears as the top result, updating on each keystroke, with no visible lag.
2. Press Return. **Expect**: the plain result is on the clipboard; the panel dismisses.
3. Type a unit conversion (length, mass, temperature, data size, duration).
   **Expect**: the converted value with its target unit.
4. Type a deliberately malformed expression.
   **Expect**: no incorrect result, no error dialog, and normal search results shown instead (FR-019).
5. Produce a very large, very small, and non-finite result.
   **Expect**: readable formatting, not an unbounded digit string.

Unit tests cover this without a UI, because `kestrel-core` has no platform dependency:

```bash
cargo test -p kestrel-core calc
```

---

## Scenario 3 — Snippets (Story P3)

**Validates**: FR-027 through FR-032, SC-010, SC-018
**Available after**: implementation phase 4

### 3a. Insertion via the launcher (the reliable half)

1. Create a snippet with a name and body.
2. Focus a text editor, summon, search the snippet by name, press Return.
3. **Expect**: the body is inserted into the editor.

### 3b. Placeholders

1. Create a snippet containing `{date}`, `{clipboard}` and `{cursor}`.
2. Insert it. **Expect**: date and clipboard resolved; the caret left at the `{cursor}` position;
   the marker itself not visible.
3. Create a snippet containing `{notarealplaceholder}`.
   **Expect**: inserted literally, no error.

### 3c. Keyword collision

1. Create a snippet with keyword `addr`. Create another with the same keyword.
2. **Expect**: the second save is rejected, and the message names the conflict (FR-031).

### 3d. Keyword expansion (the unreliable half) — spike S-04

FR-029 guarantees expansion only in fields using the system's standard text input. Test across the
guaranteed set, because [D-06](./research.md) predicts uneven results even there:

| Target | Expectation |
| --- | --- |
| A system-standard text field | **Expansion works.** This is the whole guarantee; a failure here is a defect |
| A terminal | May be affected by Secure Event Input; record what happens |
| A password field | **Must not expand.** Secure Event Input blocks the tap; verify the failure is visible, not silent |
| **A Vietnamese Telex input session** | Input-method composition breaks rolling-buffer logic. Record the actual behaviour |
| An application with its own text input | **Must be skipped, not attempted.** Verify it is in the shipped exclusion list and that detection (T080) declines to expand |

**Expect**: inside the guaranteed set, expansion works or the failure is visible. Outside it,
expansion is declined rather than attempted-and-botched — a mis-typed line in someone's editor is
worse than no expansion at all. Record every result; this scenario's output is a compatibility
note, not just a pass or fail.

### 3e. Crash durability (SC-018)

This is the first story with durable storage, so it is where the crash-durability criterion is
first testable.

```bash
# While a snippet save is in flight:
kill -9 "$(pgrep Kestrel)"
open target/release/Kestrel.app
```

**Expect**: Kestrel restarts, the snippet store is intact, and at most the single in-flight record
is lost. Repeat 50 times for the real criterion.

Then corrupt the database deliberately and confirm the recovery path:

```bash
printf 'garbage' >> ~/Library/Application\ Support/Kestrel/kestrel.db
open target/release/Kestrel.app
```

**Expect**: Kestrel starts on an empty, recoverable state and reports what was lost. It must not
refuse to launch — a launcher that will not start because its snippet store is damaged has failed
at being a launcher.

---

## Scenario 4 — Window management (Story P4)

**Validates**: FR-033 through FR-038, SC-011
**Available after**: implementation phase 5
**Permissions required**: Accessibility — the first feature that needs one

### 4a. Permission degradation

1. **Before granting Accessibility**, invoke a layout command.
2. **Expect**: a clear prompt naming the missing permission with a route to grant it (FR-038, FR-058).
3. **Expect**: application launching and calculation still work normally (Principle V).

### 4b. Layout accuracy

For each of halves, quarters, thirds, two-thirds, maximize and center:

1. Invoke the layout on a resizable window.
2. **Expect**: the window occupies the region exactly, excluding menu bar and Dock (FR-034).

```bash
cargo run -p kestrel-bench --release -- layout-accuracy --apps 20
```

**Expect**: within 1 point of the correct region for 100% of resizable windows across your 20
most-used applications (SC-011).

### 4c. Restore semantics

1. Note a window's position. Apply "left half", then "maximize", then "right half".
2. Invoke restore.
3. **Expect**: the window returns to its position **before the first** layout command — not before
   the most recent one (FR-036).

### 4d. Non-resizable windows

1. Invoke a layout on a window that refuses resizing.
2. **Expect**: a non-intrusive report, and **no other window modified** (FR-038).

Also verify a window that *clamps*: some applications snap to a grid or enforce a minimum. The
implementation reads size back after writing ([D-04](./research.md)); confirm the clamp is reported
rather than claimed as success.

### 4e. Multi-display

1. With two displays attached, invoke next-display.
2. **Expect**: the window moves and is scaled proportionally to the destination's usable area
   (FR-035), fully on-screen.
3. Disconnect a display while the panel is open, then invoke a layout.
   **Expect**: the current configuration is used; no crash.

---

## Scenario 5 — System commands and Quicklinks (Story P5)

**Validates**: FR-039 through FR-042
**Available after**: implementation phase 6

1. Run a reversible system command (toggle appearance). **Expect**: system state changes.
2. Select a destructive command (empty trash, restart, quit all).
   **Expect**: explicit confirmation required before anything happens (FR-040).
3. Create a Quicklink with a `{query}` placeholder pointing at a web destination. Invoke it with an
   argument containing a space and a non-ASCII character.
   **Expect**: correctly percent-encoded, opens in the default handler.
4. Create a Quicklink pointing at a file path with a placeholder.
   **Expect**: the argument inserted literally, **not** percent-encoded.
5. Create a Quicklink with no placeholder. **Expect**: opens immediately on Return, no prompt.

Steps 3 and 4 are the same feature with opposite encoding rules, which is exactly why they are
tested separately.

---

## Scenario 6 — Extensions (Story P6)

**Validates**: FR-043 through FR-052b, SC-012, SC-015
**Available after**: implementation phase 7 (post-v1)

### 6a. The protocol works without Kestrel

```bash
echo '{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocol_version":1}}' \
  | examples/extensions/hello-bash/bin/hello
```

**Expect**: one line of JSON with `"protocol_version":1` and a command list. Being testable with a
pipe is the point of choosing NDJSON ([D-14](./research.md)).

### 6b. Language-agnosticism is real

Install each reference extension — bash, Python, Rust — and run its command.
**Expect**: all three behave identically. Any divergence means the protocol has grown a
Rust-shaped assumption.

### 6c. Documentation sufficiency (SC-012)

Build a new extension that returns a result list, using **only**
[extension-protocol.md](./contracts/extension-protocol.md) and
[extension-manifest.md](./contracts/extension-manifest.md) — no peeking at Kestrel's source or at
the reference extensions.

**Expect**: working in under 30 minutes. If you reach for the source, the gap you hit is a
documentation bug; fix the contract.

### 6d. Isolation — the conformance harness

```bash
cargo test -p kestrel-ext --test conformance
```

Exercises an extension that: crashes with SIGSEGV; hangs past its timeout; floods memory; writes
garbage to stdout; emits an oversized frame; forks a grandchild; closes stdin abruptly.

**Expect for every case**: the launcher stays responsive, the failing command reports an actionable
error naming the correct failure class, and other extensions are unaffected (FR-046, FR-047).

### 6e. The documented limitations are honest

Confirm the stated boundaries behave as documented rather than as hoped:

1. An extension that forks a grandchild → **grandchild is killed** with the process group.
2. An extension that calls `setsid()` → **survives**, as
   [extension-protocol.md §6](./contracts/extension-protocol.md) says it will. This test asserts
   the limitation, not a fix.
3. An extension that allocates violently → detected and killed within roughly one sampling
   interval; the **launcher stays responsive throughout**. It is not prevented from briefly
   exceeding its budget. See [D-16](./research.md) and plan Complexity Tracking C-01.

A test suite that quietly skipped case 2 and 3 would let the project believe it has guarantees it
does not have.

### 6f. Secrets never land on disk

1. Install an extension declaring a `secret` preference. Supply a value.

```bash
grep -r "<the secret value>" ~/Library/Application\ Support/Kestrel/ ; echo "exit=$?"
# Expect: exit=1 (no match)
security find-generic-password -s "com.kestrel.ext.<id>" >/dev/null && echo "in keychain"
# Expect: in keychain
```

2. Uninstall the extension.

```bash
security find-generic-password -s "com.kestrel.ext.<id>" ; echo "exit=$?"
# Expect: exit=44 (not found) — FR-051
```

---

## Scenario 7 — Constitution gates

Run before any release candidate. These are the automated half of the compliance review and are
not satisfiable by assertion.

### 7a. Principle I — no network from the launcher

With Kestrel running and **no extensions installed**, exercise every capability, then:

```bash
lsof -i -a -p "$(pgrep Kestrel)"
# Expect: no output.
```

**Expect**: zero outbound connections from the launcher process (SC-016). Separating the launcher
PID from extension PIDs is what makes this verifiable at all — it is a benefit of process
isolation, not a coincidence.

### 7b. Principle II — budgets have not regressed

```bash
cargo bench -p kestrel-bench
```

**Expect**: every budget in [plan.md](./plan.md) still met. A regression is a defect, not a
follow-up ticket.

### 7c. Principle III — keyboard completeness

Walk every shipped capability using the keyboard alone, with the trackpad physically unavailable.
**Expect**: no capability is unreachable. A mouse-only path means the feature is not done (FR-007).

### 7d. Principle V — zero-permission usefulness

On a clean account with nothing granted:
**Expect**: summon, search, launch and calculate all work; every other feature is clearly marked
unavailable with a route to enable it — never silently broken, never prompting repeatedly.

### 7e. Build hygiene

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

**Expect**: all clean in a single run. No suppressed warnings, no skipped tests, no `#[ignore]`
added to make a run green.

---

## The 14-day trial (SC-013)

The scenarios above prove the features work. SC-013 is the criterion that decides whether the
project succeeded.

Use Kestrel as your only launcher for 14 days. Keep a note of every moment you fall back to the
previous tool, and what you were trying to do.

**Expect**: zero fallbacks for anything covered by Stories P1 through P6.

A fallback is the most valuable bug report this project can produce — it marks the exact point
where the tool failed its one user. If the list is empty after 14 days, Kestrel is done for v1,
regardless of what remains on any backlog.
