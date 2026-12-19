#!/bin/bash
# Builds Parrot, has Apple notarize it and publishes it as a GitHub release of the version in
# src-tauri/tauri.conf.json. Usage: scripts/release.sh <notes.md>
set -euo pipefail
cd "$(dirname "$0")/.."

# Named outright: in a fork, gh picks the original repository by itself.
REPO=arkonelizarov/parrot
NOTES=${1:?Usage: scripts/release.sh <notes.md>}
NOTES=$(cd "$(dirname "$NOTES")" && pwd)/$(basename "$NOTES")
VERSION=$(bun -p 'require("./src-tauri/tauri.conf.json").version')
TAG=v$VERSION

[ -f "$NOTES" ] || { echo "No notes at $NOTES"; exit 1; }
[ -z "$(git status --porcelain)" ] || { echo "Commit your changes first"; exit 1; }
git fetch -q origin
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] || { echo "Merge to main first, and check out main"; exit 1; }
if gh release view "$TAG" --repo "$REPO" >/dev/null 2>&1; then
  echo "$TAG is already out: raise the version in src-tauri/tauri.conf.json"
  exit 1
fi

# Signs what the app's own updates install; `pubkey` in tauri.conf.json is its other
# half. Without it, no installed copy accepts an update again.
security find-generic-password -s co.superdone.say.updater-key >/dev/null 2>&1 ||
  { echo "No updater key in the Keychain"; exit 1; }

# Only to get the build to Xcode, which signs it again with Developer ID.
export APPLE_SIGNING_IDENTITY=${APPLE_SIGNING_IDENTITY:-$(security find-identity -v -p codesigning | awk '/1\)/{print $2}')}
[ -n "$APPLE_SIGNING_IDENTITY" ] || { echo "No signing certificate"; exit 1; }

# Otherwise the program is full of paths in this home folder.
export RUSTFLAGS="--remap-path-prefix=$HOME=~"
export CFLAGS="-ffile-prefix-map=$HOME=~" CXXFLAGS="-ffile-prefix-map=$HOME=~" OBJCFLAGS="-ffile-prefix-map=$HOME=~"

CMAKE_POLICY_VERSION_MINIMUM=3.5 bun run tauri build --bundles app -- --locked
APP=src-tauri/target/release/bundle/macos/Parrot.app
scripts/notarize.sh "$APP"

# The same name every time: the README links to the latest one.
ZIP=src-tauri/target/release/bundle/Parrot.zip
rm -f "$ZIP"
# Without --norsrc the archive gets "._" files, and the signature is broken after
# an ordinary unzip.
ditto -c -k --norsrc --keepParent "$APP" "$ZIP"
UNZIPPED=$(mktemp -d)
unzip -q "$ZIP" -d "$UNZIPPED"
codesign --verify --deep --strict "$UNZIPPED/Parrot.app"
xcrun stapler validate -q "$UNZIPPED/Parrot.app"
scripts/unregister.sh "$UNZIPPED/Parrot.app" "$APP"
rm -rf "$UNZIPPED"

# What the app's own updates read and install.
OUT=$(dirname "$ZIP")
scripts/update-feed.sh "$APP" "$VERSION" "$NOTES" "https://github.com/$REPO/releases/download/$TAG" "$OUT"

gh release create "$TAG" "$ZIP" "$OUT/Parrot.app.tar.gz" "$OUT/latest.json" --repo "$REPO" --target "$(git rev-parse HEAD)" \
  --title "Parrot $VERSION" --notes-file "$NOTES"

# The copy to use is the one in Applications. A build replaces this one's files,
# which breaks it if it is running.
rm -rf "$APP"
