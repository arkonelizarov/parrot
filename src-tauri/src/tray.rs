//! System tray icon and menu. On macOS the menu is a window, see `menu_window.rs`.
//!
//! The tray is driven by a single *desired state* snapshot ([`TrayDesired`])
//! that callers update through [`set_tray_state`], [`refresh_tray_icon`] and
//! [`update_tray_menu`]. Every such call just records intent and schedules a
//! single applier on the main thread, which diffs the desired snapshot against
//! what is currently displayed and touches the native tray only for the parts
//! that actually changed. Requests that arrive while an apply is pending are
//! coalesced into it, so bursts of state changes never queue up native work.
//!
//! Why: native tray updates are the lever we control for the macOS tray
//! disappearance bug (tauri-apps/tauri#12060, Handy #1948). Before this, every
//! recording cycle rebuilt the full menu 3-6 times from several threads, and
//! concurrent rebuilds could interleave and leave a stale menu behind.
//!
//! Exception: [`set_tray_visibility`] and [`recreate_tray_icon`] call the tray
//! directly. Visibility is a separate attribute that never participates in the
//! icon/menu diff, both are rare and user-initiated, and Tauri marshals them
//! onto the main thread so they serialize with the applier anyway. Re-showing
//! a hidden tray relies on tray-icon recreating it from the last applied
//! icon/menu/tooltip, so those must only ever be set through the applier.

use crate::notices::{self, NoticeCode};
use crate::settings;
use crate::tray_i18n::get_tray_translations;
use log::{debug, error, info, trace, warn};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::image::Image;
#[cfg(not(target_os = "macos"))]
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIcon;
use tauri::{AppHandle, Manager, Theme};

/// Width of one frame. A wider icon is an animation, its frames side by side, as
/// `scripts/icons.swift` draws them.
const FRAME_WIDTH: u32 = 92;
/// Twelve frames a second: the loop takes one.
const FRAME_TIME: Duration = Duration::from_millis(83);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayIconState {
    Idle,
    Recording,
    Transcribing,
}

impl TrayIconState {
    /// Recording and Transcribing share the same menu ("Cancel" instead of the
    /// model submenu), so only the idle/busy distinction matters for the menu.
    fn is_busy(self) -> bool {
        self != TrayIconState::Idle
    }
}

/// Everything the tray *menu* (and tooltip) depends on. When two snapshots
/// compare equal the menu is not rebuilt.
#[derive(Clone, Debug, PartialEq, Eq)]
struct MenuInputs {
    busy: bool,
    /// macOS Secure Input is blocking keyboard shortcuts.
    secure_input: bool,
    /// The notice to show as a menu line.
    notice: Option<NoticeCode>,
    /// The version to offer as an update.
    update: Option<String>,
    /// The last few dictations, as entry id and a short line to show.
    recent: Vec<(i64, String)>,
    locale: String,
    /// What only the window under the icon shows.
    #[cfg(target_os = "macos")]
    window: crate::menu_window::Inputs,
}

/// Complete description of what the tray should look like.
#[derive(Clone, Debug, PartialEq, Eq)]
struct TrayDesired {
    icon_path: &'static str,
    menu: MenuInputs,
}

struct TrayInner {
    /// Intent set by [`set_tray_state`].
    icon_state: TrayIconState,
    /// Latest computed snapshot, waiting to be (or just) applied.
    desired: Option<TrayDesired>,
    /// Icon the native tray currently shows. Only updated when `set_icon`
    /// succeeds, so a failed update is retried on the next sync.
    applied_icon: Option<&'static str>,
    /// Inputs the native menu was last successfully built from. The tooltip
    /// is derived from the same inputs and set best-effort alongside the menu;
    /// it is not tracked separately.
    applied_menu: Option<MenuInputs>,
    /// An apply is scheduled on the main thread.
    pending: bool,
    /// Decoded icons by resource path so the main thread never touches disk.
    icons: HashMap<&'static str, Vec<Image<'static>>>,
    /// The frame of `applied_icon` on display.
    frame: usize,
    /// A task is playing the frames.
    animating: bool,
    /// Handed out to each sync request in trigger order, so a slow request
    /// can't overwrite the snapshot of one that was triggered after it.
    next_seq: u64,
    /// Sequence number of the request that produced `desired`.
    desired_seq: u64,
}

/// Tauri managed state owning the tray's desired/applied snapshots.
pub struct TrayState(Mutex<TrayInner>);

impl TrayState {
    pub fn new() -> Self {
        Self(Mutex::new(TrayInner {
            icon_state: TrayIconState::Idle,
            desired: None,
            applied_icon: None,
            applied_menu: None,
            pending: false,
            icons: HashMap::new(),
            frame: 0,
            animating: false,
            next_seq: 0,
            desired_seq: 0,
        }))
    }

    fn lock(&self) -> MutexGuard<'_, TrayInner> {
        self.0.lock().unwrap_or_else(|poisoned| {
            warn!("Tray state mutex was poisoned, recovering");
            poisoned.into_inner()
        })
    }
}

impl Default for TrayState {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppTheme {
    Dark,
    Light,
    Colored, // Colored theme for Linux
}

/// Gets the current app theme, with Linux defaulting to Colored theme
pub fn get_current_theme(app: &AppHandle) -> AppTheme {
    if cfg!(target_os = "linux") {
        // On Linux, always use the colored theme
        AppTheme::Colored
    } else {
        // On Windows the tray icon sits on the taskbar, which follows the
        // *system* theme (SystemUsesLightTheme), not the app theme. With the
        // "Custom" personalization mode the two can differ (e.g. dark taskbar
        // + light apps), and the window theme would pick an icon that is
        // invisible against the taskbar.
        #[cfg(target_os = "windows")]
        if let Some(theme) = windows_taskbar_theme() {
            return theme;
        }

        // On other platforms, map system theme to our app theme. The main window
        // is there only while it's open, the overlay always.
        let window = app
            .get_webview_window("main")
            .or_else(|| app.get_webview_window("recording_overlay"));
        if let Some(main_window) = window {
            match main_window.theme().unwrap_or(Theme::Dark) {
                Theme::Light => AppTheme::Light,
                Theme::Dark => AppTheme::Dark,
                _ => AppTheme::Dark, // Default fallback
            }
        } else {
            AppTheme::Dark
        }
    }
}

/// Reads the Windows taskbar theme from the registry.
///
/// Returns None if the value is missing (older Windows 10 builds default to a
/// dark taskbar there, but falling back to the window theme is safer than
/// guessing).
#[cfg(target_os = "windows")]
fn windows_taskbar_theme() -> Option<AppTheme> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let personalize = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize")
        .ok()?;
    let system_uses_light: u32 = personalize.get_value("SystemUsesLightTheme").ok()?;
    Some(if system_uses_light == 1 {
        AppTheme::Light
    } else {
        AppTheme::Dark
    })
}

/// Gets the appropriate icon path for the given theme and state.
///
/// `badge` marks the idle icon while something needs attention (a notice, or
/// macOS Secure Input). Busy states keep their normal icons. The menu line says
/// what's wrong, so the badge doesn't vary by level.
pub fn get_icon_path(theme: AppTheme, state: TrayIconState, badge: bool) -> &'static str {
    if badge && state == TrayIconState::Idle {
        return match theme {
            AppTheme::Dark => "resources/tray_idle_warning.png",
            AppTheme::Light => "resources/tray_idle_warning_dark.png",
            AppTheme::Colored => "resources/say_warning.png",
        };
    }
    match (theme, state) {
        // Dark theme uses light icons
        (AppTheme::Dark, TrayIconState::Idle) => "resources/tray_idle.png",
        (AppTheme::Dark, TrayIconState::Recording) => "resources/tray_recording.png",
        (AppTheme::Dark, TrayIconState::Transcribing) => "resources/tray_transcribing.png",
        // Light theme uses dark icons
        (AppTheme::Light, TrayIconState::Idle) => "resources/tray_idle_dark.png",
        (AppTheme::Light, TrayIconState::Recording) => "resources/tray_recording_dark.png",
        (AppTheme::Light, TrayIconState::Transcribing) => "resources/tray_transcribing_dark.png",
        // Colored theme uses the app icon (for Linux)
        (AppTheme::Colored, TrayIconState::Idle) => "resources/say.png",
        (AppTheme::Colored, TrayIconState::Recording) => "resources/recording.png",
        (AppTheme::Colored, TrayIconState::Transcribing) => "resources/transcribing.png",
    }
}

/// Sets the recording state shown by the tray (icon + Cancel/model menu).
pub fn set_tray_state(app: &AppHandle, state: TrayIconState) {
    sync_tray_with(app, |inner| inner.icon_state = state);
}

/// Whether a dictation is recording, transcribing or delivering. Every start,
/// finish and cancel sets the tray state, so it's the record of that.
pub fn dictation_in_progress(app: &AppHandle) -> bool {
    app.try_state::<TrayState>()
        .is_some_and(|state| state.lock().icon_state.is_busy())
}

/// Re-syncs the tray after something other than the recording state changed
/// (theme, Secure Input warning, notices). The recording state itself is
/// preserved.
pub fn refresh_tray_icon(app: &AppHandle) {
    sync_tray(app);
}

/// Re-syncs the tray after something the menu depends on changed (model
/// list/selection/loaded state, language, settings).
pub fn update_tray_menu(app: &AppHandle) {
    sync_tray(app);
}

/// Records the current desired tray state and schedules one apply on the main
/// thread (or lets an already-pending apply pick it up). Never blocks on the
/// main thread.
///
/// The snapshot (settings, model list, loaded state) is computed on the
/// *calling* thread on purpose: the main-thread applier must not take manager
/// locks that a worker may hold across slow work (see #1716).
pub fn sync_tray(app: &AppHandle) {
    sync_tray_with(app, |_| {});
}

fn sync_tray_with(app: &AppHandle, update: impl FnOnce(&mut TrayInner)) {
    let Some(state) = app.try_state::<TrayState>() else {
        return;
    };

    // Record intent and claim a sequence number in one critical section, so
    // sequence order == the order in which state changes were requested.
    let (seq, icon_state) = {
        let mut inner = state.lock();
        update(&mut inner);
        inner.next_seq += 1;
        (inner.next_seq, inner.icon_state)
    };

    // Tray not built yet (early secure-input monitor callbacks). The intent
    // is kept and picked up by the first sync after the tray exists.
    if app.try_state::<TrayIcon>().is_none() {
        return;
    }

    let desired = compute_desired(app, icon_state);

    // Decode the icon off the main thread, once per path, outside the lock.
    let needs_icon = !state.lock().icons.contains_key(desired.icon_path);
    let loaded_icon = if needs_icon {
        match load_tray_icon(
            app.path()
                .resolve(desired.icon_path, tauri::path::BaseDirectory::Resource),
        ) {
            Ok(image) => Some(split_frames(image)),
            Err(err) => {
                error!("Failed to load tray icon '{}': {err}", desired.icon_path);
                None
            }
        }
    } else {
        None
    };

    let schedule = {
        let mut inner = state.lock();
        if let Some(frames) = loaded_icon {
            inner.icons.insert(desired.icon_path, frames);
        }
        if seq < inner.desired_seq {
            // A request triggered after this one already stored its snapshot
            // (and scheduled an apply). Ours is stale; drop it.
            trace!(
                "tray sync: request {seq} superseded by {}",
                inner.desired_seq
            );
            return;
        }
        inner.desired = Some(desired);
        inner.desired_seq = seq;
        // If an apply is already pending it will read the snapshot we just
        // stored; otherwise schedule one.
        !std::mem::replace(&mut inner.pending, true)
    };

    if schedule {
        post_apply(app);
    } else {
        trace!("tray sync: apply already pending");
    }
}

fn compute_desired(app: &AppHandle, icon_state: TrayIconState) -> TrayDesired {
    let settings = settings::get_settings(app);
    let theme = get_current_theme(app);
    let secure_input = crate::secure_input::tray_warning_active(app);
    let notice = notices::tray_headline(app);
    let badge = secure_input || notice.is_some();
    TrayDesired {
        icon_path: get_icon_path(theme, icon_state, badge),
        menu: MenuInputs {
            busy: icon_state.is_busy(),
            secure_input,
            notice: notice.map(|notice| notice.code),
            update: crate::updates::offered(app, settings.auto_update),
            recent: recent_lines(app),
            #[cfg(target_os = "macos")]
            window: crate::menu_window::Inputs::new(
                app,
                &settings,
                icon_state == TrayIconState::Recording,
            ),
            locale: settings.app_language,
        },
    }
}

/// How many recent dictations the menu offers to copy.
const RECENT_COUNT: usize = 3;
/// How much of each it shows.
const RECENT_CHARS: usize = 50;

/// The menu item id of a recent dictation.
#[cfg(not(target_os = "macos"))]
pub const RECENT_PREFIX: &str = "recent_";

fn recent_lines(app: &AppHandle) -> Vec<(i64, String)> {
    let Some(history) = app.try_state::<std::sync::Arc<crate::managers::history::HistoryManager>>()
    else {
        return Vec::new();
    };
    history
        .recent_texts(RECENT_COUNT)
        .into_iter()
        .map(|(id, text)| (id, short_line(&text)))
        .collect()
}

/// One line of at most `RECENT_CHARS` characters, cut with an ellipsis.
fn short_line(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= RECENT_CHARS {
        line
    } else {
        let cut: String = line.chars().take(RECENT_CHARS - 1).collect();
        format!("{}…", cut.trim_end())
    }
}

fn post_apply(app: &AppHandle) {
    let handle = app.clone();
    if let Err(err) = app.run_on_main_thread(move || apply_on_main(&handle)) {
        // Event loop is gone (shutdown). Clear `pending` so a later call, if
        // any, doesn't wait forever for an apply that will never run.
        error!("Failed to dispatch tray update to the main thread: {err}");
        if let Some(state) = app.try_state::<TrayState>() {
            state.lock().pending = false;
        }
    }
}

/// The single writer to the native tray. Runs on the main thread.
fn apply_on_main(app: &AppHandle) {
    let Some(state) = app.try_state::<TrayState>() else {
        return;
    };
    let Some(tray) = app.try_state::<TrayIcon>() else {
        return;
    };

    let started = Instant::now();
    let (desired, icon, icon_changed, menu_changed) = {
        let mut inner = state.lock();
        inner.pending = false;
        let Some(desired) = inner.desired.clone() else {
            return;
        };
        let icon_changed = inner.applied_icon != Some(desired.icon_path);
        let menu_changed = inner.applied_menu.as_ref() != Some(&desired.menu);
        if !icon_changed && !menu_changed {
            trace!("tray apply: nothing changed");
            return;
        }
        let icon = inner
            .icons
            .get(desired.icon_path)
            .and_then(|frames| frames.first())
            .cloned();
        (desired, icon, icon_changed, menu_changed)
    };

    // Each part is recorded as applied only if its native call succeeded, so a
    // transient failure is retried on the next sync instead of being
    // remembered as displayed.
    let mut icon_ok = false;
    if icon_changed {
        match icon {
            Some(image) => match show_icon(&tray, image, desired.icon_path) {
                Ok(()) => icon_ok = true,
                Err(err) => error!("Failed to update tray icon '{}': {err}", desired.icon_path),
            },
            None => error!("Tray icon '{}' is not loaded", desired.icon_path),
        }
    }

    let mut menu_ok = false;
    if menu_changed {
        menu_ok = show_menu(app, &tray, &desired.menu);
    }

    {
        let mut inner = state.lock();
        if icon_ok {
            inner.applied_icon = Some(desired.icon_path);
            inner.frame = 0;
            let frames = inner.icons.get(desired.icon_path).map_or(0, Vec::len);
            if frames > 1 && !inner.animating && !reduce_motion() {
                inner.animating = true;
                animate(app);
            }
        }
        if menu_ok {
            inner.applied_menu = Some(desired.menu.clone());
        }
    }

    debug!(
        "tray apply: icon={} menu={} busy={} took={:?}",
        if icon_changed {
            desired.icon_path
        } else {
            "unchanged"
        },
        if menu_changed { "rebuilt" } else { "unchanged" },
        desired.menu.busy,
        started.elapsed()
    );
}

/// Returns whether it's on display.
#[cfg(target_os = "macos")]
fn show_menu(app: &AppHandle, tray: &TrayIcon, inputs: &MenuInputs) -> bool {
    let strings = get_tray_translations(Some(inputs.locale.clone()));
    let mut notices = Vec::new();
    let mut tooltip = tray_tooltip(app);
    if inputs.secure_input {
        // The window has a symbol of its own for it.
        let warning = strings.secure_input_warning.trim_start_matches(['⚠', ' ']);
        tooltip = format!("{tooltip} — {warning}");
        notices.push(warning.to_string());
    }
    if let Some(code) = inputs.notice {
        notices.push(code.tray_title(&strings).to_string());
    }
    if let Err(err) = tray.set_tooltip(Some(tooltip)) {
        error!("Failed to set tray tooltip: {err}");
    }
    let shown = crate::menu_window::show(
        &inputs.window,
        inputs.busy,
        notices,
        &inputs.recent,
        &strings,
    );
    if !shown {
        error!("The menu bar window didn't take its state");
    }
    shown
}

/// Returns whether it's on display.
#[cfg(not(target_os = "macos"))]
fn show_menu(app: &AppHandle, tray: &TrayIcon, inputs: &MenuInputs) -> bool {
    match build_menu(app, inputs) {
        Ok((menu, tooltip)) => match tray.set_menu(Some(menu)) {
            Ok(()) => {
                // Best-effort: logged, not retried. The tooltip is cosmetic
                // and can only fail on Windows, where a failing
                // Shell_NotifyIcon call means the icon is failing too.
                // Reporting it would re-run the full menu
                // rebuild on every sync for the cheapest mutation.
                if let Err(err) = tray.set_tooltip(Some(tooltip)) {
                    error!("Failed to set tray tooltip: {err}");
                }
                return true;
            }
            Err(err) => error!("Failed to set tray menu: {err}"),
        },
        Err(err) => error!("Failed to build tray menu: {err}"),
    }
    false
}

/// Plays the frames of the current icon until one without any is shown.
fn animate(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(FRAME_TIME).await;
            let Some(state) = app.try_state::<TrayState>() else {
                return;
            };
            if !state.lock().animating {
                return;
            }
            let handle = app.clone();
            if app
                .run_on_main_thread(move || show_next_frame(&handle))
                .is_err()
            {
                return;
            }
        }
    });
}

/// Runs on the main thread, like every other change to the icon.
fn show_next_frame(app: &AppHandle) {
    let (Some(state), Some(tray)) = (app.try_state::<TrayState>(), app.try_state::<TrayIcon>())
    else {
        return;
    };
    let next = {
        let mut inner = state.lock();
        let Some(path) = inner.applied_icon else {
            return;
        };
        let count = inner.icons.get(path).map_or(0, Vec::len);
        if count > 1 {
            inner.frame = (inner.frame + 1) % count;
            Some((inner.icons[path][inner.frame].clone(), path))
        } else {
            inner.animating = false;
            None
        }
    };
    if let Some((image, path)) = next {
        if let Err(err) = show_icon(&tray, image, path) {
            trace!("Failed to show a tray frame: {err}");
        }
    }
}

/// macOS colours a template icon to suit the menu bar, but then in one colour
/// only. The recording icon has a red light, so it's given the right ink here.
fn show_icon(tray: &TrayIcon, image: Image<'static>, path: &str) -> tauri::Result<()> {
    #[cfg(target_os = "macos")]
    if path.contains("recording") {
        let ink = if menu_bar_is_dark(tray) { 255 } else { 0 };
        return tray.set_icon_with_as_template(Some(with_ink(&image, ink)), false);
    }
    let _ = path;
    tray.set_icon_with_as_template(Some(image), true)
}

/// Repaints the black or white parts of an icon, leaving the coloured ones.
#[cfg(any(target_os = "macos", test))]
fn with_ink(image: &Image<'_>, ink: u8) -> Image<'static> {
    let mut rgba = image.rgba().to_vec();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        if pixel[0] == pixel[1] && pixel[1] == pixel[2] {
            pixel[..3].fill(ink);
        }
    }
    Image::new_owned(rgba, image.width(), image.height())
}

/// The menu bar follows the wallpaper behind it, not the system's theme.
#[cfg(target_os = "macos")]
fn menu_bar_is_dark(tray: &TrayIcon) -> bool {
    use objc2_app_kit::NSAppearanceCustomization;

    tray.with_inner_tray_icon(|tray| {
        let mtm = objc2::MainThreadMarker::new()?;
        let button = tray.ns_status_item()?.button(mtm)?;
        let name = button.effectiveAppearance().name();
        Some(name.to_string().contains("Dark"))
    })
    .ok()
    .flatten()
    .unwrap_or(true)
}

/// "Reduce motion" in the system's accessibility settings.
fn reduce_motion() -> bool {
    #[cfg(target_os = "macos")]
    return objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
    #[cfg(not(target_os = "macos"))]
    false
}

/// Cuts an icon into its frames; one that isn't animated has just the one.
fn split_frames(image: Image<'static>) -> Vec<Image<'static>> {
    let (width, height) = (image.width(), image.height());
    if width <= FRAME_WIDTH || width % FRAME_WIDTH != 0 {
        return vec![image];
    }
    let (row, frame_row) = (width as usize * 4, FRAME_WIDTH as usize * 4);
    (0..(width / FRAME_WIDTH) as usize)
        .map(|frame| {
            let start = frame * frame_row;
            let rgba = image
                .rgba()
                .chunks_exact(row)
                .flat_map(|line| &line[start..start + frame_row])
                .copied()
                .collect();
            Image::new_owned(rgba, FRAME_WIDTH, height)
        })
        .collect()
}

fn load_tray_icon(resolved_icon_path: tauri::Result<PathBuf>) -> tauri::Result<Image<'static>> {
    let resolved_icon_path = resolved_icon_path?;
    Image::from_path(&resolved_icon_path).map(Image::to_owned)
}

/// "Parrot 1.0.2 (12)", the version as Apple writes it.
pub fn tray_tooltip(app: &AppHandle) -> String {
    let name = if cfg!(debug_assertions) {
        "Parrot (Dev)"
    } else {
        "Parrot"
    };
    format!("{name} {}", crate::version::this(app))
}

/// Builds the tray menu and tooltip for the given inputs. Pure with respect
/// to app state: everything it depends on is in `inputs`, plus the
/// process-constant `HANDY_DISABLE_UPDATER` env flag behind
/// `update_checks_forced_disabled()`, which cannot change during a run.
#[cfg(not(target_os = "macos"))]
fn build_menu(app: &AppHandle, inputs: &MenuInputs) -> tauri::Result<(Menu<tauri::Wry>, String)> {
    let strings = get_tray_translations(Some(inputs.locale.clone()));

    // Secure Input warning entry (macOS): clicking opens the settings window
    // where the full warning banner explains the situation. Locales that
    // haven't translated the key yet get the English string rather than a
    // blank menu item (build.rs emits "" for missing keys).
    let secure_input_warning = if inputs.secure_input {
        let label = if strings.secure_input_warning.is_empty() {
            get_tray_translations(Some("en".to_string())).secure_input_warning
        } else {
            strings.secure_input_warning.clone()
        };
        Some(MenuItem::with_id(
            app,
            "secure_input_warning",
            &label,
            true,
            None::<&str>,
        )?)
    } else {
        None
    };

    // Clicking opens the window, where the footer has the details.
    let notice_line = inputs
        .notice
        .map(|code| {
            let label = code.tray_title(&strings);
            MenuItem::with_id(app, "notice", label, true, None::<&str>)
        })
        .transpose()?;

    let update_line = inputs
        .update
        .as_ref()
        .map(|_| MenuItem::with_id(app, "update", &strings.update, true, None::<&str>))
        .transpose()?;

    // Platform-specific accelerators
    #[cfg(target_os = "macos")]
    let (settings_accelerator, quit_accelerator) = (Some("Cmd+,"), Some("Cmd+Q"));
    #[cfg(not(target_os = "macos"))]
    let (settings_accelerator, quit_accelerator) = (Some("Ctrl+,"), Some("Ctrl+Q"));

    // Create common menu items
    let settings_i = MenuItem::with_id(
        app,
        "settings",
        &strings.settings,
        true,
        settings_accelerator,
    )?;
    let quit_i = MenuItem::with_id(app, "quit", &strings.quit, true, quit_accelerator)?;
    let separator = || PredefinedMenuItem::separator(app);

    // Under "Open Parrot": the last dictations, each copied when clicked.
    let recent_items = inputs
        .recent
        .iter()
        .map(|(id, line)| {
            MenuItem::with_id(
                app,
                format!("{RECENT_PREFIX}{id}"),
                line,
                true,
                None::<&str>,
            )
        })
        .collect::<tauri::Result<Vec<_>>>()?;
    let recent_heading = (!recent_items.is_empty())
        .then(|| MenuItem::with_id(app, "recent", &strings.recent, false, None::<&str>))
        .transpose()?;

    let cancel_i = inputs
        .busy
        .then(|| MenuItem::with_id(app, "cancel", &strings.cancel, true, None::<&str>))
        .transpose()?;
    let separators = (0..3)
        .map(|_| separator())
        .collect::<tauri::Result<Vec<_>>>()?;
    let mut items: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> = Vec::new();
    if let Some(cancel_i) = &cancel_i {
        items.push(cancel_i);
        items.push(&separators[0]);
    }
    items.push(&settings_i);
    if let Some(heading) = &recent_heading {
        items.push(&separators[1]);
        items.push(heading);
        for item in &recent_items {
            items.push(item);
        }
    }
    items.push(&separators[2]);
    items.push(&quit_i);
    let menu = Menu::with_items(app, &items)?;

    // Warnings and the update go on top, so they're seen first.
    let mut tooltip = tray_tooltip(app);
    let mut position = 0;
    if let Some(warning_item) = secure_input_warning {
        menu.insert(&warning_item, position)?;
        position += 1;
        tooltip = format!("{} — {}", tooltip, warning_item.text().unwrap_or_default());
    }
    if let Some(notice_item) = notice_line {
        menu.insert(&notice_item, position)?;
        position += 1;
    }
    if let Some(update_item) = update_line {
        menu.insert(&update_item, position)?;
        position += 1;
    }
    if position > 0 {
        menu.insert(&separator()?, position)?;
    }

    Ok((menu, tooltip))
}

/// Whether Handy shows a tray (menu bar) icon: the setting is on and `--no-tray`
/// wasn't passed. See AGENTS.md "Window and tray behavior".
pub fn tray_enabled(settings: &settings::AppSettings, cli: &crate::cli::CliArgs) -> bool {
    settings.show_tray_icon && !cli.no_tray
}

/// [`tray_enabled`] for the running app.
pub fn tray_enabled_for(app: &AppHandle) -> bool {
    let cli = app
        .try_state::<crate::cli::CliArgs>()
        .map(|args| args.inner().clone())
        .unwrap_or_default();
    tray_enabled(&settings::get_settings(app), &cli)
}

/// Whether this launch starts as if the window had been closed. The setting needs
/// somewhere to live (tray, or macOS Dock); `--start-hidden` always applies.
pub fn starts_hidden(settings: &settings::AppSettings, cli: &crate::cli::CliArgs) -> bool {
    if cli.start_hidden {
        return true;
    }
    settings.start_hidden && (cfg!(target_os = "macos") || tray_enabled(settings, cli))
}

pub fn set_tray_visibility(app: &AppHandle, visible: bool) {
    let tray = app.state::<TrayIcon>();
    if let Err(e) = tray.set_visible(visible) {
        error!("Failed to set tray visibility: {}", e);
    } else {
        info!("Tray visibility set to: {}", visible);
        #[cfg(target_os = "macos")]
        crate::menu_window::attach(app, &tray);
    }
}

/// Recovery for the macOS tray-disappearance bug (#1948, tauri-apps/tauri#12060):
/// the `NSStatusItem` can silently vanish with no error surfaced to the app.
/// Hiding and re-showing the tray recreates it with its current icon, menu and
/// tooltip. Called when the user "relaunches" Handy while it is already running
/// (`RunEvent::Reopen` for Spotlight/Finder/Dock, the single-instance callback
/// for a second process) — the natural "where did my icon go?" moment — so a
/// relaunch brings the icon back without a full quit.
#[cfg(target_os = "macos")]
pub fn recreate_tray_icon(app: &AppHandle) {
    if !tray_enabled_for(app) {
        return;
    }
    let Some(tray) = app.try_state::<TrayIcon>() else {
        return;
    };
    info!("Recreating tray icon on relaunch");
    if let Err(e) = tray.set_visible(false).and_then(|_| tray.set_visible(true)) {
        error!("Failed to recreate tray icon: {}", e);
    }
    crate::menu_window::attach(app, &tray);
}

#[cfg(test)]
mod startup_tests {
    use super::{starts_hidden, tray_enabled};
    use crate::cli::CliArgs;
    use crate::settings::get_default_settings;

    fn case(tray_setting: bool, hidden_setting: bool, no_tray: bool, start_hidden: bool) -> bool {
        let mut settings = get_default_settings();
        settings.show_tray_icon = tray_setting;
        settings.start_hidden = hidden_setting;
        let cli = CliArgs {
            no_tray,
            start_hidden,
            ..Default::default()
        };
        starts_hidden(&settings, &cli)
    }

    #[test]
    fn no_tray_flag_turns_the_tray_off() {
        let settings = get_default_settings();
        assert!(tray_enabled(&settings, &CliArgs::default()));
        let cli = CliArgs {
            no_tray: true,
            ..Default::default()
        };
        assert!(!tray_enabled(&settings, &cli));
    }

    #[test]
    fn start_hidden_with_tray() {
        assert!(!case(true, false, false, false));
        assert!(case(true, true, false, false));
        assert!(case(true, false, false, true));
    }

    #[test]
    fn start_hidden_flag_is_honored_without_tray() {
        assert!(case(false, false, false, true));
        assert!(case(true, false, true, true));
    }

    #[test]
    fn start_hidden_setting_without_tray_depends_on_platform() {
        let expected = cfg!(target_os = "macos");
        assert_eq!(case(false, true, false, false), expected);
        assert_eq!(case(true, true, true, false), expected);
    }
}

#[cfg(test)]
mod tests {
    use super::{get_icon_path, load_tray_icon, AppTheme, MenuInputs, TrayDesired, TrayIconState};
    use super::{short_line, split_frames, with_ink, Image};

    fn inputs(busy: bool) -> MenuInputs {
        MenuInputs {
            busy,
            secure_input: false,
            notice: None,
            update: None,
            recent: Vec::new(),
            locale: "en".to_string(),
            #[cfg(target_os = "macos")]
            window: crate::menu_window::test_inputs(),
        }
    }

    #[test]
    fn a_recent_line_is_one_short_line() {
        assert_eq!(short_line("Hello\n  world"), "Hello world");
        let long = "Надо сегодня выпустить обновление Parrot и проверить всё как следует";
        let line = short_line(long);
        assert_eq!(line.chars().count(), 50);
        assert!(line.ends_with('…'));
    }

    #[test]
    fn tray_icon_resolution_failure_is_returned_instead_of_panicking() {
        assert!(load_tray_icon(Err(tauri::Error::UnknownPath)).is_err());
    }

    #[test]
    fn tray_icon_returns_err_when_file_does_not_exist() {
        let dir = tempfile::tempdir().expect("failed to create tempdir");
        let missing = dir.path().join("does_not_exist.png");
        assert!(load_tray_icon(Ok(missing)).is_err());
    }

    #[test]
    fn busy_icons_are_animations_and_keep_their_red_light() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let frames = |path: &str| split_frames(Image::from_path(root.join(path)).unwrap());
        assert_eq!(frames("resources/tray_idle.png").len(), 1);
        assert_eq!(frames("resources/say.png").len(), 1);
        for path in [
            "resources/tray_recording.png",
            "resources/tray_transcribing_dark.png",
        ] {
            let frames = frames(path);
            assert_eq!(frames.len(), 12, "{path}");
            assert!(frames.iter().all(|f| (f.width(), f.height()) == (92, 72)));
            assert_ne!(frames[0].rgba(), frames[6].rgba(), "{path}");
        }

        let light = frames("resources/tray_recording.png").remove(0);
        let dark = with_ink(&light, 0);
        let count = |image: &Image<'_>, test: fn(&[u8]) -> bool| {
            image
                .rgba()
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| test(*p))
                .count()
        };
        let red = |p: &[u8]| p[3] > 200 && p[0] > 200 && p[1] < 100;
        assert!(count(&light, red) > 50);
        assert_eq!(count(&light, red), count(&dark, red));
        assert_eq!(count(&dark, |p| p[3] > 200 && p[1] > 200), 0);
    }

    #[test]
    fn recording_and_transcribing_share_a_menu() {
        // The icon differs but the menu inputs are identical, so a
        // Recording -> Transcribing transition must not rebuild the menu.
        let recording = TrayDesired {
            icon_path: "resources/tray_recording.png",
            menu: inputs(TrayIconState::Recording.is_busy()),
        };
        let transcribing = TrayDesired {
            icon_path: "resources/tray_transcribing.png",
            menu: inputs(TrayIconState::Transcribing.is_busy()),
        };
        assert_ne!(recording.icon_path, transcribing.icon_path);
        assert_eq!(recording.menu, transcribing.menu);
    }

    #[test]
    fn the_badge_shows_at_idle_only_and_exists() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        for theme in [AppTheme::Dark, AppTheme::Light, AppTheme::Colored] {
            let badged = get_icon_path(theme.clone(), TrayIconState::Idle, true);
            assert_ne!(
                badged,
                get_icon_path(theme.clone(), TrayIconState::Idle, false)
            );
            assert!(root.join(badged).is_file(), "{badged} is missing");
            assert_eq!(
                get_icon_path(theme.clone(), TrayIconState::Recording, true),
                get_icon_path(theme, TrayIconState::Recording, false)
            );
        }
    }

    #[test]
    fn idle_and_busy_menus_differ() {
        assert_ne!(inputs(false), inputs(true));
    }
}
