#!/bin/bash
# Signs popular/names.json with the key of Parrot's updates and puts the signature before
# it, into popular/names.signed. Usage: scripts/sign-names.sh
set -euo pipefail
cd "$(dirname "$0")/.."
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
cp popular/names.json "$WORK/names.json"
TAURI_SIGNING_PRIVATE_KEY=$(security find-generic-password -s co.superdone.say.updater-key -w) \
  TAURI_SIGNING_PRIVATE_KEY_PASSWORD="" bunx tauri signer sign "$WORK/names.json" >/dev/null
{ tr -d '\n' <"$WORK/names.json.sig"; echo; cat "$WORK/names.json"; } >"$WORK/names.signed"
mv "$WORK/names.signed" popular/names.signed
echo "popular/names.signed is ready"
