# Phase 1 Data Model: Kestrel

**Feature**: [spec.md](./spec.md) | **Plan**: [plan.md](./plan.md) | **Research**: [research.md](./research.md)
**Date**: 2026-12-22

Expands the twelve key entities named in the spec into fields, relationships, validation rules and
state transitions. Storage decisions come from [D-12](./research.md): SQLite in WAL mode with
`synchronous=NORMAL`, one transaction per record, image payloads as content-addressed files on
disk.

## Storage layout

```text
~/Library/Application Support/Kestrel/
├── kestrel.db                 # SQLite, WAL mode
├── kestrel.db-wal
├── kestrel.db-shm
└── icons/<bundle-id>.png      # cached application icons
```

Secrets never appear here. Extension preferences marked `secret` go to the macOS Keychain under
service name `com.kestrel.ext.<extension_id>` (FR-049, [D-08](./research.md)).

### Durability rule

Every write is a single transaction. A forced kill mid-write loses at most the in-flight record
(SC-018). Every value is text; there is no binary payload store, so there is no file-plus-row
ordering hazard to manage.

### Schema versioning

A `schema_version` row in `meta` gates migrations. A database written by a newer Kestrel than the
running binary is refused with a named error; the app then starts on an empty, recoverable state
rather than failing to launch (spec edge case: *"written by a newer app version"*).

---

## In-memory entities (not persisted)

### SearchableItem

The unified thing the matcher ranks. Built at startup and maintained live; never written to disk.

| Field | Type | Notes |
| --- | --- | --- |
| `id` | `ItemId` | Stable identity. Enum: `App(bundle_id)`, `Command(cmd_id)`, `Snippet(uuid)`, `Quicklink(uuid)`, `File(path)`, `Extension(ext_id, cmd_id)` |
| `title` | `String` | Primary match text |
| `subtitle` | `Option<String>` | Shown but not matched |
| `keywords` | `Vec<String>` | Additional match text (e.g. an app's bundle name as well as display name) |
| `icon` | `IconRef` | `BundlePath`, `CachedFile`, `SystemSymbol`, or `ExtensionProvided` |
| `source` | `ItemSource` | Which subsystem owns it; drives attribution in the UI (FR-045) |
| `actions` | `Vec<Action>` | First is primary (Return); rest populate the action menu (FR-006) |

**Validation**: `title` non-empty. `id` unique within the corpus — two extensions declaring the
same command name remain distinct because `ItemId::Extension` carries `ext_id` (spec edge case:
*"two extensions declare commands with identical names"*).

**Lifecycle**: rebuilt incrementally. FSEvents on the bundle directories adds/removes `App` items
without a restart (FR-012). Snippet, Quicklink and alias edits update their items immediately.

### MatchResult

Produced per keystroke, discarded on the next. Never stored.

| Field | Type | Notes |
| --- | --- | --- |
| `item_id` | `ItemId` | |
| `tier` | `MatchTier` | `Exact` > `Alias` > `Prefix` > `WordBoundary` > `Scattered`. Compared **before** score ([D-11](./research.md)) |
| `score` | `f32` | Raw matcher score |
| `final_score` | `f32` | After frecency weighting |
| `indices` | `Vec<u32>` | Matched character positions, for highlighting |

**Ordering rule**: sort by `tier` first, then `final_score` descending, then `title` ascending for
a stable tie-break. Tier-before-score is what prevents a heavily-used weak match from displacing an
exact match.

---

## Persisted entities

### UsageRecord — table `usage`

Drives frecency ranking (FR-010).

| Column | Type | Constraints |
| --- | --- | --- |
| `item_id` | TEXT | PK part 1. Serialized `ItemId` |
| `query` | TEXT | PK part 2. `''` for the global record |
| `score` | REAL | NOT NULL, ≥ 0 |
| `last_used_at` | INTEGER | NOT NULL, unix seconds |

Primary key `(item_id, query)`. Index on `query`.

**Two records per selection.** One with `query = ''` (global frecency), one with the exact query
string (the per-query override). The override is what makes Story P1 acceptance scenario 5 work —
typing the same query again ranks the previously chosen item first, regardless of global usage.

**Update rule** — lazy decay, O(1), no aging sweep ([D-11](./research.md)):

```
elapsed   = now - last_used_at
score     = score * 2^(-elapsed / HALF_LIFE) + 1.0      # HALF_LIFE = 7 days
last_used_at = now
```

**Validation**: `score` finite and non-negative. Rows with `score < 0.01` are pruned during the
same transaction that writes a new record, bounding table growth without a scheduled job.

**User action**: the whole table is clearable from preferences — ranking that has learned something
wrong must be resettable.

### Alias — table `aliases`

FR-011.

| Column | Type | Constraints |
| --- | --- | --- |
| `alias` | TEXT | PK. Case-folded on write |
| `item_id` | TEXT | NOT NULL |
| `created_at` | INTEGER | NOT NULL |

**Validation**: `alias` non-empty, no leading/trailing whitespace, unique (the PK enforces it). An
alias hit forces `MatchTier::Alias`, which outranks every tier below it.

### ClipboardEntry — **removed 2026-12-22**

The `clipboard_entries` table, its indices, the content-addressed blob store and its garbage
collector have all been removed with clipboard history (spec FR-020..FR-026, withdrawn).

What this deletes from the design: pasteboard `changeCount` polling, the privacy-marker filter,
deduplication by content hash, retention sweeps, image blob files, and the only consumer of
binary payload storage. The store is now text-only, which is why no `blobs/` directory appears in
the storage layout above.

Kestrel still touches the clipboard in two places, neither of which persists anything:
writing a calculation result (FR-018) and reading the current item for the `{clipboard}` snippet
placeholder (FR-030).

### Snippet — table `snippets`

FR-027 through FR-032.

| Column | Type | Constraints |
| --- | --- | --- |
| `id` | TEXT | PK, UUID |
| `name` | TEXT | NOT NULL |
| `body` | TEXT | NOT NULL |
| `keyword` | TEXT | NULL. UNIQUE when non-NULL |
| `group_label` | TEXT | NULL |
| `created_at` / `updated_at` | INTEGER | NOT NULL |

Unique index on `keyword` where `keyword IS NOT NULL`.

**Validation**:
- `name` non-empty.
- `keyword`, if present, contains no whitespace and is at least 2 characters — a 1-character
  keyword would fire constantly.
- Keyword collision is **rejected at save time with the conflict named** (FR-031). The unique index
  is the backstop; the user-facing check happens first so the message is useful.

**Placeholders (FR-030)**: `{date}`, `{time}`, `{clipboard}`, `{cursor}`. Resolved at insertion.
`{cursor}` is removed from the inserted text and determines final caret position. An unrecognized
placeholder is inserted literally rather than erroring — a snippet containing `{foo}` is probably
meant to say `{foo}`.

**Expansion exclusions (FR-032)**: a global disable flag plus a per-application exclusion list, both
in `preferences`. [D-06](./research.md) makes clear this is not a convenience — it is the escape
hatch for applications where expansion cannot be made to work.

### Quicklink — table `quicklinks`

FR-041, FR-042.

| Column | Type | Constraints |
| --- | --- | --- |
| `id` | TEXT | PK, UUID |
| `name` | TEXT | NOT NULL |
| `destination` | TEXT | NOT NULL. URL or file path, may contain `{query}` |
| `opens_with` | TEXT | NULL. Bundle ID of a preferred handler |
| `created_at` / `updated_at` | INTEGER | NOT NULL |

**Validation**: `name` non-empty. `destination` parses as either an absolute file path or a URL
with a scheme. At most one `{query}` placeholder.

**Substitution rule**: for web destinations the argument is percent-encoded; for file paths it is
inserted literally. Getting this backwards produces either broken URLs or broken paths, so the
encoding decision is made from the parsed destination type, never guessed.

**State**: a Quicklink with no placeholder runs immediately on Return (FR-044 scenario 4); one with
a placeholder enters an argument-entry state first.

### HotkeyBinding — table `hotkeys`

FR-002, FR-037.

| Column | Type | Constraints |
| --- | --- | --- |
| `action` | TEXT | PK. `summon`, `layout:<name>`, `command:<id>` |
| `key_code` | INTEGER | NOT NULL |
| `modifiers` | INTEGER | NOT NULL. Bitmask |
| `registered` | INTEGER | NOT NULL DEFAULT 0. Last registration outcome |

**Validation**:
- Must include ⌘ or ⌃ — [D-03](./research.md): Option-only and Shift-only combinations do not fire
  reliably, and modifier-only triggers are not expressible via Carbon at all.
- Unique `(key_code, modifiers)` across all rows.
- Registration failure (the system or another app owns the combination) sets `registered = 0` and
  **surfaces the specific failed binding** rather than failing silently — the spec's hotkey-conflict
  edge case.

### WindowLayout — not persisted as rows

Layouts are built-in constants (halves, quarters, thirds, two-thirds, maximize, center, reasonable
size, next display). Only their hotkey bindings persist, in `hotkeys`.

**Transient restore state** lives in memory for the session:

| Field | Type | Notes |
| --- | --- | --- |
| `window_ref` | `AXUIElementRef` | The target window |
| `pre_layout_frame` | `CGRect` | Captured **before the first** layout command, not before each one |
| `applied_at` | `Instant` | |

FR-036 says restore returns the window to where it was before the *first* layout command. Capturing
on every command would make restore a one-step undo, which is not what was specified.

**Geometry rules** ([D-04](./research.md)):
- Computed against the display's visible frame, excluding menu bar and Dock (FR-034).
- AX coordinates are top-left-origin global; Cocoa's are bottom-left. One conversion function owns
  this, because scattering it guarantees sign bugs.
- Multi-display moves apply **position → size → position** again, since a resize can push the
  window off the destination display.
- Size is **read back after writing**. Many applications clamp to a minimum or snap to a grid, and
  FR-038 requires reporting that rather than reporting success.

### Extension — table `extensions`

FR-043 through FR-051.

| Column | Type | Constraints |
| --- | --- | --- |
| `id` | TEXT | PK. Reverse-DNS from the manifest |
| `name` | TEXT | NOT NULL |
| `version` | TEXT | NOT NULL |
| `install_path` | TEXT | NOT NULL |
| `schema_version` | INTEGER | NOT NULL |
| `enabled` | INTEGER | NOT NULL DEFAULT 1 |
| `installed_at` | INTEGER | NOT NULL |
| `last_error` | TEXT | NULL. Most recent failure, shown inline on the extension's own row (FR-047). Full detail goes to the log file (FR-065); there is no in-application log viewer (FR-066) |

**Validation**: `id` matches reverse-DNS form and is unique. `schema_version` must be supported, or
installation is refused naming the supported range (FR-050, FR-052b).

**State transitions**: `installed → enabled ⇄ disabled → uninstalled`. Uninstall removes the row,
every associated preference, every Keychain item under `com.kestrel.ext.<id>`, and the cached data
directory (FR-051).

### ExtensionPreference — table `extension_preferences`

| Column | Type | Constraints |
| --- | --- | --- |
| `extension_id` | TEXT | PK part 1, FK → `extensions.id` ON DELETE CASCADE |
| `pref_id` | TEXT | PK part 2 |
| `value` | TEXT | NULL. **Always NULL when the preference is `secret`** |
| `updated_at` | INTEGER | NOT NULL |

**The secret rule (FR-049)**: a preference declared `secret` in the manifest never has its value in
this table, in any config file, or in any log line. `value` stays NULL and the real value lives in
the Keychain. The schema makes the correct thing structural rather than a convention someone has to
remember.

**Prompting**: a required preference with no stored value blocks first run of any command needing
it, and the user is prompted (FR-048).

### Preference — table `preferences`

| Column | Type | Constraints |
| --- | --- | --- |
| `key` | TEXT | PK |
| `value` | TEXT | NOT NULL. JSON-encoded |
| `updated_at` | INTEGER | NOT NULL |

Flat key-value, JSON values, so adding a preference needs no migration. Covers FR-053: summon
hotkey, per-layout hotkeys, appearance, result limits, snippet expansion enable and exclusions,
excluded folders and applications, start-at-login.

**Export/import — removed 2026-12-22** with FR-057. No portable export document is produced and
no import path exists. The owner reconfigures from scratch on a new machine.

Data is still not locked away: everything lives in one SQLite file at a documented path, readable
with any standard tool. The removal drops a *feature*, not the owner's access to their own data.

This also resolves an inconsistency in the earlier design, which grouped aliases with usage
records as "machine-local learned state". Aliases are nothing of the kind — they are deliberate
configuration the owner types out, exactly like a Quicklink. With export gone the grouping no
longer matters, but the distinction is recorded here so a future export feature does not repeat
the mistake: **usage records are learned and re-learn in days; aliases, hotkeys, snippets and
Quicklinks are authored and do not.**

### Meta — table `meta`

| Column | Type | Constraints |
| --- | --- | --- |
| `key` | TEXT | PK |
| `value` | TEXT | NOT NULL |

Holds `schema_version` and `install_id` (a local-only UUID used for nothing
that leaves the machine — it exists for log correlation, not identity).

---

## Relationships

```text
SearchableItem (memory)
   ├── built from ─ App bundles (FSEvents-watched)
   ├── built from ─ snippets, quicklinks  (tables)
   ├── built from ─ extensions → commands (manifest)
   └── ranked by  ─ usage, aliases        (tables)

extensions 1 ──< extension_preferences      (ON DELETE CASCADE)
           1 ──< Keychain items             (com.kestrel.ext.<id>, swept on uninstall)
```

## Indices, and why each exists

| Index | Purpose |
| --- | --- |
| `usage(query)` | Per-query override lookup on every keystroke — the hot path |
| `snippets(keyword)` UNIQUE WHERE NOT NULL | Expansion lookup, and the collision backstop |
| `aliases(alias)` PK | Alias resolution per keystroke |

FTS5 is not used anywhere. Its only candidate consumer was clipboard history, which is out of
scope; snippets and Quicklinks are matched by the same in-memory fuzzy matcher as everything else.

## What the clipboard removal simplified

Recorded here because the absences are deliberate, not oversights:

- **No binary payload storage.** Every stored value is text, so the schema has no BLOB column and
  no content-addressed file store.
- **No garbage collection.** Orphaned blob files were the only thing needing a sweep.
- **No retention policy.** Snippets, Quicklinks and aliases are created deliberately by the owner
  and are never discarded automatically.
- **No capture-boundary privacy filter.** Nothing is captured passively, so nothing has to be
  filtered out of a capture.
- **`rusqlite` is still the right choice** ([D-12](./research.md)) for snippets, Quicklinks,
  usage, aliases and preferences — the crash-durability requirement (SC-018) is unchanged, and it
  was never clipboard history that justified SQLite.
