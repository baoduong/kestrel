# Hello (Bash)

Run this from the extension directory. It uses `/bin/bash` 3.2 and the system
`/usr/bin/jq` (1.7 or newer for exact integer IDs); no Kestrel SDK or build step.
Check `/usr/bin/jq --version` if copying this to an older macOS installation.

```sh
./hello <<'NDJSON'
{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocol_version":1}}
{"jsonrpc":"2.0","id":7,"method":"command.run","params":{"command":"hello","query":"","arguments":{}}}
{"jsonrpc":"2.0","id":8,"method":"action.run","params":{"command":"hello","item":"greeting","action":"copy"}}
{"jsonrpc":"2.0","id":99,"method":"shutdown","params":{}}
NDJSON
```

Expect four response lines: the supported version and command, the Vietnamese
greeting, a `copy-text` effect for the host, and an empty result before exit.
