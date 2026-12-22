#!/bin/bash
# Makes what the app's own updates need: Parrot.app.tar.gz, signed, and latest.json, which
# points to it. Usage: scripts/update-feed.sh <Parrot.app> <version> <notes.md> <url> <folder>
set -euo pipefail
[ $# = 5 ] || { echo "Usage: scripts/update-feed.sh <Parrot.app> <version> <notes.md> <url> <folder>"; exit 1; }
APP=$1 VERSION=$2 NOTES=$3 URL=$4 OUT=$5
ARCHIVE=$OUT/Parrot.app.tar.gz

rm -f "$ARCHIVE" "$ARCHIVE.sig"
# Without macOS's extra ._ files, which would break the app's signature.
COPYFILE_DISABLE=1 tar -czf "$ARCHIVE" -C "$(dirname "$APP")" "$(basename "$APP")"
TAURI_SIGNING_PRIVATE_KEY=$(security find-generic-password -s co.superdone.say.updater-key -w) \
  TAURI_SIGNING_PRIVATE_KEY_PASSWORD="" bunx tauri signer sign "$ARCHIVE" >/dev/null

# Parrot leaves out a release its macOS is too old for, see `fits_this_system`.
MINIMUM=$(/usr/libexec/PlistBuddy -c "Print :LSMinimumSystemVersion" "$APP/Contents/Info.plist")
# And one that isn't a newer build, see `is_newer_build`.
BUILD=$(/usr/libexec/PlistBuddy -c "Print :CFBundleVersion" "$APP/Contents/Info.plist")
[[ $BUILD =~ ^[1-9][0-9]*$ ]] || { echo "The build of $APP is $BUILD, not a number"; exit 1; }

python3 - "$VERSION" "$NOTES" "$URL/Parrot.app.tar.gz" "$ARCHIVE.sig" "$OUT/latest.json" "$MINIMUM" "$BUILD" <<'PY'
import datetime, json, sys
version, notes, url, signature, out, minimum, build = sys.argv[1:]
json.dump({
    "version": version,
    "build": int(build),
    "minimum_system_version": minimum,
    "notes": open(notes).read().strip(),
    "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    "platforms": {"darwin-aarch64": {"url": url, "signature": open(signature).read().strip()}},
}, open(out, "w"), indent=2)
PY
