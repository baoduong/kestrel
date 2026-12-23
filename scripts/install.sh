#!/usr/bin/env bash
# Build, sign and install Kestrel into /Applications, then launch it.
#
# Replacing an app bundle in place is not a copy. LaunchServices keeps a
# registration pointing at the bundle it last saw, and `rm -rf` plus `cp`
# leaves that registration pointing at nothing: `open` then fails with
#
#   _LSOpenURLsWithCompletionHandler() failed with error -600.
#
# which says procNotFound and means nothing a reader can act on. The binary
# is fine — running it directly works — so the failure looks like a broken
# build when it is a stale index. `lsregister -f` is the whole fix, and
# forgetting it is why this script exists rather than four lines in a message.
#
# Usage:  ./scripts/install.sh
set -euo pipefail

cd "$(dirname "$0")/.."

APP="/Applications/Kestrel.app"
BUILT="target/release/Kestrel.app"
LSREGISTER="/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"

printf '==> Building and signing\n'
./scripts/bundle.sh
./scripts/sign.sh

# Stopping first: a running copy holds the old binary, and replacing the
# bundle under it leaves a process whose code no longer exists on disk.
printf '==> Stopping any running copy\n'
pkill -f "Kestrel.app/Contents/MacOS/Kestrel" 2>/dev/null || true
sleep 1

printf '==> Installing to %s\n' "$APP"
rm -rf "$APP"
cp -R "$BUILT" "$APP"

# The step the manual sequence kept missing.
printf '==> Re-registering with LaunchServices\n'
"$LSREGISTER" -f "$APP"

printf '==> Launching\n'
open "$APP"
sleep 2

if pgrep -f "Kestrel.app/Contents/MacOS/Kestrel" >/dev/null; then
    printf 'Running. Press Control-Space.\n'
else
    printf 'Kestrel did not start. Run it directly to see why:\n'
    printf '  %s/Contents/MacOS/Kestrel\n' "$APP"
    exit 1
fi
