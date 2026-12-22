#!/bin/bash
# Keeps the debug symbols of a release outside the folder the next build clears: without
# them a crash report has only addresses. Usage: scripts/keep-symbols.sh <Parrot.app> <version>
set -euo pipefail
if [ $# -ne 2 ]; then
  echo "Usage: scripts/keep-symbols.sh <Parrot.app> <version>" >&2
  exit 1
fi
BINARY=$1/Contents/MacOS/Parrot
KEPT="$HOME/Library/Developer/Parrot Symbols/$2"
BUILT=$(cd "$(dirname "$0")/.." && pwd)/src-tauri/target/release

# Apple's own: another one may come first in PATH.
id() { /usr/bin/dwarfdump --uuid "$1" | awk '{print $2}'; }
WANTED=$(id "$BINARY")
# The build has the same ones under more than one name.
for SYMBOLS in "$BUILT"/*.dSYM "$BUILT"/deps/*.dSYM; do
  if [ -d "$SYMBOLS" ] && [ "$(id "$SYMBOLS")" = "$WANTED" ]; then
    mkdir -p "$KEPT"
    rm -rf "$KEPT/Parrot.dSYM"
    ditto "$SYMBOLS" "$KEPT/Parrot.dSYM"
    echo "Symbols: $KEPT/Parrot.dSYM"
    exit 0
  fi
done
echo "No debug symbols for $BINARY" >&2
exit 1
