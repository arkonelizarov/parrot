#!/bin/bash
# Installs the latest Say release over the one in Applications, or for the first time.
# Settings, history and macOS permissions stay. Meant to be piped into bash.
set -euo pipefail

REPO=arkonelizarov/say
ID=co.superdone.say
APP=/Applications/Say.app

version() {
  /usr/libexec/PlistBuddy -c "Print CFBundleShortVersionString" "$1/Contents/Info.plist" 2>/dev/null || true
}

running() {
  [ "$(osascript -e "application id \"$ID\" is running" 2>/dev/null)" = true ]
}

# A function, so bash has read the whole script before any of it runs.
main() {
  command -v gh >/dev/null || { echo "Install the GitHub command line first: brew install gh"; exit 1; }
  gh auth status >/dev/null 2>&1 || { echo "Sign in to GitHub first: gh auth login"; exit 1; }

  local latest current
  latest=$(gh release view --repo "$REPO" --json tagName --jq .tagName)
  latest=${latest#v}
  current=$(version "$APP")
  if [ "$current" = "$latest" ]; then
    echo "Say $current is the latest version"
    exit 0
  fi

  TMP=$(mktemp -d)
  trap 'rm -rf "$TMP"' EXIT
  echo "Downloading Say $latest"
  gh release download "v$latest" --repo "$REPO" --pattern Say.zip --dir "$TMP"
  ditto -x -k "$TMP/Say.zip" "$TMP"
  # Only a build signed by Say's developer, or macOS would ask for the permissions again.
  codesign --verify --deep --strict \
    -R='anchor apple generic and certificate leaf[subject.OU] = "6HY86HTCHT"' "$TMP/Say.app" ||
    { echo "The download isn't signed by Say's developer, nothing was changed"; exit 1; }

  # Replacing the files of a running app breaks it.
  if [ -d "$APP" ] && running; then
    osascript -e "tell application id \"$ID\" to quit" >/dev/null
    for _ in {1..50}; do
      running || break
      sleep 0.2
    done
    ! running || { echo "Say didn't quit, nothing was changed"; exit 1; }
  fi

  # The old copy goes only once the new one is in place.
  if [ -d "$APP" ]; then
    mv "$APP" "$TMP/Old.app" || {
      echo "Allow Terminal in System Settings > Privacy & Security > App Management, then try again"
      exit 1
    }
  fi
  if ! ditto "$TMP/Say.app" "$APP"; then
    rm -rf "$APP"
    [ ! -d "$TMP/Old.app" ] || mv "$TMP/Old.app" "$APP"
    echo "Couldn't install Say $latest, the previous version is back"
    exit 1
  fi
  open "$APP"
  echo "Say ${current:+$current → }$latest"
}

main </dev/null
