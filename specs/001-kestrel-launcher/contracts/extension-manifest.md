# Contract: Kestrel Extension Manifest v1

**Feature**: [spec.md](../spec.md) | **Plan**: [plan.md](../plan.md) | **Research**: [D-18](../research.md)
**Protocol**: [extension-protocol.md](./extension-protocol.md)
**Date**: 2026-12-22 | **Status**: Draft for v1

Every extension declares itself in a `kestrel-extension.toml` at its root. The manifest is what
Kestrel shows the user at install time, and because there is no security sandbox
([D-17](../research.md)), that install-time review **is** the trust boundary. The manifest must
therefore be readable by a human, not just parseable by a machine.

TOML was chosen over JSON for exactly that reason: it supports comments and does not punish a
trailing comma. JSON stays on the wire, where machines write it.

---

## 1. Layout

```text
my-extension/
├── kestrel-extension.toml     # required, at the root
├── bin/
│   └── my-extension           # the executable named by `executable`
└── assets/
    └── icon.png               # optional, referenced by relative path
```

## 2. Complete example

```toml
# Which manifest schema this file is written against. Required.
schema_version = 1

# Reverse-DNS, globally unique, immutable across versions.
# Changing it makes this a different extension and orphans stored preferences.
id      = "dev.example.invoices"
name    = "Invoices"
version = "0.3.0"

# Optional, shown at install time.
description = "Search and open invoices"
author      = "Example"
homepage    = "https://example.test/invoices"
icon        = "assets/icon.png"

# Path to the executable, relative to the extension root. Must be executable.
executable = "bin/invoices"

# Optional fixed arguments, prepended before Kestrel's own.
args = []

[[commands]]
id          = "search"
title       = "Search Invoices"
subtitle    = "Find an invoice by number or client"
mode        = "list"          # list | action
timeout_ms  = 3000            # optional; defaults to 2000
keywords    = ["inv", "bill"] # optional extra match text

[[commands]]
id         = "create"
title      = "Create Invoice"
mode       = "action"

[[preferences]]
id       = "api_key"
title    = "API Key"
type     = "secret"           # stored in the Keychain, never in a file
required = true

[[preferences]]
id      = "max_items"
title   = "Maximum Results"
type    = "integer"
default = 50
min     = 1
max     = 500

[[preferences]]
id      = "sort_order"
title   = "Sort Order"
type    = "enum"
values  = ["newest", "oldest", "amount"]
default = "newest"
```

## 3. Field reference

### Root table

| Field | Type | Required | Rules |
| --- | --- | --- | --- |
| `schema_version` | integer | yes | Must be a version this Kestrel supports, or install is refused naming the supported range (FR-050) |
| `id` | string | yes | Reverse-DNS: lowercase segments of `[a-z0-9-]` joined by `.`, at least two segments. Unique across installed extensions |
| `name` | string | yes | Non-empty. Shown in search result attribution |
| `version` | string | yes | Semantic version |
| `description` | string | no | One line, shown at install |
| `author` | string | no | |
| `homepage` | string | no | Must parse as an `http`/`https` URL if present |
| `icon` | string | no | Relative path inside the extension root |
| `executable` | string | yes | Relative path inside the extension root; must exist and have the executable bit set |
| `args` | array of string | no | Fixed arguments prepended to Kestrel's own |

### `[[commands]]`

At least one is required — an extension declaring no commands can do nothing.

| Field | Type | Required | Rules |
| --- | --- | --- | --- |
| `id` | string | yes | `[a-z0-9-]+`, unique within the manifest. Sent as `params.command` |
| `title` | string | yes | Shown in results |
| `subtitle` | string | no | Shown but not matched |
| `mode` | string | yes | `list` returns items; `action` performs an effect directly |
| `timeout_ms` | integer | no | 1–30000. Default 2000. Caps this command's wall clock |
| `keywords` | array of string | no | Additional match text |

### `[[preferences]]`

| Field | Type | Required | Rules |
| --- | --- | --- | --- |
| `id` | string | yes | `[a-z0-9_]+`, unique within the manifest |
| `title` | string | yes | Shown in the preference prompt |
| `description` | string | no | |
| `type` | string | yes | `string` \| `integer` \| `boolean` \| `enum` \| `path` \| `secret` |
| `required` | boolean | no | Default `false`. A required preference with no value blocks first run (FR-048) |
| `default` | matching type | no | Forbidden when `type = "secret"` |
| `values` | array of string | enum only | Required for `enum`, forbidden otherwise. Non-empty |
| `min` / `max` | integer | integer only | `min <= max` |

#### The `secret` type

A preference of `type = "secret"`:

- is stored in the macOS Keychain under `com.kestrel.ext.<id>`, never in the database and never in
  a file (FR-049);
- has its `value` column held NULL in the preferences table, so the schema makes the correct
  behaviour structural rather than a convention;
- is never written to any log line, including error messages;
- is passed to the extension only in the `initialize` handshake, in memory;
- may not declare a `default`, because a default secret is not a secret.

---

## 4. Validation

Parsed with `serde` and `#[serde(deny_unknown_fields)]`, so a typo is an error rather than a
silently ignored field. A JSON Schema is generated from the same Rust types with `schemars`, so
editors can validate and autocomplete against it. It ships in the Kestrel
repository at `crates/kestrel-ext/contracts/kestrel-extension.schema.json`, and a test fails if it
drifts from the types, so what you validate against is what Kestrel actually parses.

That path is inside `crates/`, which is awkward: this document otherwise promises you never need
to open Kestrel's source. The schema is a generated artifact rather than implementation, so
reading it breaks no rule — but there is no download, no URL and no CLI that hands it to you, so
an author working from these two documents alone cannot validate their manifest at all. Until
there is one, **this section describes a check you cannot run**, and the field reference above is
the only specification you have. Writing the manifest by hand against §3 works; it just gives you
no editor autocomplete and no error until install time.

Checks the type system cannot express live in a `validate()` function, which is what satisfies
FR-050:

1. `id` matches the reverse-DNS pattern.
2. `schema_version` is within the supported range.
3. `executable` resolves inside the extension root, exists, and is executable.
   **Path traversal outside the root is rejected.**
4. `icon`, if present, resolves inside the extension root.
5. At least one command.
6. Command `id`s are unique; preference `id`s are unique.
7. `enum` preferences declare a non-empty `values`; non-enum preferences declare none.
8. `min <= max` where both are present.
9. `default`, where present, matches the declared `type`, and is within `min`/`max`, and is a
   member of `values` for an enum.
10. `secret` preferences declare no `default`.
11. `timeout_ms` is within 1–30000.

Failure reports **the specific problem and the offending field**, not "invalid manifest". An
author fixing a manifest should never have to guess which line is wrong.

---

## 5. Install, update, uninstall

**Install** (FR-044): the user selects a folder. Kestrel parses and validates, shows the user the
identity, the command list, the preferences it will ask for — and the standing fact that an
extension runs with full user privileges — then requires explicit confirmation.

**Update**: an extension whose `id` matches an installed one replaces it. Preferences survive by
`id`. A preference removed from the manifest has its stored value deleted, including its Keychain
item. A preference whose `type` changed is reset to unset, because reinterpreting a stored value
under a new type is how silent corruption happens.

**Uninstall** (FR-051): removes the row, every stored preference, every Keychain item under
`com.kestrel.ext.<id>`, and the extension's `data_dir`. Nothing is left behind.

**Disable**: keeps everything, removes the commands from search. Reversible.

---

## 6. Versioning

`schema_version` is a single integer, independent of the wire `protocol_version` in
[extension-protocol.md](./extension-protocol.md), because a manifest field can be added without
touching the wire format and the reverse is equally true.

Within a schema version, new **optional** fields may be added. Making a field required, removing
one, or changing a field's type requires an increment. Because `deny_unknown_fields` is on, an
extension using a newer field fails cleanly against an older Kestrel with a message naming the
field, rather than behaving unpredictably.

---

## 7. What a manifest deliberately cannot declare

Each of these was considered and left out of v1, with the reason, so the omissions read as
decisions rather than gaps:

| Not supported | Why |
| --- | --- |
| Requested permissions (network, filesystem) | They would be unenforceable theatre. There is no sandbox ([D-17](../research.md)), so a declaration could not be held to. Declaring a restriction that is not applied is worse than declaring nothing. |
| A remote update URL | v1 installs from a local folder only. Auto-update from a URL is a network feature in an application whose first principle is local-only operation. |
| A dependency on another extension | Extensions are independent processes. A dependency graph is complexity for a catalog that currently has zero entries (Principle VII). |
| Custom result-view layouts | The host owns rendering. An extension returns data; letting it drive layout would put arbitrary extension behaviour on the interaction path that SC-002 constrains. |
| Background or scheduled execution | v1 runs extensions only in response to a user action. A scheduled extension is a daemon with a different failure model and a different idle-CPU budget (SC-005). |
