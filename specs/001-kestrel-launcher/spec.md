# Feature Specification: Kestrel — Keyboard-First macOS Launcher

**Feature Branch**: `001-kestrel-launcher`

**Created**: 2026-12-22

**Status**: Draft

**Input**: User description: "sử dụng MCP rea và rust-anything, rewrite lại ứng dụng `raycast`, khi tìm hiểu raycast, bỏ qua các tính năng đòi hỏi `pro`, làm các tính năng basic trước."

## Context & Positioning

Kestrel is an **original, independently built** keyboard-first launcher for macOS. It belongs to the same product category as existing launchers (Spotlight, Alfred, Raycast, LaunchBar): a global hotkey summons a single search field, the user types, and a ranked list of actions appears that can be run without touching the mouse.

Raycast's **free tier** is used only as a *functional reference* to decide which capabilities a modern launcher must have and what interoperability formats are worth supporting. Kestrel ships its own product name, its own visual design, its own icon set, its own copy, and its own implementation. No branding, artwork, or code is carried over from any existing launcher.

Capabilities that any reference product gates behind a paid tier are **explicitly out of scope** for this specification: assistant/LLM chat and AI-authored commands, cloud account and cross-device sync, hosted translation, shared team command catalogs, unlimited server-side history retention, and any feature requiring a subscription or hosted backend. Kestrel v1 is a **fully local, account-free, offline-capable** desktop utility.

### Why This Is Worth Building

The user's stated goal is a faster, lighter launcher whose capabilities are not rented. The product bet is that the common daily actions — launch an app, find a file, do a quick calculation, paste something copied earlier, expand a snippet, snap a window, open a frequently used link — can all be delivered in a tool that starts instantly, stays small in memory, and works with no network connection and no sign-in.

---

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Summon and Launch (Priority: P1)

A user working in any application presses a single global hotkey. A search field appears instantly, centered and focused. They type a few characters of an application or file name, see a ranked list of matches, and press Return to open the top match. The window dismisses itself and focus returns to the launched item.

**Why this priority**: This is the irreducible core of the product. Without it there is no launcher. Every other story is an enhancement layered on this same summon-type-act loop. Shipped alone, it already replaces the user's existing launcher for the single most frequent daily action.

**Independent Test**: Install the app, grant the required OS permissions, press the hotkey from within a different application, type three characters of an installed application's name, press Return, and confirm that application comes to the foreground. Repeat with a document file name to confirm file results open in their default handler.

**Acceptance Scenarios**:

1. **Given** the app is running in the background and the user is focused in another application, **When** the user presses the configured global hotkey, **Then** the search window appears, is key/focused, and the text field accepts input without any further click.
2. **Given** the search window is open and empty, **When** the user types characters that fuzzily match an installed application's name, **Then** a ranked result list appears with the best match selected by default.
3. **Given** a result is selected, **When** the user presses Return, **Then** that result's primary action runs, the search window dismisses, and the search field is cleared for the next summon.
4. **Given** the search window is open, **When** the user presses Escape, **Then** the window dismisses without running anything and focus returns to the previously active application.
5. **Given** the user has previously launched an item several times for a given query, **When** they type that same query again, **Then** the previously chosen item ranks above equally-matching alternatives.
6. **Given** a query matches nothing, **When** the user finishes typing, **Then** a clear empty state is shown offering fallback actions (such as searching the web or searching files) rather than a blank list.

---

### User Story 2 - Inline Calculation and Conversion (Priority: P2)

A user needs a quick answer mid-task. They summon the launcher, type an arithmetic expression or a unit conversion, and the answer appears as the top result as they type. Pressing Return copies the result to the clipboard.

**Why this priority**: It is the highest-value, lowest-cost addition after launching. It requires no new permissions, no indexing, and no persistence, yet it removes a frequent context switch to a separate calculator application.

**Independent Test**: Summon the launcher, type an arithmetic expression, and confirm the correct result is displayed as the top result before pressing any action key. Press Return and confirm the result is on the system clipboard.

**Acceptance Scenarios**:

1. **Given** the search window is open, **When** the user types an arithmetic expression using addition, subtraction, multiplication, division, parentheses, and exponentiation, **Then** the evaluated result appears as the top result updated live on each keystroke.
2. **Given** the user types a value with a source unit and a target unit (length, mass, temperature, data size, duration), **When** the expression is complete, **Then** the converted value appears with the target unit shown.
3. **Given** a calculation result is displayed, **When** the user presses Return, **Then** the plain result value is placed on the system clipboard and the window dismisses.
4. **Given** the user types an incomplete or malformed expression, **When** evaluation fails, **Then** no incorrect result is shown and normal search results are displayed instead, with no error dialog interrupting typing.
5. **Given** a calculation produces a very large, very small, or non-finite value, **When** the result is rendered, **Then** it is displayed in a readable form rather than an unbounded digit string.

---

### User Story 3 - Clipboard History (Priority: P3)

Everything the user copies is recorded locally. From a dedicated hotkey or a launcher command, the user browses or searches their recent clipboard entries, previews the selected one, and presses Return to paste it into the application they were working in.

**Why this priority**: Clipboard history is consistently the single most-used utility in this product category after launching, and it is the first story that requires durable local storage — so it establishes the persistence and privacy model the later stories reuse.

**Independent Test**: Copy several distinct pieces of text and an image, open the clipboard history view, confirm all entries are listed newest-first, search for one by content, and paste it into a text editor.

**Acceptance Scenarios**:

1. **Given** the app is running, **When** the user copies text in any application, **Then** a new entry is recorded with its content, source application, and timestamp.
2. **Given** clipboard entries exist, **When** the user opens the clipboard history view, **Then** entries are listed newest-first with a readable preview of each.
3. **Given** the clipboard history view is open, **When** the user types a search term, **Then** the list filters to entries whose text content matches.
4. **Given** an entry is selected, **When** the user presses Return, **Then** that content is placed on the clipboard and pasted into the application that had focus before the launcher was summoned.
5. **Given** the same content is copied twice, **When** the second copy is recorded, **Then** the existing entry is moved to the top rather than duplicated.
6. **Given** the user copies content from an application marked as password-sensitive or content flagged as transient/concealed by the system, **When** that copy occurs, **Then** it is **not** recorded in history.
7. **Given** a stored history, **When** the user invokes the clear-history action and confirms, **Then** all recorded entries are permanently removed from local storage.
8. **Given** the configured retention limit is reached, **When** a new entry is recorded, **Then** the oldest entries beyond the limit are discarded automatically.

---

### User Story 4 - Snippets and Text Expansion (Priority: P4)

The user stores frequently typed blocks of text — an email address, a mailing address, a code template, a standard reply — each with a name and an optional short keyword. They insert a snippet either by finding it in the launcher or by typing its keyword anywhere, which expands in place.

**Why this priority**: High daily time savings and it reuses the storage and paste mechanisms already built for clipboard history, making it cheap once Story 3 exists.

**Independent Test**: Create a snippet with a keyword, type that keyword in a text editor, and confirm it is replaced by the snippet body. Separately, find the same snippet by name in the launcher and confirm it pastes.

**Acceptance Scenarios**:

1. **Given** the snippet manager is open, **When** the user creates a snippet with a name, a body, and a keyword, **Then** it is saved locally and immediately available.
2. **Given** a snippet with a keyword exists, **When** the user types that keyword in any editable text field, **Then** the keyword characters are removed and the snippet body is inserted in their place.
3. **Given** a snippet body contains a supported dynamic placeholder (current date, current time, clipboard content, cursor position marker), **When** the snippet is inserted, **Then** each placeholder is replaced with its resolved value and the cursor is left at the marked position.
4. **Given** the user searches the launcher by a snippet's name, **When** they press Return on the result, **Then** the snippet body is inserted into the previously focused application.
5. **Given** two snippets share the same keyword, **When** the user attempts to save the second one, **Then** the conflict is reported and the save is rejected until the keyword is changed.
6. **Given** keyword expansion is enabled, **When** the user types in a field inside an application the user has excluded, **Then** no expansion occurs in that application.

---

### User Story 5 - Window Management (Priority: P5)

Without reaching for the mouse, the user repositions and resizes the frontmost window to a halves, quarters, thirds, maximize, center, or next-display layout, either from a launcher command or from a dedicated hotkey assigned to that layout.

**Why this priority**: It is a distinct, self-contained capability with its own OS permission, frequently cited as a reason to adopt a launcher, but it is not required for the core loop to be useful.

**Independent Test**: With a window focused and not maximized, invoke the "left half" layout and confirm the window occupies exactly the left half of its display's usable area. Repeat for maximize and for moving to the next display with two displays attached.

**Acceptance Scenarios**:

1. **Given** a resizable window is frontmost, **When** the user invokes a halves/quarters/thirds layout, **Then** the window is moved and resized to that region of the current display's visible area, excluding the menu bar and Dock.
2. **Given** a window has been moved by a layout command, **When** the user invokes the restore action, **Then** the window returns to its position and size from immediately before the first layout command was applied.
3. **Given** two or more displays are connected, **When** the user invokes the next-display action, **Then** the frontmost window moves to the next display and is scaled proportionally to that display's usable area.
4. **Given** the frontmost window belongs to an application that refuses programmatic resizing, **When** a layout command is invoked, **Then** the failure is reported non-intrusively and no other window is modified.
5. **Given** the accessibility permission required for window control has not been granted, **When** the user invokes any layout command, **Then** a clear prompt explains the missing permission and offers a direct route to grant it.

---

### User Story 6 - System Commands and Quicklinks (Priority: P6)

The user runs common system actions (sleep, lock screen, empty trash, toggle dark mode, show/hide hidden files, eject volumes, restart, quit all applications) by name from the launcher. They also define Quicklinks — named, parameterized URLs or file paths — so that typing a short name plus an argument opens a specific destination.

**Why this priority**: Broad convenience that significantly widens the set of tasks the launcher can finish, but every individual command has a workable alternative elsewhere in the OS.

**Independent Test**: Invoke a reversible system command (toggle dark mode) and confirm the system state changed. Create a Quicklink with a query placeholder, invoke it with an argument, and confirm the correct destination opens with the argument substituted.

**Acceptance Scenarios**:

1. **Given** the search window is open, **When** the user types the name of a system command, **Then** it appears as a result and running it performs the system action.
2. **Given** a destructive system command is selected (empty trash, restart, shut down, quit all applications), **When** the user runs it, **Then** an explicit confirmation is required before the action executes.
3. **Given** a Quicklink is defined with a placeholder, **When** the user selects it and types an argument, **Then** the argument is substituted (URL-encoded where the destination is a web address) and the destination opens in its default handler.
4. **Given** a Quicklink has no placeholder, **When** the user presses Return on it, **Then** the destination opens immediately with no argument prompt.
5. **Given** a system command requires a permission that has not been granted, **When** the user runs it, **Then** the missing permission is named and the command does not silently fail.

---

### User Story 7 - Extensions (Priority: P7)

A developer adds new commands to the launcher by writing an extension: a package containing a manifest that declares its commands and a program that produces the results. The user installs an extension from a local folder, its commands appear in search alongside built-ins, and a misbehaving extension cannot hang or crash the launcher.

**Why this priority**: Extensibility is what turns a launcher into a platform, but it is the largest and riskiest surface. It should be built only once the built-in loop is proven, and v1 only needs local installation — a hosted store is out of scope.

**Independent Test**: Place a sample extension in a local folder, install it through the launcher, confirm its declared commands appear in search, run one and confirm it renders its results. Then install an extension that deliberately hangs and confirm the launcher stays responsive and reports the failure.

**Acceptance Scenarios**:

1. **Given** a valid extension folder, **When** the user installs it, **Then** its declared commands become searchable and are visually attributed to that extension.
2. **Given** an extension command is run, **When** it returns a list of results, **Then** those results render in the standard result list and support the standard action keys.
3. **Given** an extension declares user-configurable preferences, **When** the user first runs a command requiring a required preference, **Then** they are prompted to supply it and the value is stored locally for subsequent runs.
4. **Given** an extension declares a preference marked as secret, **When** that value is stored, **Then** it is held in the OS secure credential store and never written to plain-text configuration or logs.
5. **Given** an extension fails, hangs beyond its time budget, or crashes, **When** that happens, **Then** the launcher remains responsive, the failing command reports an actionable error, and other extensions are unaffected.
6. **Given** an extension is uninstalled, **When** the user confirms, **Then** its commands disappear from search and its stored preferences and cached data are removed.
7. **Given** an extension manifest is malformed or declares an unsupported schema version, **When** installation is attempted, **Then** installation is refused with a message naming the specific problem.

---

### Edge Cases

**Summon and input**
- The hotkey is pressed while the search window is already open → the window toggles closed rather than re-opening.
- The hotkey conflicts with a hotkey already claimed by the OS or another application → the conflict is detected at assignment time and the user is told which binding failed.
- The hotkey is pressed while a full-screen application is frontmost → the window appears over the full-screen space without forcing a space switch.
- The hotkey is pressed during a screen-recording or presentation mode → the launcher still functions normally; no special-casing is promised.
- The user types faster than results can be computed → the displayed list always corresponds to the final query, never to a stale intermediate query.
- A non-Latin input method is active and composition is in progress → results update only on committed text, not on in-progress composition.

**Permissions and first run**
- Accessibility, Input Monitoring, Full Disk Access, or Automation permission is missing or revoked mid-session → affected features degrade individually with a named prompt; unaffected features keep working.
- The user denies a permission permanently → the dependent commands are hidden or clearly marked unavailable rather than failing silently on each invocation.
- First launch with no permissions at all → the launcher still provides application launching and calculation.

**Data and storage**
- The local data store is corrupted, truncated, or written by a newer app version → the app starts with an empty, recoverable state and reports what was lost rather than refusing to start.
- The disk is full when recording clipboard history → recording is paused, the user is notified once, and the app does not crash or block.
- A clipboard entry is extremely large (large image or multi-megabyte text) → it is either truncated to a documented limit or skipped, and this is visible in the entry's preview.
- Two instances of the app are launched → the second instance surfaces the first and exits rather than competing for the hotkey and the data store.

**Environment**
- Displays are connected, disconnected, or rearranged while the launcher is open → layouts and window placement use the current display configuration on the next command.
- The system locale uses comma as a decimal separator → calculations accept and render numbers according to the active locale without ambiguity against argument separators.
- The system goes to sleep and wakes → the global hotkey still works without restarting the app.
- The system clock changes or crosses a daylight-saving boundary → timestamp ordering of history entries remains monotonic and correct.
- An application is installed, updated, moved, or deleted while the app is running → search results reflect the change without requiring a restart.

**Extensions**
- An extension requests network access while offline → the command reports the failure without blocking the launcher.
- An extension produces an unbounded number of results → the result list is capped at a documented limit.
- Two extensions declare commands with identical names → both remain reachable and are disambiguated by their extension attribution.

---

## Requirements *(mandatory)*

### Functional Requirements

**Core interaction**
- **FR-001**: System MUST run as a background agent with no Dock icon and no window visible until summoned.
- **FR-002**: System MUST register a user-configurable global hotkey that summons the search window from any application, including over full-screen applications.
- **FR-003**: System MUST present the search window already focused and accepting keystrokes, requiring no mouse interaction to begin typing.
- **FR-004**: System MUST dismiss the search window on Escape, on loss of focus, and after an action is run, and MUST restore focus to the application that was frontmost before the summon.
- **FR-005**: System MUST clear the previous query on each new summon by default, with a user preference to retain it.
- **FR-006**: Users MUST be able to navigate results with arrow keys, run the primary action with Return, and open a secondary action menu for the selected result.
- **FR-007**: System MUST be fully operable by keyboard alone for every capability described in this specification.
- **FR-008**: System MUST display an informative empty state offering fallback actions when a query returns no results.

**Search and ranking**
- **FR-009**: System MUST match queries against applications, built-in commands, Quicklinks, snippets, and installed extension commands using subsequence/fuzzy matching, not prefix-only matching.
- **FR-010**: System MUST rank results by combining match quality with the user's own frequency and recency of selecting that result for similar queries.
- **FR-011**: System MUST allow the user to assign a per-result alias so that typing the alias ranks that result first.
- **FR-012**: System MUST discover installed applications from the standard system and user application locations and MUST reflect installs, moves, and removals without requiring a restart.
- **FR-013**: System MUST offer file search as a distinct, explicitly invoked mode so that file results never crowd out application and command results in the default query.
- **FR-014**: System MUST allow the user to exclude specified folders and applications from search results.
- **FR-015**: System MUST return the first page of results for any query within the latency budget defined in Success Criteria, including on first use after launch.

**Calculation**
- **FR-016**: System MUST evaluate arithmetic expressions (the four basic operations, parentheses, exponentiation, percentages) live as the user types.
- **FR-017**: System MUST convert between units within length, mass, temperature, data size, and duration families.
- **FR-018**: System MUST copy the plain evaluated result to the clipboard when the user runs the calculation result.
- **FR-019**: System MUST silently fall back to normal search results when an expression is incomplete or invalid, never showing an incorrect result and never interrupting typing with an error dialog.

**Clipboard history**
- **FR-020**: System MUST record text and image clipboard contents, with the source application and a timestamp, while the app is running.
- **FR-021**: System MUST NOT record clipboard content that the system or source application marks as concealed, transient, or password-manager originated.
- **FR-022**: Users MUST be able to browse, full-text search, preview, pin, delete individually, and bulk-clear clipboard entries.
- **FR-023**: System MUST move a re-copied identical entry to the top of the history rather than creating a duplicate.
- **FR-024**: System MUST paste the selected entry into the application that had focus before the launcher was summoned.
- **FR-025**: System MUST enforce a user-configurable retention policy by entry count and by age, discarding the oldest entries when the limit is exceeded, and MUST allow the user to disable recording entirely.
- **FR-026**: System MUST store clipboard history only on the local device, with no network transmission under any circumstance.

**Snippets**
- **FR-027**: Users MUST be able to create, edit, organize, duplicate, and delete named snippets with a text body.
- **FR-028**: System MUST support inserting a snippet by selecting it in the launcher.
- **FR-029**: System MUST support expanding a snippet in place when the user types its assigned keyword in an editable field, removing the typed keyword.
- **FR-030**: System MUST resolve dynamic placeholders in snippet bodies for current date, current time, current clipboard content, and final cursor position.
- **FR-031**: System MUST reject a snippet keyword that duplicates an existing keyword and MUST report the conflict.
- **FR-032**: Users MUST be able to disable keyword expansion globally and to exclude specific applications from expansion.

**Window management**
- **FR-033**: System MUST reposition and resize the frontmost window to left/right halves, four quarters, left/center/right thirds and two-thirds, maximize, center, and reasonable-size layouts.
- **FR-034**: System MUST compute layouts against the current display's visible area, excluding the menu bar and the Dock.
- **FR-035**: System MUST move the frontmost window between displays and scale it proportionally to the destination display's usable area.
- **FR-036**: System MUST restore the frontmost window to its pre-layout position and size via an explicit restore action.
- **FR-037**: Users MUST be able to bind an individual global hotkey to any individual layout.
- **FR-038**: System MUST report non-intrusively when a window cannot be moved or resized and MUST NOT modify any other window as a side effect.

**System commands and Quicklinks**
- **FR-039**: System MUST provide named commands for common system actions including sleep, lock screen, empty trash, toggle appearance mode, toggle hidden file visibility, eject removable volumes, restart, shut down, and quit all applications.
- **FR-040**: System MUST require explicit confirmation before running any destructive or session-ending system command.
- **FR-041**: Users MUST be able to define Quicklinks consisting of a name, a destination (web address or file path), and an optional argument placeholder.
- **FR-042**: System MUST substitute the user-supplied argument into a Quicklink destination, applying correct encoding for web destinations, and open it with the system default handler.

**Extensions**
- **FR-043**: System MUST define a documented extension package format consisting of a manifest declaring the extension's identity, its commands, and its user preferences, plus the executable payload.
- **FR-044**: Users MUST be able to install an extension from a local folder, list installed extensions, disable one without uninstalling, and uninstall one completely.
- **FR-045**: System MUST surface installed extension commands in search alongside built-in commands, visually attributed to their extension.
- **FR-046**: System MUST run each extension in isolation from the launcher process such that an extension crash, hang, or memory exhaustion cannot crash or freeze the launcher.
- **FR-047**: System MUST terminate any extension command that exceeds its execution time budget and report an actionable error.
- **FR-048**: System MUST prompt for required extension preferences on first use and persist them locally per extension.
- **FR-049**: System MUST store extension preferences marked as secret in the operating system's secure credential store, never in plain-text configuration files or logs.
- **FR-050**: System MUST refuse to install an extension whose manifest is malformed or declares an unsupported schema version, naming the specific problem.
- **FR-051**: System MUST remove an uninstalled extension's commands, stored preferences, and cached data.
- **FR-052**: System MUST expose exactly one extension API, native to Kestrel and defined by this project. It MUST be language-agnostic: an extension is an executable that exchanges messages with the launcher over a documented protocol, so that an extension may be written in any language capable of speaking it.
- **FR-052a**: System MUST NOT load, emulate, or provide a compatibility layer for any third-party launcher's extension API. Extensions written for other launchers are explicitly unsupported.
- **FR-052b**: The extension protocol MUST be versioned, and the launcher MUST refuse an extension declaring a protocol version it does not support, naming the supported range.

**Configuration, data, and privacy**
- **FR-053**: System MUST provide a preferences surface for the global hotkey, per-layout hotkeys, appearance, result limits, clipboard retention, snippet expansion, excluded applications and folders, and extension management.
- **FR-054**: System MUST persist all user data — preferences, clipboard history, snippets, Quicklinks, aliases, usage ranking — on the local device only.
- **FR-055**: System MUST operate with full functionality while offline and MUST NOT require an account, sign-in, or any network call for any capability in this specification.
- **FR-056**: System MUST NOT transmit queries, clipboard contents, snippet contents, file names, or usage data off the device; any network traffic may originate only from an explicitly user-installed extension.
- **FR-057**: Users MUST be able to export their snippets and Quicklinks to a portable file and re-import them, so their data is never trapped in the application.
- **FR-058**: System MUST request each OS permission only at the point a dependent feature is first used, explaining what the permission enables, and MUST degrade that feature individually if the permission is denied.
- **FR-059**: System MUST start automatically at login when the user enables that option, and MUST be fully usable within the cold-start budget defined in Success Criteria.
- **FR-060**: System MUST update itself through a user-initiated or user-approved mechanism, and MUST NOT ship an auto-update path that bypasses user consent.

**Scope exclusions (negative requirements)**
- **FR-061**: System MUST NOT include any assistant/LLM chat, AI-authored commands, or AI-driven search within this specification's scope.
- **FR-062**: System MUST NOT include any cloud account, cross-device synchronization, hosted backend, or team/shared command catalog within this specification's scope.
- **FR-063**: System MUST NOT reproduce any third-party launcher's product name, icon, artwork, visual design, or copy; all user-facing identity and presentation MUST be original to Kestrel.
- **FR-064**: System MUST NOT reimplement, embed, or claim compatibility with any third-party launcher's extension API or component library (see FR-052a).

### Key Entities

- **Command**: A named, runnable unit shown in search results. Has a title, a subtitle, an icon, an owning source (built-in, Quicklink, snippet, or extension), a primary action, and zero or more secondary actions.
- **Searchable Item**: Anything the ranker can return — an application, a file, or a Command. Carries the text used for matching and the attributes used for display.
- **Usage Record**: The per-query, per-item selection history that drives frequency-and-recency ranking. Local, resettable by the user.
- **Alias**: A user-chosen short string that pins a specific Searchable Item to the top of results for that string.
- **Clipboard Entry**: A captured clipboard payload with its content (text or image), content type, source application, creation timestamp, pinned flag, and size.
- **Snippet**: A named reusable text body with an optional expansion keyword, optional dynamic placeholders, and an optional grouping label.
- **Quicklink**: A named destination (web address or file path) with an optional argument placeholder and an optional preferred opening application.
- **Window Layout**: A named target geometry (halves, quarters, thirds, maximize, center, next display) expressed relative to a display's usable area, plus the saved pre-layout geometry used for restore.
- **Hotkey Binding**: The association between a key combination and either the global summon or a specific Command or Layout. Must be unique within the application and must detect conflicts with the OS.
- **Extension**: An installed package with an identity, a schema version, a declared command list, a declared preference list, an enabled/disabled state, and an isolated execution context.
- **Extension Preference**: A typed, per-extension configuration value with a name, a requiredness flag, a default, and a secret flag that routes storage to the OS credential store.
- **Preference Set**: The user's global configuration, versioned so that a future version can migrate it without data loss.

---

## Success Criteria *(mandatory)*

### Measurable Outcomes

**Speed — the product's primary differentiator**
- **SC-001**: From pressing the global hotkey to the search field being visible and accepting keystrokes takes under 100 ms at the 95th percentile, measured on a machine that has been running for at least one hour with the launcher idle.
- **SC-002**: From the final keystroke of a query to the ranked result list being displayed takes under 50 ms at the 95th percentile for a library of at least 300 installed applications and 100 installed commands.
- **SC-003**: From a cold launch (first start after login) to the launcher being able to serve its first query takes under 1 second.
- **SC-004**: A calculation result updates within one display frame of the keystroke that completes a valid expression, so users perceive no lag while typing.

**Footprint — the product must be invisible when not in use**
- **SC-005**: While idle in the background with no window open, the launcher consumes under 1% of a single CPU core averaged over 10 minutes.
- **SC-006**: While idle with a clipboard history of 1,000 entries, resident memory stays under 150 MB.
- **SC-007**: Enabling start-at-login adds no more than 1 second to the user's perceived login-to-usable-desktop time.

**Task completion — the capabilities must actually work**

*Measured by the owner against their own real daily usage over a 14-day trial period, not by user studies. This is a single-user project; a criterion that needs a test panel cannot be verified and therefore is not written here.*

- **SC-008**: Across the owner's 30 most-frequently-launched applications, each is reachable as the top-ranked result by typing at most 4 characters, with no mouse interaction.
- **SC-009**: Retrieving and pasting a specific clipboard entry copied earlier in the same session takes under 10 seconds end-to-end, hotkey to paste, in 9 of 10 timed attempts.
- **SC-010**: Creating a new snippet and successfully expanding it by keyword takes under 3 minutes on the first attempt, without reading implementation code.
- **SC-011**: Window layout commands place the window within 1 point of the mathematically correct target region for 100% of resizable windows across the 20 applications the owner uses most.
- **SC-012**: Using only the written extension protocol documentation, a working extension that returns a result list can be built, installed, and run in under 30 minutes, verified by the owner against the documentation as written rather than against their memory of the implementation.
- **SC-013**: After the 14-day trial, Kestrel has replaced the owner's previous launcher for the daily tasks covered by Stories P1 through P6, with no task requiring a fallback to the old tool.

**Reliability and trust**
- **SC-014**: The launcher survives 7 consecutive days of normal use, including at least 10 sleep/wake cycles and at least 3 display reconfigurations, with zero crashes and with the global hotkey continuing to respond.
- **SC-015**: 100% of extension crashes, hangs, and time-budget overruns leave the launcher responsive, verified by a deliberately misbehaving test extension.
- **SC-016**: Across a full feature exercise of every capability in this specification, zero outbound network connections originate from the launcher itself, verified by network monitoring.
- **SC-017**: 100% of clipboard copies originating from a password manager or marked concealed by the system are absent from recorded history, verified against every password manager the owner actually uses.
- **SC-018**: After a forced termination mid-write, the launcher restarts successfully and loses at most the single in-flight record, in 100% of 50 trials.

**Scope discipline**
- **SC-019**: 100% of capabilities shipped in v1 are usable with no account and no network connection.
- **SC-020**: Zero v1 capabilities depend on a paid tier, subscription, or hosted service.

---

## Assumptions

**Platform and environment**
- Target platform is macOS on both Apple Silicon and Intel, distributed as a universal application; no Windows, Linux, iOS, or web client is in scope.
- Minimum supported macOS version is the current release and the two preceding major releases at the time of v1 development.
- Single local user per installation; no multi-user profiles, no role or permission model, and therefore no authentication within the application.
- The user is willing to grant Accessibility and Input Monitoring permissions; features depending on them are expected to degrade individually rather than block the product when those permissions are denied.
- File search relies on the operating system's existing file index rather than the launcher maintaining its own full-disk index. This keeps footprint low and avoids duplicating a system service; the tradeoff is that search quality is bounded by that index and files excluded from it are not findable.

**Scope boundaries chosen as defaults**
- v1 ships the capabilities in Stories P1 through P6; the extension platform (P7) is specified here so the architecture accommodates it, but it may land in a later milestone without invalidating this specification.
- Extension distribution in v1 is local-folder installation only. A hosted extension store, remote discovery, and automatic extension updates are out of scope.
- The extension platform is native-only (FR-052). Kestrel defines its own language-agnostic protocol; no third-party launcher's extension ecosystem is supported, and no JavaScript or Node runtime is assumed to be embedded. The accepted tradeoff is that the extension catalog starts empty and grows only from extensions written for Kestrel, in exchange for a far smaller v1, no third-party API surface to track, and no dependency on another vendor's developer terms.
- Clipboard history defaults to text and image content with a 30-day / 1,000-entry retention limit, both user-adjustable; file-reference and rich-document clipboard types are out of scope for v1.
- Unit conversion covers length, mass, temperature, data size, and duration. Live currency conversion is out of scope because it requires a network service, which conflicts with the offline-only requirement.
- Themes and appearance are limited to following the system light/dark setting plus a small set of built-in presets; a full user-authored theming system is out of scope for v1.
- Calendar integration, email integration, note-taking, and screenshot tooling are out of scope for v1.

**Project nature**
- Kestrel is a **personal project built by one person for their own daily use**. There is no customer, no release schedule, no support obligation, and no user base beyond the owner. Success criteria are therefore written to be verifiable by the owner alone; any criterion that would require a test panel, a beta cohort, or analytics is out of scope by construction.
- There is no public distribution in scope. No App Store submission, no download page, no marketing site, no crash-reporting or telemetry backend. The owner installs the application on their own machines.
- Because distribution is private, code signing and notarization are treated as a local convenience problem rather than a product requirement.

**Legal and product identity**
- Kestrel is an original product, named by its owner. Because there is no public release in scope, no trademark clearance is required; a clearance check becomes necessary only if the project is ever published.
- Existing launchers are studied only to determine *what capabilities* a modern launcher needs and *what interchange formats* are worth supporting. No name, icon, artwork, visual design, copy, or code is reproduced from any of them.
- Any study of a third-party shipped application is performed on a legitimately obtained copy, limited to observable behavior and published formats, for interoperability and feature-scoping purposes only. The output of that study is a requirements list, not transferred implementation.
- No compatibility layer for a third-party extension API is in scope (FR-052a, FR-064), so no third-party developer terms or API licensing review is a prerequisite for this specification. If that decision is ever revisited, such a review becomes mandatory before any commitment.

**Development approach (informational — belongs to the implementation plan, not to these requirements)**
- The user has directed that the REA tooling be used for the artifact- and behavior-study phase, and that the rust-anything tooling be used for the record-port-diff-gate workflow when any reference logic is translated. These are process constraints on *how* the team works. They impose no requirement on the shipped product and no requirement here depends on them.

## Dependencies

- **Operating system services**: application discovery locations, the system file index, the system clipboard and its privacy markers, the accessibility API for window control and text insertion, the global hotkey registration mechanism, and the secure credential store.
- **User-granted permissions**: Accessibility (window management, text insertion), Input Monitoring (keyword expansion, global hotkeys), Full Disk Access (file search coverage), and Automation (a subset of system commands). Each gates specific features only.
- **No third-party hosted service** is a dependency for any v1 capability. This is a hard constraint, not a preference.
