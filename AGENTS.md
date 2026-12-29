# AGENTS.md

This file provides guidance to AI coding assistants working with code in this repository.

## Development Commands

**Prerequisites:**

- [Rust](https://rustup.rs/) (latest stable)
- [Bun](https://bun.sh/) package manager

**Core Development:**

```bash
# Install dependencies
bun install

# Run in development mode
bun run tauri dev
# If cmake error on macOS:
CMAKE_POLICY_VERSION_MINIMUM=3.5 bun run tauri dev

# Build for production
bun run tauri build

# Frontend only development
bun run dev        # Start Vite dev server
bun run build      # Build frontend (TypeScript + Vite)
bun run preview    # Preview built frontend
```

**Linting and Formatting (run before committing):**

```bash
bun run lint              # ESLint for frontend
bun run lint:fix          # ESLint with auto-fix
bun run format            # Prettier + cargo fmt
bun run format:check      # Check formatting without changes
bun run format:frontend   # Prettier only
bun run format:backend    # cargo fmt only
```

**Model Setup (Required for Development):**

```bash
mkdir -p src-tauri/resources/models
curl -L -o src-tauri/resources/models/silero-vad-v6.2-F32.gguf https://huggingface.co/handy-computer/silero-vad-v6.2-gguf/resolve/main/silero-vad-v6.2-F32.gguf
```

For detailed platform-specific build setup, see [BUILD.md](BUILD.md).

## Architecture Overview

Handy is a cross-platform desktop speech-to-text application built with Tauri 2.x (Rust backend + React/TypeScript frontend).

### Backend Structure (src-tauri/src/)

- `lib.rs` - Main entry point, Tauri setup, manager initialization
- `managers/` - Core business logic:
  - `audio.rs` - Audio recording and device management
  - `model.rs` - Model downloading and management; `model/checked.rs` compares files with the catalog before first use
  - `transcription.rs` - Speech-to-text processing pipeline
  - `history.rs` - Transcription history storage
- `audio_toolkit/` - Low-level audio processing:
  - `audio/` - Recording sink (VAD, levels, live streaming feed), output devices, WAV I/O
  - `vad/` - Voice Activity Detection (Silero VAD)
- `commands/` - Tauri command handlers for frontend communication
- `cli.rs` - CLI argument definitions (clap derive)
- `shortcut/` - Global keyboard shortcuts; `rules.rs` says which ones may be set
- `paste_tx/borrowed.rs` - Takes the clipboard for a paste and gives back what was on it (macOS)
- `dictionary.rs` - The user's own words: finds them in a transcript by how they sound, in Russian or English letters
- `dictionary_file.rs` - Those words on the disk. Several processes may change them, so every change takes a lock and changes only its word
- `popular_names.rs` - The list of well-known names from GitHub (`popular/`), downloaded only with a click. Replaces only exactly what is in it, and is never mixed with the user's own words
- `autostart.rs` - Auto-launch. What macOS says is what the windows show, not the saved setting
- `settings.rs` - Application settings management; `settings_file.rs` reads and writes the file, and keeps a damaged one
- `rewrite.rs` - The two AI shortcuts: their prompts (texts in `prompts/`), and the API key they need
- `mcp/` - Parrot for Claude, started with `--mcp` (macOS): the protocol, the tools and what each may do
- `claude_access.rs` - Whether Claude may use Parrot, read from the disk every time, and the help on connecting it
- `app_lock.rs` - Held while Parrot is open, so that nobody replaces it from outside (macOS)
- `update_request.rs` - How Claude asks an open Parrot to update
- `renamed.rs` - Takes over what Parrot kept as `co.superdone.say`, up to 0.3.1
- `secrets.rs` - The AI key, in the macOS Keychain. Never write it to the settings
- `notices.rs` - Reports background errors to the user (see [Error notices](#error-notices))
- `updates.rs` - With Auto-update on, checks GitHub for a newer Parrot and installs it by itself while nobody is using the app. With it off, nothing may contact GitHub, except when the user asks Claude for an update or clicks to download the popular names
- `log_file.rs` - The log on macOS, never readable by other users of the Mac
- `release.rs` - Finds, checks and installs an update, without Tauri. The two apps change places in one step (macOS)
- `reopen.rs` - Starts Parrot again after an update and makes sure that it runs (macOS)
- `tray.rs` - The menu bar icon, and its menu on Windows and Linux
- `menu_window.rs` - The window under the menu bar icon on macOS, drawn in `swift/menu_window.swift`
- `overlay.rs` - Recording overlay window (platform-specific)
- `private_files.rs` - Closes Parrot's folders and files to other users of the computer
- `signal_handle.rs` - Starting a dictation from outside the app, except on macOS
- `utils.rs` - Platform detection helpers

### Frontend Structure (src/)

Parrot has one small window. Think twice before adding a setting to it.

- `App.tsx` - Setup or the main window (Dictation, Dictionary and History)
- `components/dictation/` - The three shortcuts, the AI key, the settings and the model download
- `components/dictionary/` - The user's own words
- `components/history/` - What was dictated, and correcting a word heard wrong
- `components/setup/` - First run, or a missing permission: permissions and the model on one screen
- `components/notices/NoticePanel.tsx` - The one place notices are drawn, as a toast or the full list
- `lib/models/offered.ts` - The models Parrot offers; keep in step with `OFFERED_MODELS` in `managers/model.rs`
- `lib/notices.ts` - Maps each notice code to its text
- `stores/` - Zustand stores: settings, models, notices
- `hooks/useSettings.ts` - Settings state management hook
- `overlay/` - Recording overlay window entry point
- `bindings.ts` - Auto-generated Tauri type bindings (via tauri-specta)

### Key Architecture Patterns

**Manager Pattern:** Core functionality organized into managers (Audio, Model, Transcription) initialized at startup and managed via Tauri state.

**Command-Event Architecture:** Frontend → Backend via Tauri commands; Backend → Frontend via events.

**Pipeline Processing:** Audio → VAD → Whisper/Parakeet → Text output → Clipboard/Paste

**State Flow:** Zustand → Tauri Command → Rust State → Persistence (`settings_file.rs`)

### Technology Stack

**Core Libraries:**

- `transcribe-cpp` - Local speech recognition (Whisper, Parakeet, Moonshine, SenseVoice, etc.; GGML/GGUF) with GPU acceleration
- `handy-recorder` - Microphone capture: device selection, resampling to 16 kHz, failure detection
- `transcribe-cpp` (Silero VAD v6, CPU-only, in-process) / `earshot` - Voice Activity Detection
- `handy-keys` (patched copy in `src-tauri/vendor`, see its `PARROT.md`) - Global keyboard shortcuts
- `rodio` - Audio playback for feedback sounds

### Application Flow

1. **Initialization:** App starts minimized to tray, loads settings, initializes managers
2. **Model Setup:** First-run downloads preferred Whisper model (Small/Medium/Turbo/Large)
3. **Recording:** Global shortcut triggers audio recording with VAD filtering
4. **Processing:** Audio sent to Whisper model for transcription
5. **Output:** Text pasted to active application via system clipboard

### Settings System

Settings are stored by `settings_file.rs` with reactive updates:

- Keyboard shortcuts (configurable, supports push-to-talk)
- Audio devices (microphone/output selection)
- Model preferences (Small/Medium/Turbo/Large Whisper variants)
- Audio feedback and translation options

### Single Instance Architecture

The app enforces single instance behavior — launching when already running brings the settings window to front rather than creating a new process. Remote control flags (`--toggle-transcription`, etc., of which macOS has only `--cancel`) work by launching a second instance that sends args to the running instance via `tauri_plugin_single_instance`, then exits. If Handy isn't running, the toggle flags start it and begin recording; `--cancel` does nothing.

## Error notices

`notices::raise` is the one way to report a failure that happens while the user isn't looking at the settings window. Don't add a new event, toast or overlay state for one. A new error should take a few lines and need no new UI.

**Adding a new error:**

1. Add a `NoticeCode` in `src-tauri/src/notices.rs`, with its level in `NoticeCode::level` and its title in `NoticeCode::tray_title`. **Error** means nothing came out, or Handy can't do its job. **Warning** means the user got a result, but not the one they set up.
2. Add the title as `errors.<name>Title` in `src/i18n/locales/en/translation.json`, in Title Case and using the app's terms. The `Title` suffix is what makes `build.rs` give the tray `strings.<name>_title`. A dictation title has to fit the overlay pill, at most 215px of 12px text.
3. Map the code to its title and optional explanation in `NOTICE_DISPLAY` in `src/lib/notices.ts`. TypeScript won't compile until you do.
4. Call `notices::raise` where the failure happens, and regenerate `bindings.ts` by running the app in debug:

```rust
notices::raise(
    app,
    Notice::new(NoticeCode::PasteFailed, NoticeSource::Dictation),
);
```

**Rules:**

- Rust sends codes, never display strings. Use `with_detail` for what only Rust knows, such as a model name or a raw error.
- Handy keeps one notice per `NoticeSource`, and a newer one replaces it. A notice ends when its source next succeeds or when the user dismisses it in the footer. When a source next succeeds, call `notices::clear` before raising anything about that session, or the clear wipes the session's own notice.
- A message from the frontend goes through `notify` in `stores/noticeStore.ts`, the app's only toast. Without a `key` it's a click's result and ends with its pop-up, such as a failed copy. With one it stays in the footer until dismissed or cleared, such as a file Handy can't read. It's text the frontend already translated, so it needs no `NoticeCode`, and it doesn't show in the tray.
- A dictation notice replaces the overlay, so call `raise` instead of hiding the overlay. If a newer session owns the overlay by then, call `raise_without_overlay`.
- A raised notice pops up in the window as a toast. Its X dismisses the notice; otherwise the toast times out and the notice stays in the tray and footer, where the user can bring it back up. During onboarding it pops up below the top bar, and the footer lists it once onboarding ends. Only dictation notices show on the overlay.

## Internationalization (i18n)

All user-facing strings must use i18next translations. ESLint enforces this (no hardcoded strings in JSX).

**Adding new text:**

1. Add key to `src/i18n/locales/en/translation.json`
2. Use in component: `const { t } = useTranslation(); t('key.path')`

**File structure:**

```
src/i18n/
├── index.ts           # i18n setup
└── locales/
    └── en/translation.json  # All the text; the interface is in English only
```

## Code Style

**Rust:**

- Run `cargo fmt` and `cargo clippy` before committing
- Handle errors explicitly (avoid unwrap in production)
- Use descriptive names, add doc comments for public APIs

**TypeScript/React:**

- Strict TypeScript, avoid `any` types
- Functional components with hooks
- Tailwind CSS for styling
- Path aliases: `@/` → `./src/`

## CLI Parameters

Handy supports command-line parameters on all platforms for integration with scripts, window managers, and autostart configurations.

**Implementation:** `cli.rs` (definitions), `main.rs` (parsing), `lib.rs` (applying), `signal_handle.rs` (shared logic)

| Flag                     | Description                                                                             |
| ------------------------ | --------------------------------------------------------------------------------------- |
| `--toggle-transcription` | Toggle recording on/off; starts it if Handy isn't running (not on macOS)                |
| `--toggle-post-process`  | Toggle recording with post-processing on/off (not on macOS)                             |
| `--cancel`               | Cancel the current operation on a running instance                                      |
| `--start-hidden`         | Launch without showing the main window (honored even with `--no-tray`)                  |
| `--no-tray`              | Launch without system tray (closing the window quits; on macOS Handy stays in the Dock) |
| `--mcp`                  | Serve Claude over standard input and output, without the app (macOS; no other flags)    |
| `--debug`                | Enable debug mode with verbose (Trace) logging                                          |

**Key design decisions:**

- CLI flags are runtime-only overrides — they do NOT modify persisted settings
- `--no-tray` and `--start-hidden` act like the tray and Start Hidden settings for one run; see [Window and tray behavior](#window-and-tray-behavior)
- Remote control flags work via `tauri_plugin_single_instance`: second instance sends args, then exits
- `send_transcription_input()` in `signal_handle.rs` is shared between signal handlers and CLI

## Window and tray behavior

Closing the main window never quits while Handy has somewhere to live; where that is depends only on whether the tray is on (`tray::tray_enabled`: the setting, and no `--no-tray`). Start Hidden means "launch as if the window had been closed" (`tray::starts_hidden`). On macOS a launch at login does the same, whatever the setting (`autostart::launched_at_login`); Auto-launch turns on when setup ends (`commands::complete_onboarding`).

| Tray | macOS                                         | Windows / Linux                                                           |
| ---- | --------------------------------------------- | ------------------------------------------------------------------------- |
| On   | Menu bar only, no Dock icon                   | Tray                                                                      |
| Off  | Dock icon (reopens the window); never neither | Nowhere: closing the window quits; Start Hidden is greyed out and ignored |

- No setting is overridden at runtime: the Start Hidden setting applies wherever Handy has somewhere to live. Only permission onboarding forces the window open.
- `--start-hidden` is always honored, so `--start-hidden --no-tray` on Windows/Linux is an intentional headless launch; launching Handy again opens the window.
- With Start Hidden greyed out, the settings page shows it off but keeps the saved value for when the tray returns.
- History: #903 forced the window open with the tray off and dropped quit-on-close (#667); this caused #2355, #1005 and #1932.

## Platform Notes

- **macOS**: Metal acceleration, accessibility permissions required for keyboard shortcuts. An active event tap that outlives the permission blocks every click and key on the Mac, so never run a second copy of the app (another bundle ID, an unsigned build) on someone's machine: it asks for the permission, and they end up changing it for the running Parrot
- **Windows**: Vulkan acceleration, code signing. Implicit Vulkan layers (overlays, capture hooks) are disabled for the Handy process via `VK_LOADER_LAYERS_DISABLE=~implicit~` set in `main.rs`; opt out with `HANDY_KEEP_VULKAN_IMPLICIT_LAYERS=1` or by setting `VK_LOADER_LAYERS_DISABLE` yourself
- **Linux**: Vulkan, limited Wayland support, overlay uses GTK layer shell (disable with `HANDY_NO_GTK_LAYER_SHELL=1`)
- **Nix/NixOS**: the Nix package sets `HANDY_DISABLE_UPDATER=1` to force-disable the self-updater at runtime without touching the persisted setting (self-update can't work against an immutable `/nix/store`)

## Troubleshooting

See [Handy's README](https://github.com/cjpais/Handy#troubleshooting).

## GitHub workflow for AI coding assistants

Parrot lives at `arkonelizarov/parrot`. In a fork `gh` picks the original repository by itself, so always pass `--repo arkonelizarov/parrot`, and never open anything in `cjpais/Handy`.

**Commits:** Use conventional commit prefixes (`feat:`, `fix:`, `docs:`, `refactor:`, `chore:`). Focus the message on _why_, not _what_.
