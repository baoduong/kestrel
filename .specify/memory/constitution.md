# Kestrel Constitution

Kestrel is a keyboard-first macOS launcher, built by one person for their own daily use.
This constitution records the decisions that are not open for renegotiation during
implementation. Everything else is a judgment call to be made in the plan or in the code.

## Core Principles

### I. Local-Only, Account-Free (NON-NEGOTIABLE)

Kestrel MUST function completely with no network connection, no account, and no sign-in.
All user data — preferences, snippets, Quicklinks, aliases, and usage ranking — MUST be
stored only on the local device. Kestrel MUST NOT transmit queries, clipboard contents,
snippet contents, file names, or usage data off the device. Kestrel
MUST NOT contain telemetry, analytics, or a crash-reporting backend. The only permissible
source of network traffic is an extension the owner explicitly installed, and such traffic
MUST be attributable to that extension rather than to the launcher.

Rationale: The product's reason to exist is a launcher whose capabilities are neither
rented nor surveilled. A single exception here destroys that, and exceptions of this kind
are never added deliberately — they arrive as a convenience inside an unrelated change.
Making the rule absolute means any outbound socket in the launcher process is a bug by
definition, detectable without argument.

### II. Latency Is a Feature, Not an Optimization (NON-NEGOTIABLE)

The budgets in Performance Budgets and Quality Gates are requirements, not aspirations. A
change that pushes any budget out of range is a defect and MUST NOT be merged on the
argument that it will be optimized later. Work not required to answer the current keystroke
MUST be kept off the interaction path. When a feature cannot be delivered within budget,
the feature is cut or redesigned — the budget is not raised.

Rationale: Every launcher in this category is functionally adequate; they are chosen or
abandoned on how they feel under the fingers. Perceived speed cannot be retrofitted,
because it is a property of the architecture rather than of a hot loop. Treating budgets as
negotiable is how a fast tool becomes a slow one, one defensible 20 ms at a time.

### III. Keyboard-Complete

Every capability Kestrel ships MUST be fully reachable and operable by keyboard alone. A
feature whose only path runs through a mouse click is incomplete and MUST NOT ship. Pointer
interaction MAY exist as a convenience, never as the sole route to an action.

Rationale: This is the entire premise of the product category. A mouse-only path is not a
minor gap; it is an admission that the feature was not designed for the tool it lives in.

### IV. Original Work (NON-NEGOTIABLE)

Kestrel is an original product. Its name, icon, artwork, visual design, interface copy, and
implementation MUST be its own. Kestrel MUST NOT reproduce any third-party launcher's
branding or presentation, MUST NOT incorporate decompiled or transcribed third-party code,
and MUST NOT reimplement, embed, or claim compatibility with any third-party launcher's
extension API or component library.

Study of a third-party application is permitted only on a legitimately obtained copy,
limited to observable behavior and published formats, and only to decide *what capability*
Kestrel needs. The permitted output of such study is a requirements statement. Transferring
implementation, interface text, or assets is not permitted, and that distinction MUST be
stated explicitly in any artifact recording such study.

Rationale: Functional ideas — fuzzy search, text expansion, window snapping — belong to
no one, and building them is legitimate. Names, artwork, interface expression, and code do
belong to someone. Keeping those two categories separate in writing is what keeps the
project defensible, and it costs nothing when stated up front.

### V. Permission Denial Degrades One Feature, Never the Product

Each operating-system permission MUST be requested at the moment a dependent feature is
first used, with an explanation of what it enables. Denial MUST disable only the features
depending on it; every unaffected capability MUST continue to work. A denied permission
MUST surface as a named, actionable state — never as a silent failure, and never as a
repeated prompt on every invocation. Kestrel MUST remain useful for application launching
and calculation with no permissions granted at all.

Rationale: The permissions this product needs are exactly the ones a cautious user is most
reluctant to grant. A launcher that is useless until it has Accessibility and Input
Monitoring is a launcher that gets uninstalled during setup.

### VI. Extensions Cannot Take Down the Launcher (NON-NEGOTIABLE)

Every extension MUST execute in isolation from the launcher process. An extension that
crashes, hangs, violates the protocol, or exceeds its CPU or wall-clock budget MUST leave
the launcher responsive, MUST NOT affect any other extension, and MUST surface an
actionable error on the command that failed.

Extension memory growth MUST be monitored, and an extension exceeding its memory budget
MUST be terminated within one sampling interval. Kestrel guarantees **detection and
termination, not prevention**: macOS offers no hard memory limit for a child process. This
is measured, not assumed — spike S-05 found that `setrlimit(RLIMIT_AS, …)` fails outright
with `EINVAL`, that the default limit is unbounded and cannot be lowered, and that a child
told to cap itself at 64 MiB went on to allocate and touch 256 MiB. The replacement
mechanism was confirmed in the same run: `proc_pid_rusage` reports a child's physical
footprint accurately enough to drive the watchdog.

Extension preferences marked secret MUST be stored in the operating system's secure
credential store and MUST NOT appear in configuration files or logs. The extension protocol
MUST be versioned, and an extension declaring an unsupported version MUST be refused with
the supported range named.

Isolation here is a **stability** boundary, not a **security** boundary. An extension runs
with the owner's full privileges. The trust decision is made once, at install time, when
the manifest and its declarations are shown. Nothing in this principle should be read as
protection against a hostile extension.

Rationale: The moment third-party code shares the launcher's process, the launcher's
reliability becomes a property of code nobody reviewed. Isolation is cheap to design in and
effectively impossible to retrofit. The memory wording is deliberately narrower than the
rest: a constitution that asserts an unenforceable guarantee is worse than one that states
the real boundary, because the first invites code written as though the guarantee held.

### VII. Owner-Verifiable, Owner-Sized

Kestrel has one developer and one user. Every success criterion MUST be verifiable by the
owner alone; a criterion requiring a test panel, a beta cohort, or analytics is out of scope
by construction. Scope decisions MUST favor the smaller option: no abstraction without a
second concrete caller, no configuration surface for a preference the owner does not hold,
no infrastructure for a user base that does not exist. Public distribution, store
submission, and marketing are out of scope; signing and notarization are a local
installation convenience, not a product requirement.

Rationale: The most likely way this project fails is not a technical defect — it is the
owner building a product org's worth of scaffolding for an audience of one and losing
interest before the launcher is usable. Shipping the daily-use loop beats shipping a
platform.

## Performance Budgets and Quality Gates

These budgets are the operative form of Principle II. They are measured on a machine that
has been running at least one hour with Kestrel idle, against a library of at least 300
installed applications and 100 installed commands.

| Budget | Limit | Measured at |
| --- | --- | --- |
| Hotkey to search field accepting input | < 100 ms (p95) | Every release candidate |
| Final keystroke to ranked results displayed | < 50 ms (p95) | Every release candidate |
| Cold launch to able to serve first query | < 1 s | Every release candidate |
| Idle CPU, no window open | < 1% of one core over 10 min | Every release candidate |
| Idle resident memory, full corpus loaded | < 150 MB | Every release candidate |

Quality gates that MUST hold before any change is considered done:

- The change builds with no new warnings, and the project's linter and formatter pass.
- Tests covering the changed behavior pass in a single run. A test that passes by timing
  luck is a defect: fixed sleeps and polling delays are forbidden unless elapsed time is
  itself the behavior under test. Async behavior is verified by subscribing to the exact
  event or state change before triggering the action, then awaiting it with a bounded
  timeout.
- No budget in the table above has regressed.
- No outbound network connection originates from the launcher process during a full
  exercise of the changed feature (Principle I), verified by network monitoring at least
  once per release candidate.
- No secret preference value, snippet body, or clipboard content appears in the log file,
  verified by searching the log after exercising the changed feature.
- A deliberately misbehaving test extension leaves the launcher responsive (Principle VI).
  The suite MUST also assert the documented limitations rather than skip them: a child that
  detaches from its process group survives, and a memory flood is terminated rather than
  prevented. A suite that quietly omits these would let the project believe it holds
  guarantees it does not.

Failing tests MUST NOT be deleted, skipped, or made to pass by weakening the assertion.
Type errors and lint failures MUST NOT be suppressed. Where a check genuinely does not
apply, the exemption is recorded in the plan with its reason, not applied silently in code.

## Development Workflow

Kestrel is developed through the Spec Kit flow: `/speckit.specify` establishes what is being
built and why, `/speckit.plan` decides how, `/speckit.tasks` decomposes it, and
`/speckit.implement` executes. Specifications state capabilities and outcomes; technology
choices belong to the plan. A requirement naming a language, framework, or library has
leaked an implementation detail and MUST be rewritten.

User stories in a specification MUST be prioritized and independently testable, so that any
single story can be built, verified, and used on its own. The P1 story is always the slice
delivering standalone value — for Kestrel v1 that is summon-type-launch.

Tooling constraints the owner has set:

- **REA** is used for the artifact- and behavior-study phase against legitimately obtained
  copies of reference applications. Its permitted output is a requirements statement
  (Principle IV). It does not produce shippable code, and no artifact derived from it may
  carry third-party implementation into this repository.
- **rust-anything** is used only where reference logic is actually being translated, and
  then its full discipline applies: record the original's behavior, port, diff against the
  recording, and gate before the port is considered done. A port is never marked complete on
  a passing build alone. Where there is no existing implementation to port, this tool has no
  input and MUST NOT be invoked for its own sake.

Commit discipline: commits are made only when the owner asks for them. Commit messages
describe the change and MUST NOT carry AI attribution trailers or co-author lines.

## Governance

This constitution supersedes convenience, habit, and in-the-moment preference. Where a plan,
a task, or a review conflicts with a principle here, the principle wins or the constitution
is amended first — not after.

**Amendment procedure.** An amendment is proposed by editing this file through
`/speckit.constitution`, with the Sync Impact Report at the top recording what changed and
why. The owner is the sole ratifying authority. An amendment that removes or weakens a
principle marked NON-NEGOTIABLE MUST state, in that report, what changed about the project
to justify it; "it was inconvenient during implementation" is not such a justification.

**Versioning policy.** This document is versioned MAJOR.MINOR.PATCH:

- **MAJOR** — a principle is removed, or redefined so as to permit something it previously
  forbade.
- **MINOR** — a principle or governance section is added, or existing guidance is materially
  expanded.
- **PATCH** — clarification, wording, or formatting with no change in meaning.

**Compliance review.** This project has one developer, so review is self-review, and
self-review is weak by default. It is made concrete by requiring that every plan produced by
`/speckit.plan` include an explicit check against each principle in this document, naming
either compliance or a justified exemption. An unjustified conflict blocks the plan. The
quality gates above are the automated half of this review and are not waivable by assertion
— a gate is satisfied by a run, not by an opinion that it would pass.

**Version**: 1.1.0 | **Ratified**: 2026-12-22 | **Last Amended**: 2026-12-22
