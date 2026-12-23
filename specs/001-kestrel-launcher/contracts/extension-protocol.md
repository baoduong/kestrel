# Contract: Kestrel Extension Protocol v1

**Feature**: [spec.md](../spec.md) | **Plan**: [plan.md](../plan.md) | **Research**: [D-14, D-15, D-16](../research.md)
**Date**: 2026-12-22 | **Status**: Draft for v1

This is the complete wire contract between Kestrel (the host) and an extension (a child process).
It is written for extension authors: everything needed to build a working extension is here, with
no need to read Kestrel's source.

This protocol is original to Kestrel. It is not compatible with, and makes no attempt to emulate,
any other launcher's extension API (FR-052a, FR-064).

---

## 1. Model

An extension is **an executable**. Kestrel spawns it, writes requests to its stdin, and reads
responses from its stdout. Any language that can read a line, parse JSON, print JSON and flush
can implement an extension — roughly ten lines in bash, Python, Go, Swift, Node or Rust.

```
┌──────────┐   stdin:  one JSON object per line   ┌───────────┐
│  Kestrel │ ───────────────────────────────────> │ extension │
│   host   │ <─────────────────────────────────── │  process  │
└──────────┘   stdout: one JSON object per line   └───────────┘
                stderr: free-form log text
```

### The three stream rules

1. **stdout carries protocol frames and nothing else.** One JSON object per line. A stray
   `print()`, a library banner or a progress bar on stdout corrupts the stream.
2. **stderr is yours.** Log anything. Kestrel captures the last 64 KiB and writes it to its own
   local log file, tagged with your extension's id (FR-065). There is no in-application log
   viewer (FR-066) — the owner reads the file with standard macOS tools. This is still where
   debug output belongs; it just lands on disk rather than in a window.
3. **Flush after every frame.** Buffered stdout is the single most common reason an extension
   appears to hang. In Python use `flush=True`; in Go call `writer.Flush()`; in Rust call
   `io::stdout().flush()`.

A line on stdout that does not parse as JSON is **logged and skipped**, not fatal. The host is
deliberately forgiving here because a stray debug line is the most likely author mistake.

---

## 2. Framing

Newline-delimited JSON (NDJSON). Each frame is one UTF-8 JSON object terminated by `\n`.

A literal newline can never occur inside a frame, because JSON encoders escape newlines inside
strings. There is no length header and nothing to count — the deliberate difference from
header-framed protocols, where miscounting UTF-8 bytes versus characters is the classic client bug.

**Maximum frame size: 4 MiB.** A longer line is a protocol violation and the extension is
terminated. Pass large data as a file path, not inline.

---

## 3. Message envelopes

JSON-RPC 2.0 semantics. You do not need a JSON-RPC library to implement this.

**Request** (host → extension):

```json
{"jsonrpc":"2.0","id":1,"method":"command.run","params":{"command":"search","query":"inv"}}
```

**Success response** (extension → host):

```json
{"jsonrpc":"2.0","id":1,"result":{"items":[]}}
```

**Error response** (extension → host):

```json
{"jsonrpc":"2.0","id":1,"error":{"code":-32000,"message":"API key is not set"}}
```

**Notification** — no `id`, no response expected. Valid in both directions:

```json
{"jsonrpc":"2.0","method":"items.partial","params":{"id":1,"items":[]}}
```

Rules:
- `id` is an integer, unique per request within the process lifetime. Echo it exactly.
- Respond to every request with exactly one `result` or one `error`.
- Responses may arrive out of order. Match on `id`.
- An unrecognized `method` must return error code `-32601`.

---

## 4. Lifecycle

### 4.1 Handshake

Kestrel sends `initialize` first and sends nothing else until it is answered.

```json
{"jsonrpc":"2.0","id":0,"method":"initialize","params":{
  "protocol_version":1,
  "host":{"name":"Kestrel","version":"1.0.0"},
  "extension":{"id":"dev.example.invoices","data_dir":"/Users/.../Kestrel/ext/dev.example.invoices"},
  "preferences":{"max_items":50,"api_key":"<resolved secret>"}
}}
```

Answer with the protocol version you implement and the commands you are ready to serve:

```json
{"jsonrpc":"2.0","id":0,"result":{
  "protocol_version":1,
  "commands":["search","create"]
}}
```

If your `protocol_version` is not supported, Kestrel terminates the process and reports the
supported range to the user (FR-052b). If the handshake is not answered within
`startup_timeout_ms` (default 3000), the extension is terminated as hung.

`data_dir` is yours to use freely. Kestrel creates it and deletes it on uninstall.

### 4.2 Running a command

```json
{"jsonrpc":"2.0","id":7,"method":"command.run","params":{
  "command":"search",
  "query":"inv",
  "arguments":{}
}}
```

Respond with a result list:

```json
{"jsonrpc":"2.0","id":7,"result":{"items":[
  {
    "id":"inv-2291",
    "title":"Invoice 2291",
    "subtitle":"Acme Corp — overdue",
    "icon":{"kind":"file","path":"assets/invoice.png"},
    "actions":[
      {"id":"open","title":"Open Invoice","primary":true},
      {"id":"copy-id","title":"Copy Invoice Number"}
    ]
  }
]}}
```

**Result limits**: at most 200 items per response; the host truncates beyond that and logs it.
Every `id` must be unique within the response. Exactly one action should be `primary: true`; if
none is, the first is used.

**Icons**: `{"kind":"file","path":"..."}` relative to the extension root, or
`{"kind":"symbol","name":"..."}` for a system symbol. Binary image data is **not** accepted inline
— pass a path.

### 4.3 Running an action

```json
{"jsonrpc":"2.0","id":8,"method":"action.run","params":{
  "command":"search","item":"inv-2291","action":"open"
}}
```

Respond with what the host should do:

```json
{"jsonrpc":"2.0","id":8,"result":{"effect":{"kind":"open-url","url":"https://example.test/i/2291"}}}
```

Every effect is an object under `result.effect` with a `kind` and the fields that kind needs:

| `kind` | Fields | What Kestrel does |
| --- | --- | --- |
| `none` | — | Nothing, and says the command finished |
| `open-url` | `url` | Opens it with the owner's handler for that scheme |
| `open-path` | `path` | Opens the file with the owner's handler for that type |
| `copy-text` | `text` | Puts it on the pasteboard |
| `paste-text` | `text` | Types it where the owner was working, then closes the panel |
| `show-items` | `items` | Shows them as rows, same shape as an items response |
| `show-message` | `message` | Shows one line in place of results |

`paste-text` is how a command that rewrites or translates hands its answer back: the panel never
took keyboard focus, so the text lands where the owner was typing. `copy-text` is the safer
sibling when you would rather not touch someone's document.

An extension cannot move windows, synthesize keystrokes or summon the panel. Those remain the
host's.

### 4.4 Streaming partial results

For a slow command, send `items.partial` notifications and finish with the full `result`. The host
renders partials as they arrive, so a network-bound extension stays responsive.

```json
{"jsonrpc":"2.0","method":"items.partial","params":{"id":7,"items":[ ... ]}}
```

### 4.5 Cancellation

When the user keeps typing or dismisses the panel:

```json
{"jsonrpc":"2.0","method":"$/cancel","params":{"id":7}}
```

Stop work and respond to `id` 7 with error code `-32800`. If you do not respond before
`timeout_ms`, the process is terminated — cancellation is cooperative, termination is not.

**How many requests are in flight.** Kestrel sends at most one `command.run` or `action.run` at a
time and waits for its response before sending another. `$/cancel` and `shutdown` may arrive while
one is running, which is the only reason an extension ever has two messages to think about at
once.

A sequential extension — one blocking read loop, like §8 — is conformant **provided it checks
stdin between units of work** while a command runs. If your command does one indivisible thing and
returns quickly, that is already true and there is nothing to do. If it loops, polls or sleeps,
check for a waiting line each time round, or read stdin on a second thread.

This is worth stating plainly because the example in §8 cannot answer a cancellation: it is
blocked inside `read` until the command it is already serving returns. That is fine for what it
does and would not be fine for a command that takes seconds.

### 4.6 Shutdown

```json
{"jsonrpc":"2.0","id":99,"method":"shutdown","params":{}}
```

Reply, then exit. If the process is still alive after the grace period, Kestrel escalates:
SIGTERM to the process group → ~500 ms → SIGKILL to the process group.

---

## 5. Error codes

| Code | Meaning | Who sends it |
| --- | --- | --- |
| `-32700` | Parse error — malformed JSON | Either |
| `-32600` | Invalid request — not a valid envelope | Either |
| `-32601` | Method not found | Either |
| `-32602` | Invalid params | Either |
| `-32603` | Internal error | Either |
| `-32000` | Extension error — shown to the user as-is. Use this for "API key missing" and similar | Extension |
| `-32001` | Preference required — host prompts for `data.preference` | Extension |
| `-32800` | Request cancelled | Extension |

`message` is shown to the user. Write it for a person, not for a log file.

---

## 6. Resource budgets and what is actually enforced

This section states what Kestrel guarantees and — more importantly — what it does not. See
[D-16](../research.md).

| Budget | Default | Enforcement | Guarantee |
| --- | --- | --- | --- |
| Handshake | 3000 ms | tokio timeout → kill process group | **Enforced** |
| Per-command wall clock | 2000 ms, overridable per command in the manifest | tokio timeout → kill process group | **Enforced** |
| CPU time | 10 s | `RLIMIT_CPU` set before exec | **Enforced by the kernel** |
| Open file descriptors | 256 | `RLIMIT_NOFILE` | **Enforced by the kernel** |
| Core dumps | disabled | `RLIMIT_CORE=0` | **Enforced by the kernel** |
| Frame size | 4 MiB | Decoder limit → kill | **Enforced** |
| Result items | 200 per response | Truncated, logged | **Enforced** |
| stderr retained | last 64 KiB | Ring buffer | **Enforced** |
| Memory | 256 MiB | `ri_phys_footprint` sampled every 250–500 ms → kill if over budget across consecutive samples | **Detection and termination only — not a hard limit** |

### Three honest limitations

1. **There is no hard memory limit.** macOS accepts `RLIMIT_AS` and then does not enforce it, and
   offers no cgroup equivalent to an unprivileged application. Kestrel detects an over-budget
   extension and kills it within roughly one sampling interval. An extension that allocates
   violently can briefly exceed its budget before that happens. The launcher stays responsive
   because the pressure lands on the child process.

2. **A deliberately detached process escapes.** Kestrel kills the extension's *process group*,
   which covers ordinary grandchildren — a shell script that spawned a long-running command. An
   extension that calls `setsid()` leaves the group and cannot be tracked.

3. **There is no security sandbox.** An extension runs with the user's full privileges: full
   filesystem access, full network access, ability to spawn anything. Process isolation in Kestrel
   is a **stability** boundary (crash, hang, runaway resource use), **not a security** boundary.
   The security boundary is the user's decision at install time, where the manifest and its
   declarations are shown. This is the same trust model as shell plugins and editor extensions,
   and it is stated here so nobody mistakes isolation for protection.

---

## 7. How failures are classified

Every extension process ends in exactly one of these states, and each is reported distinctly:

| State | Detected by | Shown as |
| --- | --- | --- |
| Clean exit | `ExitStatus::success()` | nothing |
| Error exit | non-zero exit code | "Extension exited with code N" |
| Crash | terminated by a signal (SIGSEGV, SIGABRT) | "Extension crashed (signal N)" |
| Hung | timeout fired while the process was alive | "Extension did not respond within Nms" |
| Protocol death | stdout reached EOF while the process was alive | "Extension closed its output stream" |
| Over budget | memory watchdog or `RLIMIT_CPU` | "Extension exceeded its memory/CPU budget" |

No failure of one extension affects another or the launcher (Principle VI).

---

## 8. A complete minimal extension

**This example needs `jq`, which macOS does not ship.** Without it every line produces
`jq: command not found` on stderr and nothing on stdout, which from the host's side is
indistinguishable from an extension that hangs. Install it (`brew install jq`) or write the
extension in a language with JSON in its standard library — Python 3 ships with macOS and needs
no dependency at all. Nothing in this protocol favours one language; that is the point of
choosing line-delimited JSON.

```bash
#!/usr/bin/env bash
# Reads one JSON frame per line, writes one per line, logs to stderr.
while IFS= read -r line; do
  id=$(printf '%s' "$line" | jq -r '.id // empty')
  method=$(printf '%s' "$line" | jq -r '.method // empty')
  [ -z "$id" ] && continue                       # notification: nothing to answer

  case "$method" in
    initialize)
      printf '%s\n' "$(jq -nc --argjson id "$id" \
        '{jsonrpc:"2.0",id:$id,result:{protocol_version:1,commands:["hello"]}}')"
      ;;
    command.run)
      printf '%s\n' "$(jq -nc --argjson id "$id" \
        '{jsonrpc:"2.0",id:$id,result:{items:[
           {id:"1",title:"Hello from bash",actions:[{id:"copy",title:"Copy",primary:true}]}]}}')"
      ;;
    action.run)
      printf '%s\n' "$(jq -nc --argjson id "$id" \
        '{jsonrpc:"2.0",id:$id,result:{effect:{kind:"copy-text",text:"Hello"}}}')"
      ;;
    shutdown)
      printf '%s\n' "$(jq -nc --argjson id "$id" '{jsonrpc:"2.0",id:$id,result:{}}')"
      exit 0
      ;;
    *)
      printf '%s\n' "$(jq -nc --argjson id "$id" \
        '{jsonrpc:"2.0",id:$id,error:{code:-32601,message:"unknown method"}}')"
      ;;
  esac
done
```

Test it without Kestrel:

```bash
echo '{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocol_version":1}}' | ./hello
```

Being testable with `echo` and a pipe is the main reason NDJSON was chosen over a binary or
header-framed encoding.

---

## 9. Versioning

`protocol_version` is a single integer, sent in both directions during the handshake. Kestrel
declares the range it supports; an extension outside that range is refused at install and at run,
naming the supported range (FR-052b).

Within a version: new optional fields may be added to requests and results. Extensions must ignore
unknown fields rather than failing on them. Removing a field, changing a type, or changing a
method's meaning requires a version increment.

## 10. Conformance

An extension is conformant when it survives the host's conformance harness, which deliberately
exercises: a cancelled request, an oversized frame, garbage on stdout, a method it does not
implement, an abrupt stdin close, and a `shutdown` while a command is in flight.

Reference extensions in bash, Python and Rust live in `examples/extensions/` and all three pass
the harness. They exist to prove the protocol really is language-agnostic rather than Rust-shaped.
