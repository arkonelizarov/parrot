#!/bin/bash
# Makes macOS forget built copies of Parrot, so that the one in Applications is the
# only one it knows. Otherwise it may open a build at login instead. Deletes nothing.
# Usage: scripts/unregister.sh <Parrot.app>…
set -euo pipefail
LSREGISTER=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister

for APP in "$@"; do
  case $APP in /Applications/*) echo "That is the copy to keep: $APP" >&2; exit 1 ;; esac
  # It fails for a copy that macOS never noticed, which is fine.
  "$LSREGISTER" -u "$APP" >/dev/null 2>&1 || true
done
