#!/bin/bash
# Installs the latest Parrot release over the one in Applications, or for the first time.
# Settings, history and macOS permissions stay. Meant to be piped into bash.
set -euo pipefail

REPO=arkonelizarov/parrot
# The second one is for versions to come, which drop the name Say.
IDS=(co.superdone.say co.superdone.parrot)
APP=/Applications/Parrot.app
# What it was called up to 0.1.6.
OLD=/Applications/Say.app

version() {
  /usr/libexec/PlistBuddy -c "Print CFBundleShortVersionString" "$1/Contents/Info.plist" 2>/dev/null || true
}

running() {
  local id
  for id in "${IDS[@]}"; do
    [ "$(osascript -e "application id \"$id\" is running" 2>/dev/null)" != true ] || return 0
  done
  return 1
}

# A function, so bash has read the whole script before any of it runs.
main() {
  local latest current id installed=$APP
  [ -d "$APP" ] || [ ! -d "$OLD" ] || installed=$OLD
  # The latest release redirects to its tag.
  latest=$(curl -fsSLo /dev/null -w '%{url_effective}' "https://github.com/$REPO/releases/latest")
  latest=${latest##*/v}
  current=$(version "$installed")
  if [ "$current" = "$latest" ]; then
    echo "Parrot $current is the latest version"
    exit 0
  fi

  TMP=$(mktemp -d)
  trap 'rm -rf "$TMP"' EXIT
  echo "Downloading Parrot $latest"
  curl -fL --progress-bar -o "$TMP/Parrot.zip" "https://github.com/$REPO/releases/download/v$latest/Parrot.zip"
  ditto -x -k "$TMP/Parrot.zip" "$TMP"
  # Only Parrot, signed by its developer and checked by Apple, in the version asked for.
  codesign --verify --deep --strict \
    -R='(identifier "co.superdone.say" or identifier "co.superdone.parrot") and anchor apple generic and certificate leaf[subject.OU] = "6HY86HTCHT" and notarized' \
    "$TMP/Parrot.app" ||
    { echo "The download isn't signed by Parrot's developer, nothing was changed"; exit 1; }
  [ "$(version "$TMP/Parrot.app")" = "$latest" ] ||
    { echo "The download isn't Parrot $latest, nothing was changed"; exit 1; }

  # Replacing the files of a running app breaks it.
  if [ -d "$installed" ] && running; then
    for id in "${IDS[@]}"; do
      osascript -e "if application id \"$id\" is running then tell application id \"$id\" to quit" >/dev/null 2>&1 || true
    done
    for _ in {1..50}; do
      running || break
      sleep 0.2
    done
    ! running || { echo "Parrot didn't quit, nothing was changed"; exit 1; }
  fi

  # The old copy goes only once the new one is in place.
  if [ -d "$installed" ]; then
    mv "$installed" "$TMP/Old.app" || {
      echo "Allow Terminal in System Settings > Privacy & Security > App Management, then try again"
      exit 1
    }
  fi
  if ! ditto "$TMP/Parrot.app" "$APP"; then
    rm -rf "$APP"
    [ ! -d "$TMP/Old.app" ] || mv "$TMP/Old.app" "$installed"
    echo "Couldn't install Parrot $latest, the previous version is back"
    exit 1
  fi
  open "$APP"
  echo "Parrot ${current:+$current → }$latest"
}

main </dev/null
