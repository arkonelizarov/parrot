#!/bin/bash
# Keeps the debug symbols of a release outside the folder the next build clears: without
# them a crash report has only addresses. Usage: scripts/keep-symbols.sh <Parrot.app> <version>
set -euo pipefail
APP=${1:?Usage: scripts/keep-symbols.sh <Parrot.app> <version>}
KEPT=$HOME/Library/Developer/Parrot Symbols/${2:?Usage: scripts/keep-symbols.sh <Parrot.app> <version>}
BINARY=$APP/Contents/MacOS/Parrot

# The build has the same ones under more than one name.
id() { dwarfdump --uuid "$1" | awk '{print $2}'; }
for SYMBOLS in "$(dirname "$0")"/../src-tauri/target/release/*.dSYM "$(dirname "$0")"/../src-tauri/target/release/deps/*.dSYM; do
  if [ -d "$SYMBOLS" ] && [ "$(id "$SYMBOLS")" = "$(id "$BINARY")" ]; then
    mkdir -p "$KEPT"
    rm -rf "$KEPT/Parrot.dSYM"
    ditto "$SYMBOLS" "$KEPT/Parrot.dSYM"
    echo "Symbols: $KEPT/Parrot.dSYM"
    exit 0
  fi
done
echo "No debug symbols for $BINARY" >&2
exit 1
