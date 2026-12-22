#!/usr/bin/env bash
# Kestrel performance budget gate.
#
# Constitution Principle II makes the budgets requirements, not aspirations:
# "a regression is a defect, not a follow-up ticket". This is how that is
# enforced rather than asserted.
#
# Separate from scripts/check.sh because these need a window server and the
# main thread, which `cargo test` cannot provide. Run before any release
# candidate, and after any change to the panel, matcher, or ranker.
#
# Usage: ./scripts/budgets.sh

set -euo pipefail

cd "$(dirname "$0")/.."

say() { printf '\n\033[1m==> %s\033[0m\n' "$1"; }

say "Building release binaries"
cargo build --release --package kestrel-bench --bins

# Each binary exits non-zero when its own budget is missed, so `set -e` turns a
# regression into a failed gate without this script re-deriving the thresholds.
say "SC-001 and SC-002: panel summon and render latency"
./target/release/spike_panel

say "Search path over the real installed corpus"
./target/release/verify_search

say "Panel behaviour"
./target/release/verify_panel

say "Calculator: no input may produce a wrong answer"
./target/release/verify_calc

say "All budgets met"
