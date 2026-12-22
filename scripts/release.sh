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
# The build counts every release: "1.0.2 (12)" is the twelfth. Tag and files go without it.
BUILD=$(bun -p 'require("./src-tauri/tauri.conf.json").bundle.macOS.bundleVersion')
TAG=v$VERSION
LABEL="$VERSION ($BUILD)"

[ -f "$NOTES" ] || { echo "No notes at $NOTES"; exit 1; }
grep -qF "$LABEL" "$NOTES" || { echo "The notes don't name Parrot $LABEL"; exit 1; }
[ -z "$(git status --porcelain)" ] || { echo "Commit your changes first"; exit 1; }
git fetch -q origin
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] || { echo "Merge to main first, and check out main"; exit 1; }
if gh release view "$TAG" --repo "$REPO" >/dev/null 2>&1; then
  echo "$TAG is already out: raise the version in src-tauri/tauri.conf.json"
  exit 1
fi
RELEASED=$(gh release list --repo "$REPO" --exclude-drafts --limit 1000 --json tagName -q length)
[ "$BUILD" = "$((RELEASED + 1))" ] ||
  { echo "$RELEASED releases are out, so the build is $((RELEASED + 1)), not $BUILD: set bundle.macOS.bundleVersion"; exit 1; }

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

# What turns a crash report into names and lines. Not in the app, which stays stripped.
export CARGO_PROFILE_RELEASE_DEBUG=line-tables-only CARGO_PROFILE_RELEASE_SPLIT_DEBUGINFO=packed

# Whatever happens, no second copy of the app stays behind for Spotlight or macOS to
# find: the one to use is in Applications. Nothing looks into a folder named so.
BUILT=src-tauri/target/release/bundle/macos/Parrot.app
WORK=$(mktemp -d)
mv "$WORK" "$WORK.noindex"
WORK=$WORK.noindex
APP=$WORK/Parrot.app
clean_up() {
  scripts/unregister.sh "$BUILT" "$APP" "$WORK/unzipped/Parrot.app" || true
  rm -rf "$BUILT" "$WORK"
}
trap clean_up EXIT
trap 'exit 1' INT TERM HUP

bun install --frozen-lockfile
bun run check:licenses
CMAKE_POLICY_VERSION_MINIMUM=3.5 bun run tauri build --bundles app -- --locked
plist() { /usr/libexec/PlistBuddy -c "Print :$1" "$BUILT/Contents/Info.plist"; }
[ "$(plist CFBundleShortVersionString) ($(plist CFBundleVersion))" = "$LABEL" ] ||
  { echo "The build says it is $(plist CFBundleShortVersionString) ($(plist CFBundleVersion)), not $LABEL"; exit 1; }
scripts/keep-symbols.sh "$BUILT" "$VERSION"
mv "$BUILT" "$APP"
scripts/notarize.sh "$APP"

# What people download. The same name every time: the README links to the latest one.
DMG=src-tauri/target/release/bundle/Parrot.dmg
rm -f "$DMG"
scripts/dmg/dmg.sh "$APP" "$DMG"

# What Parrot up to 0.5.1 was downloaded as, and scripts/update.sh still takes.
ZIP=src-tauri/target/release/bundle/Parrot.zip
rm -f "$ZIP"
# Without --norsrc the archive gets "._" files, and the signature is broken after
# an ordinary unzip.
ditto -c -k --norsrc --keepParent "$APP" "$ZIP"
unzip -q "$ZIP" -d "$WORK/unzipped"
codesign --verify --deep --strict "$WORK/unzipped/Parrot.app"
xcrun stapler validate -q "$WORK/unzipped/Parrot.app"

# What the app's own updates read and install.
OUT=$(dirname "$ZIP")
scripts/update-feed.sh "$APP" "$VERSION" "$NOTES" "https://github.com/$REPO/releases/download/$TAG" "$OUT"

gh release create "$TAG" "$DMG" "$ZIP" "$OUT/Parrot.app.tar.gz" "$OUT/latest.json" --repo "$REPO" --target "$(git rev-parse HEAD)" \
  --title "Parrot $LABEL" --notes-file "$NOTES"
