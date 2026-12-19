# Developing Parrot

Parrot is an independent fork of [Handy](https://github.com/cjpais/Handy) by CJ Pais, used under the MIT license. It is not affiliated with or endorsed by Handy.

## What differs from Handy

- A click on the menu bar icon opens a small window with the last texts and the switches for Auto-launch and Auto-update, instead of a menu (`src-tauri/swift/menu_window.swift`).
- One small window: how to dictate, a handful of settings, and the history. Everything else Handy lets you configure keeps its default.
- Dictate in Russian and English, even within one phrase, with nothing to switch. The interface is in English.
- Two speech models: GigaAM v4 by default, Parakeet Ultra for dictation with more English. `OFFERED_MODELS` in `src-tauri/src/managers/model.rs` is the list.
- Its own sounds when recording starts and ends.
- Its own name, icon and identifier (`co.superdone.parrot`), so it installs next to Handy with separate settings. The app was called Say up to 0.1.6: the identifier kept that name up to 0.3.1. The first start of a newer version takes over the old one's data (`src-tauri/src/renamed.rs`), and 0.3.1 is the only old version that accepts an update with the new identifier. Copies up to 0.1.6 look for updates at the old address, `github.com/arkonelizarov/say`, which GitHub redirects as long as no new repository takes that name.
- Three shortcuts: your words as said, an instruction for an AI assistant (a clear task, no filler or swearing, with your irritation rated), and structured English.
- What you said stays on the clipboard, so you can paste it again.
- A speech model from the catalog is compared with its SHA-256 before its first use, wherever the file came from (`src-tauri/src/managers/model/checked.rs`).
- The text shows up on the overlay while you speak.
- Updates come from Parrot's own releases on GitHub. Parrot checks `latest.json` there every hour and installs a newer version by itself while nobody is dictating and no window is open (`src-tauri/src/updates.rs`). With Auto-update off it doesn't contact GitHub. The Update button is there only where macOS doesn't let Parrot replace itself.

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

Raise `version` in `package.json`, `src-tauri/tauri.conf.json` and `src-tauri/Cargo.toml` on a branch, and merge it to `main` with a pull request: `main` takes no direct pushes. A release can't be changed once it is out, so a mistake is fixed with a new version. Then, on `main`:

```bash
scripts/release.sh notes.md
```

It builds Parrot on your Mac, has Apple notarize it with the developer account signed in to Xcode (`scripts/notarize.sh`), and publishes it on GitHub along with the feed the app updates from (`scripts/update-feed.sh`). The key that signs updates is in the login Keychain as `co.superdone.say.updater-key`, still under the old name; if it is lost, everyone has to download Parrot again. Keep the released app in Applications: a build signed with another certificate makes macOS ask for the permissions again.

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
