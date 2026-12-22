#!/usr/bin/env bash
# Kestrel quality gate.
#
# This is the automated half of the compliance review required by the project
# constitution. A gate is satisfied by a run, not by an opinion that it would
# pass, so this script must exit clean in a single invocation with no
# suppressed warnings and no ignored tests.
#
# Usage: ./scripts/check.sh

set -euo pipefail

cd "$(dirname "$0")/.."

say() { printf '\n\033[1m==> %s\033[0m\n' "$1"; }

say "Formatting"
cargo fmt --check

say "Lints (warnings are errors)"
cargo clippy --workspace --all-targets -- -D warnings

say "Tests"
cargo test --workspace

say "All checks passed"
