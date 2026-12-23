# Changelog

## 0.3.0 — 2026-12-23

Four changes the owner found by using it, three of which were defects that
could never have worked.

### Favourites

With nothing typed the panel is a shelf rather than a search: pinned items
sit under **Favourites**, the ranker's answer under **Suggestions**. `⌘↩`
toggles the row under the selection. Typing removes the sections — the list
is then an answer to a question, and a heading in the middle of an answer is
noise.

Stored under a kind-prefixed key, so an application and a snippet that share
an identifier cannot pin and unpin each other, and in the order they were
added: a shelf that rearranges itself is one you have to search, which is
what pinning exists to avoid.

### Nothing showed which row was selected

Selection was drawn by calling `setTextColor` on the title field, and a title
is set with `setAttributedStringValue` — an attributed string carries its own
colours, so the field's text colour was never going to reach it. Every row
had rendered identically since the first version that highlighted matches.
The comment above it claimed colour "reads just as clearly at this size" as a
bar would. It read as nothing at all.

A filled rounded bar now, in unemphasised selection grey rather than the
accent: the accent needs white text, and the text here is exactly the thing
that cannot be recoloured.

### The footer announced the past

After pinning it read "Pinned" and stayed. It names what `⌘↩` would do to the
row under the selection now — pin or unpin — and empties when there is
nothing pinnable under it.

### Escape clears before it closes

Wanting a query gone is not the same as being finished, and one key can tell
them apart by whether anything is typed. The same in file search and argument
entry. The confirmation gate keeps its own Escape: a gate needing two presses
to say no is one that says yes by accident.

## 0.2.0 — 2026-12-23

The release where extensions became real, and where nineteen things that
had been built but never called were found and wired up.

### Extensions work end to end

- An extension's **effect** is carried out: `copy-text`, `paste-text`,
  `open-url`, `open-path`, `show-items`, `show-message`. The protocol had
  carried `Response::Effect` since US6 and the launcher answered every one of
  them with "returned nothing usable".
- An extension is **told what to work on**. `params.query` was a hardcoded
  empty string, so a command that acts on text was given none.
- An extension **receives its preferences**. `initialize` was passed an empty
  map, so a declared API key could be prompted for, stored in the Keychain,
  and still never reach the process that needed it.
- A preference **can be supplied**, by `kestrel extension set` or in the
  Extensions tab. Nothing could set one before.
- An extension's **icon** is shown. The manifest field had never been read.

### Acting on what is selected

Select text anywhere, summon, run a command, read the answer, then decide:
`⌘V` replaces the selection, `⌘C` copies it. The selection is read through
Accessibility rather than by sending `⌘C` and reading what lands, which would
destroy whatever was on the pasteboard.

### File search

`spotlight.rs` had the whole implementation and no caller. It is a mode now,
entered by a command, with its empty states saying what to do rather than
only what happened.

### Fixes worth naming

- **No text field in the application could paste.** An `LSUIElement` app
  draws no menu bar, and AppKit matches `⌘V` against the main menu before
  walking the responder chain. True since the first commit.
- **Text insertion lost whole events.** Synthetic key events carrying a
  unicode string are handed to whatever input method is active, and a
  third-party one swallows them. Insertion goes through the pasteboard now;
  the keystroke path is gone, and with it the risk of splitting a surrogate
  pair across two events.
- **Keyword expansion was silent everywhere.** The event tap sat at the HID
  layer, before the keyboard layout is applied, so every keystroke decoded to
  nothing.
- **File search called a locked folder "no matches".** Spotlight filters by
  the caller's access and the bundle declared no folder usage strings, so
  macOS never asked.
- **The preferences window could not be opened**, then could not be reopened,
  then would not show a setting's current value.
- A result row cut text with no ellipsis; a long answer could not be read at
  all; the panel could not be dragged; clicking away did not close it.

### Known limits

- An extension result's own action cannot be run yet (T149).
- Zero-permission behaviour is argued from construction, not observed: it
  needs an account that has granted nothing (T144).
- `SC-011` fails as written and cannot pass; applications clamp window sizes
  they report as settable (D-26).

## 0.1.0

Initial implementation: launcher, calculation, snippets, window management,
system commands and Quicklinks, extension host.
