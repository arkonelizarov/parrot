#!/bin/bash
# Signs a built Parrot.app with Developer ID, has Apple notarize it, and puts the
# result in its place. Uses the developer account signed in to Xcode, so there
# are no keys or passwords to keep. Usage: scripts/notarize.sh <Parrot.app>
set -euo pipefail

APP=${1:?Usage: scripts/notarize.sh <Parrot.app>}
INFO=$APP/Contents/Info.plist
TEAM=$(codesign -dvv "$APP" 2>&1 | sed -n 's/^TeamIdentifier=//p')
[ -n "$TEAM" ] && [ "$TEAM" != "not set" ] || { echo "Sign the app with a developer certificate first"; exit 1; }

WORK=$(mktemp -d)
# Spotlight doesn't look into a folder named so.
mv "$WORK" "$WORK.noindex"
WORK=$WORK.noindex
UNREGISTER=$(cd "$(dirname "$0")" && pwd)/unregister.sh
# Xcode keeps another copy in the archive's Submissions, so look for all of them.
forget() {
  find "$WORK" -name Parrot.app -type d -prune -exec "$UNREGISTER" {} +
  "$UNREGISTER" "$APP"
}
trap 'forget; rm -rf "$WORK"' EXIT
ARCHIVE=$WORK/Parrot.xcarchive
mkdir -p "$ARCHIVE/Products/Applications"
ditto "$APP" "$ARCHIVE/Products/Applications/Parrot.app"

# Xcode only takes an app inside an archive, which is a folder like this one.
python3 - "$ARCHIVE/Info.plist" "$WORK/options.plist" "$INFO" "$TEAM" <<'PY'
import datetime, plistlib, sys
archive, options, info, team = sys.argv[1:]
app = plistlib.load(open(info, "rb"))
plistlib.dump({
    "ArchiveVersion": 2,
    "CreationDate": datetime.datetime.now(),
    "Name": "Parrot",
    "SchemeName": "Parrot",
    "ApplicationProperties": {
        "ApplicationPath": "Applications/Parrot.app",
        "Architectures": ["arm64"],
        "CFBundleIdentifier": app["CFBundleIdentifier"],
        "CFBundleShortVersionString": app["CFBundleShortVersionString"],
        "CFBundleVersion": app["CFBundleVersion"],
        "SigningIdentity": "Apple Development",
        "Team": team,
    },
}, open(archive, "wb"))
plistlib.dump({
    "method": "developer-id",
    "destination": "upload",
    "signingStyle": "automatic",
    "teamID": team,
}, open(options, "wb"))
PY

xcodebuild -exportArchive -archivePath "$ARCHIVE" -exportOptionsPlist "$WORK/options.plist" \
  -exportPath "$WORK/upload" -allowProvisioningUpdates

echo "Uploaded. Waiting for Apple's check…"
for _ in $(seq 60); do
  if xcodebuild -exportNotarizedApp -archivePath "$ARCHIVE" -exportPath "$WORK/app" >"$WORK/log" 2>&1; then
    rm -rf "$APP"
    ditto "$WORK/app/Parrot.app" "$APP"
    codesign --verify --deep --strict "$APP"
    spctl --assess --type execute "$APP"
    xcrun stapler validate -q "$APP"
    echo "Notarized: $APP"
    exit 0
  fi
  sleep 20
done
cat "$WORK/log"
echo "Apple has not approved the app. See Xcode → Window → Organizer." >&2
exit 1
