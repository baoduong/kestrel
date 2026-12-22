#!/usr/bin/env bash
# Assemble target/release/Kestrel.app from the release binary and Info.plist.
#
# Kestrel runs as a background agent, which only works from inside a bundle:
# LSUIElement lives in Info.plist, so a bare binary would show a Dock icon and
# could not own a non-activating panel. The bundle is the product, not a
# packaging step applied to one.
#
# Usage: ./scripts/bundle.sh

set -euo pipefail

cd "$(dirname "$0")/.."

APP="target/release/Kestrel.app"
BIN="target/release/kestrel-app"
PLIST_SRC="crates/kestrel-app/Info.plist"

say() { printf '\n\033[1m==> %s\033[0m\n' "$1"; }

say "Building release binary"
cargo build --release --package kestrel-app

[ -x "$BIN" ] || { echo "error: $BIN missing or not executable" >&2; exit 1; }

say "Assembling $APP"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

cp "$PLIST_SRC" "$APP/Contents/Info.plist"
cp "$BIN" "$APP/Contents/MacOS/Kestrel"

# Take the version from Cargo.toml rather than trusting the plist to have been
# updated alongside it. Drift between the two is silent and only shows up in an
# About box months later.
VERSION="$(cargo metadata --no-deps --format-version 1 \
  | python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="kestrel-app"))')"

/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $VERSION" "$APP/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleVersion $VERSION" "$APP/Contents/Info.plist"

say "Verifying bundle"
plutil -lint "$APP/Contents/Info.plist"

# A bundle that parses but has LSUIElement unset would launch with a Dock icon
# and silently violate FR-001, so assert it rather than assume it.
UIELEMENT="$(/usr/libexec/PlistBuddy -c 'Print :LSUIElement' "$APP/Contents/Info.plist")"
[ "$UIELEMENT" = "true" ] || { echo "error: LSUIElement is '$UIELEMENT', expected true" >&2; exit 1; }

echo "  version       $VERSION"
echo "  LSUIElement   $UIELEMENT"
echo "  executable    $(du -h "$APP/Contents/MacOS/Kestrel" | cut -f1)"

say "Built $APP"
echo "Next: ./scripts/sign.sh"
