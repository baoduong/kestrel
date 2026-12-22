# Hello (Rust)

From this directory, build the standalone crate with `cargo build`. Its only
direct dependency is `serde_json`. The manifest points to the built executable;
if you override Cargo's target directory, build with `cargo build --target-dir target`.
Kestrel runs the binary directly and does not need Cargo at launch.

```sh
./target/debug/hello-rust <<'NDJSON'
{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocol_version":1}}
{"jsonrpc":"2.0","id":7,"method":"command.run","params":{"command":"hello","query":"","arguments":{}}}
{"jsonrpc":"2.0","id":8,"method":"action.run","params":{"command":"hello","item":"greeting","action":"copy"}}
{"jsonrpc":"2.0","id":99,"method":"shutdown","params":{}}
NDJSON
```

Expect four response lines: the supported version and command, the Vietnamese
greeting, a `copy-text` effect for the host, and an empty result before exit.
