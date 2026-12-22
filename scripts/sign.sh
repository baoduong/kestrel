#!/usr/bin/env bash
# Sign target/release/Kestrel.app with a stable local identity.
#
# This is a prerequisite, not packaging. macOS binds Accessibility trust and
# Keychain item ACLs to code signature plus path (research R-06). Rebuilding
# unsigned, or signing with a different identity each time, silently revokes
# both: window management stops working and stored extension secrets become
# unreadable, with no error that points at signing as the cause.
#
# Signing with the SAME identity every time is what makes a granted permission
# survive a rebuild.
#
# Usage:  ./scripts/sign.sh
#         KESTREL_SIGN_IDENTITY="Apple Development: you@example.com (TEAMID)" ./scripts/sign.sh

set -euo pipefail

cd "$(dirname "$0")/.."

APP="target/release/Kestrel.app"

say() { printf '\n\033[1m==> %s\033[0m\n' "$1"; }

[ -d "$APP" ] || { echo "error: $APP not found. Run ./scripts/bundle.sh first." >&2; exit 1; }

IDENTITY="${KESTREL_SIGN_IDENTITY:-}"

if [ -z "$IDENTITY" ]; then
  say "Resolving signing identity"
  # Pick the single available codesigning identity. Refuse to guess when there
  # is more than one: picking a different identity than last time is exactly
  # the failure this script exists to prevent.
  COUNT="$(security find-identity -v -p codesigning | grep -c '^ *[0-9])' || true)"
  if [ "$COUNT" -eq 0 ]; then
    echo "error: no codesigning identity found." >&2
    echo "  Create one in Xcode (Settings > Accounts), or set KESTREL_SIGN_IDENTITY." >&2
    exit 1
  fi
  if [ "$COUNT" -gt 1 ]; then
    echo "error: $COUNT codesigning identities found; refusing to guess." >&2
    echo "  Set KESTREL_SIGN_IDENTITY to the one you always use:" >&2
    security find-identity -v -p codesigning | sed 's/^/    /' >&2
    exit 1
  fi
  IDENTITY="$(security find-identity -v -p codesigning | sed -n 's/^ *1) [0-9A-F]* "\(.*\)"$/\1/p')"
fi

say "Signing with: $IDENTITY"
codesign --force --sign "$IDENTITY" --timestamp=none "$APP"

say "Verifying signature"
codesign --verify --deep --strict --verbose=2 "$APP"

say "Signature details"
codesign --display --verbose=2 "$APP" 2>&1 | sed 's/^/  /'

cat <<EOF

Signed $APP

Keep using this identity. A permission the owner grants to this bundle is tied
to this signature; signing with a different one next time looks like a
different application to macOS, and the grant is lost without warning.
EOF
