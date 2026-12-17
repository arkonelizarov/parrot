# Say

Dictation for your computer: hold a shortcut, talk, and the text lands where your cursor is. Speech is recognized on your own machine.

Say is an independent fork of [Handy](https://github.com/cjpais/Handy) by CJ Pais, used under the MIT license. It is not affiliated with or endorsed by Handy. Handy's own README is kept in [docs/handy-readme.md](docs/handy-readme.md).

## What differs from Handy

- One small window: how to dictate, a handful of settings, and the history. Everything else Handy lets you configure keeps its default.
- Russian and English only, in the interface and in dictation. Both work within one phrase, with nothing to switch.
- Two speech models: GigaAM v4 by default, Parakeet Ultra for dictation with more English. `OFFERED_MODELS` in `src-tauri/src/managers/model.rs` is the list.
- A sound when recording starts.
- Its own name, icon and identifier (`co.superdone.say`), so it installs next to Handy with separate settings.
- English by default, whatever the system language.
- No update checks yet: Say has no release feed. See `HAS_UPDATE_FEED` in `src-tauri/src/settings.rs`.

## Build

Needs Rust, Bun, CMake and Xcode. [BUILD.md](BUILD.md) has the details for each platform.

```bash
bun install
mkdir -p src-tauri/resources/models
curl -L -o src-tauri/resources/models/silero-vad-v6.2-F32.gguf https://huggingface.co/handy-computer/silero-vad-v6.2-gguf/resolve/main/silero-vad-v6.2-F32.gguf
CMAKE_POLICY_VERSION_MINIMUM=3.5 bun run tauri build --bundles app
```

On macOS, set `APPLE_SIGNING_IDENTITY` to a certificate from `security find-identity -v -p codesigning` when you build. Without it every build gets a new signature, and macOS forgets the Accessibility permission each time.

## Icons

The lettering is "say" in Merchant Black, stored as outlines in `src/components/icons/sayPath.ts`.

```bash
swift scripts/icons.swift && bunx tauri icon src-tauri/icons/logo.png
```

## Taking changes from Handy

```bash
git fetch upstream && git merge upstream/main
```

Internal names such as the `handy` crate and the `HANDY_*` variables are unchanged to keep merges small. Most of Handy's interface and its other languages are deleted here, so upstream changes to those files will conflict; keep them deleted.
