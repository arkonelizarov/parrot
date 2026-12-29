# Developing Parrot

Parrot is an independent fork of [Handy](https://github.com/cjpais/Handy) by CJ Pais, used under the MIT license. It is not affiliated with or endorsed by Handy.

## What differs from Handy

- A click on the menu bar icon opens a small window with the last texts and the switches for Claude access, Auto-launch and Auto-update, instead of a menu (`src-tauri/swift/menu_window.swift`).
- One small window: how to dictate, a handful of settings, and the history. Everything else Handy lets you configure keeps its default.
- Dictate in Russian and English, even within one phrase, with nothing to switch. The interface is in English.
- Two speech models: GigaAM v4 by default, Parakeet Ultra for dictation with more English. `OFFERED_MODELS` in `src-tauri/src/managers/model.rs` is the list.
- Its own sounds when recording starts and ends.
- Its own name, icon and identifier (`co.superdone.parrot`), so it installs next to Handy with separate settings. The app was called Say up to 0.1.6: the identifier kept that name up to 0.3.1. The first start of a newer version takes over the old one's data (`src-tauri/src/renamed.rs`), and 0.3.1 is the only old version that accepts an update with the new identifier. Copies up to 0.1.6 look for updates at the old address, `github.com/arkonelizarov/say`, which GitHub redirects as long as no new repository takes that name.
- Three shortcuts: your words as said, an instruction for an AI assistant (a clear task without filler, with how unhappy you are rated), and structured English.
- What you said stays on the clipboard, so you can paste it again.
- The settings file is written in one step, and a damaged one is kept (`src-tauri/src/settings_file.rs`). Handy uses `tauri-plugin-store`.
- A speech model from the catalog is compared with its SHA-256 before its first use, wherever the file came from (`src-tauri/src/managers/model/checked.rs`).
- The text shows up on the overlay while you speak.
- Updates come from Parrot's own releases on GitHub. Parrot checks `latest.json` there every hour and installs a newer version by itself while nobody is dictating and no window is in use: each is closed or hasn't been touched for five minutes, and nothing typed is left unsaved (`src-tauri/src/updates.rs`). With Auto-update off it doesn't contact GitHub, except when the user asks Claude to check or update. The new app is unpacked and checked aside, on the same disk, and then changes places with the old one in one step, so a failure at any moment leaves a whole Parrot (`src-tauri/src/release.rs`). The Update button is there only where macOS doesn't let Parrot replace itself. Installing then takes the password of the Mac, which the updater plugin asks for. The plugin reads `latest.json` without a limit on its size, because it has no setting for one, but only from GitHub over HTTPS and for up to 30 seconds.

## Architecture

```mermaid
flowchart LR
  user([You]) -->|shortcut| keys[Shortcuts]
  keys --> dictation[Dictation]
  mic[Microphone] --> dictation
  dictation -->|sound| worker[[Speech worker process]]
  worker -->|text| dictation
  dictation -->|text, AI shortcuts only| ai[(AI service)]
  dictation --> paste[Paste into the app in front]
  dictation --> history[(History)]
  windows[Windows] <-->|commands and events| core[Rust core]
  core --- dictation
  updates[Updates] <--> github[(GitHub)]
  models[Models] <--> hf[(Hugging Face or mirror)]
```

**Parts.** The windows are a web page in `src/`, and the one under the menu bar icon is Swift (`src-tauri/swift/menu_window.swift`). Everything else is Rust in `src-tauri/src/`: `actions.rs` takes a dictation from the shortcut to the pasted text, `managers/` hold the microphone, the models, the recognition and the history. `updates.rs` decides when to update, and `release.rs` does it, without Tauri. As in Handy, the managers know Tauri, so the core can't run without it.

**Processes.**

- Parrot itself, with Microphone and Accessibility. macOS starts it at login, or you do. Only one runs at a time.
- The speech worker, which is the same program started with `--transcribe-worker`. It has the model and the native recognition code, so a crash there ends only the worker, and Parrot starts another. It ends when the model is unloaded (`src-tauri/src/engine_supervisor/`).
- For Claude, two processes per session, which are the same program started with `--mcp`: the first is the one Claude knows and ends, the second does the work and finishes what it has begun. They start nothing of the app, open no port and ask macOS for nothing (`src-tauri/src/mcp/`).
- WebKit's processes, which belong to macOS and draw the windows.
- For a moment during an update: `tar` and `codesign`, and a shell script that opens the new Parrot once the old one has quit (`src-tauri/src/reopen.rs`).

**Order.** Start: data from the old name, settings, models and history, menu bar icon, shortcuts, the first update check. A dictation: shortcut, microphone, worker, the AI if its shortcut was used, paste, history. Quit: the worker ends with Parrot.

**Data.** In `~/Library/Application Support/co.superdone.parrot`, which only your user account can open:

| What                  | Format        | Written by            |
| --------------------- | ------------- | --------------------- |
| `settings_store.json` | JSON          | `settings_file.rs`    |
| `dictionary.json`     | JSON          | `dictionary_file.rs`  |
| `popular-names.json`  | JSON          | `popular_names.rs`    |
| `history.db`          | SQLite        | `managers/history.rs` |
| `recordings/`         | WAV           | `managers/history.rs` |
| `update-status.json`  | JSON          | `update_request.rs`   |
| `models/`             | GGUF and JSON | `managers/model.rs`   |

Models normally go to the shared Hugging Face cache, `~/.cache/huggingface`. The AI key is in the Keychain (`secrets.rs`), and the log in `~/Library/Logs/co.superdone.parrot` (`log_file.rs`). Settings are written aside and then put in place. A damaged file is kept as `settings_store.damaged-1.json`, without AI keys, and Parrot starts with Claude access, Auto-launch, Auto-update and Voice recordings off. Settings from older versions are brought up to date when they are read, and a new setting always has a default. The dictionary has a file of its own since 1.2.0, because more than one process may change it: each change takes `dictionary.lock`, reads the file anew and puts a new one in place. The first start of 1.2.0 moves the words there from the settings, so a Parrot older than that doesn't see them any more. Its own words are taken over at the next start of a newer one. A damaged dictionary is set aside like the settings. A damaged history is kept as `history.damaged-1.db` until someone presses Delete all, or until its time is up if Keep is set to a period, and the new one lists the recordings that are still there, without their texts. `app.lock` is held while Parrot is open and `update.lock` while a `--mcp` process installs an update; both are empty and are let go by the system when their process ends. Time Machine backs all of this up, along with the Keychain.

**Claude.** `docs/mcp-tools.json` is the list of tools, compiled in, and the only place that describes them. Each call reads Claude access from the settings file anew. Dictations are read from `history.db` read-only, and words are added by the same code as in the window. An open Parrot is never replaced from outside: the `--mcp` process posts a signal without content, Parrot checks the access itself, updates by its usual rules, also with Auto-update off, and writes how far it is into `update-status.json`. A closed Parrot is replaced by the `--mcp` process, which holds `app.lock` for that moment, so that none starts in between. A tool's name and whether it worked go to the log of the Mac, and nothing else. `src-tauri/tests/claude.rs` talks to the built program; it uses the real home folder, so it runs only on GitHub.

**Network.** GitHub for updates, while Auto-update is on, or when the user asks Claude for one, and for the popular names, when the user clicks for them. Hugging Face or a mirror for a model you download. The AI service you chose, for the two AI shortcuts and to check the key. Nothing else.

**Trust boundaries.** Where data from outside comes in, and what checks it:

- An update: its signature, developer, version and contents, in `release.rs`.
- The popular names: their signature, purpose, number and every character, in `popular_names.rs`. The list and how to change it: [popular/](../popular/README.md).
- A model: its SHA-256, in `managers/model/checked.rs`.
- An answer from the AI: read up to a limit in `llm_client.rs`, and pasted only if it has the shape it was asked for, cleaned of hidden and control characters, in `actions.rs`.
- A call from a window: `capabilities/` lists the commands each one may use.
- A message from Claude: its size and form in `mcp/lines.rs` and `mcp/protocol.rs`, its arguments in `mcp/tools.rs` and `mcp/dictations.rs`.
- The settings file: `settings_file.rs` and `settings.rs`.

**Decisions that are hard to undo.**

- Rust and Tauri, because Parrot is a fork of Handy and its recognition is Rust and C++. A rewrite would lose Handy's fixes.
- The recognition in a process of its own, because a fault in GPU code can't be caught inside Parrot. It costs a short start with each model load.
- Updates are signed with a key of their own besides Apple's signature. If that key is lost, no installed copy can update by itself.

## Build

Needs Rust, Bun, CMake and Xcode. [BUILD.md](../BUILD.md) has the details for each platform.

```bash
bun install
mkdir -p src-tauri/resources/models
curl -L -o src-tauri/resources/models/silero-vad-v6.2-F32.gguf https://huggingface.co/handy-computer/silero-vad-v6.2-gguf/resolve/main/silero-vad-v6.2-F32.gguf
CMAKE_POLICY_VERSION_MINIMUM=3.5 bun run tauri build --bundles app
```

On macOS, set `APPLE_SIGNING_IDENTITY` to a certificate from `security find-identity -v -p codesigning` when you build. Without it every build gets a new signature, and macOS forgets the Accessibility permission each time.

## The two AI shortcuts

They need your own API key from Anthropic, OpenAI, OpenRouter, Groq or Cerebras, pasted into the window. Only the recognized text goes to that service, never the audio, and only for these two shortcuts. The key is kept in the macOS Keychain; on other systems it is in Parrot's settings file. Edit prompt changes what the AI does with your words; the standard prompts are in `src-tauri/src/prompts/`.

## Release

Raise `version` in `package.json`, `src-tauri/tauri.conf.json` and `src-tauri/Cargo.toml`, and the build `bundle.macOS.bundleVersion` in `src-tauri/tauri.conf.json` by one, on a branch, and merge it to `main` with a pull request: `main` takes no direct pushes. A release can't be changed once it is out, so a mistake is fixed with a new version.

Parrot writes its version as Apple does, "1.0.2 (12)": the version, then the build in brackets. The build counts every release since the first, so the next one is the number of releases out plus one; it never goes back or skips one. The release on GitHub is named "Parrot 1.0.2 (12)", and the notes name it the same way. The tag (`v1.0.2`) and the files go without the build. An installed copy takes an update only if both the version and the build are newer than its own. Then, on `main`:

```bash
scripts/release.sh notes.md
```

If the libraries changed, run `bun run licenses` first: the app ships their license texts. The script builds Parrot on your Mac, has Apple notarize it with the developer account signed in to Xcode (`scripts/notarize.sh`), and publishes it on GitHub. The same app is in every file of a release:

- `Parrot.dmg` is what people download: they open it and drag Parrot to Applications. `scripts/dmg` makes it, and is the same for all Superdone apps, so don't change it here. The image itself isn't signed, only the app in it.
- `Parrot.app.tar.gz` and `latest.json` are what installed copies update from (`scripts/update-feed.sh`). They look for these names.
- `Parrot.zip` is for `scripts/update.sh`.

Opened right from the image, Parrot asks to be moved to Applications. Until then it asks for no permissions, doesn't update itself and doesn't turn Auto-launch on by itself. Turned on there by hand, it is set up anew at the first start from Applications.

The debug symbols of every release are kept on the Mac that built it, in `~/Library/Developer/Parrot Symbols` (`scripts/keep-symbols.sh`). A crash report can't be read without them.

The key that signs updates is in the login Keychain as `co.superdone.say.updater-key`, still under the old name; if it is lost, everyone has to download Parrot again. Keep the released app in Applications: a build signed with another certificate makes macOS ask for the permissions again.

## Icons

The parrot is one path in `src/components/icons/parrotPath.ts`, which the app and the script below both draw.

```bash
swift scripts/icons.swift && bunx tauri icon src-tauri/icons/logo.png
```

## Taking changes from Handy

```bash
git fetch upstream && git merge upstream/main
```

Internal names such as the `handy` crate and the `HANDY_*` variables are unchanged to keep merges small. Most of Handy's interface and its other languages are deleted here, so upstream changes to those files will conflict; keep them deleted.
