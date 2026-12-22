# Hello (Python)

Run this from the extension directory with Apple's `/usr/bin/python3` (tested
with 3.9.6). Only the standard library is needed. On a Mac without the Apple
developer tools installed, the system Python launcher may prompt to install them.

```sh
./hello.py <<'NDJSON'
{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocol_version":1}}
{"jsonrpc":"2.0","id":7,"method":"command.run","params":{"command":"hello","query":"","arguments":{}}}
{"jsonrpc":"2.0","id":8,"method":"action.run","params":{"command":"hello","item":"greeting","action":"copy"}}
{"jsonrpc":"2.0","id":99,"method":"shutdown","params":{}}
NDJSON
```

Expect four response lines: the supported version and command, the Vietnamese
greeting, a `copy-text` effect for the host, and an empty result before exit.
