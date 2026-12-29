//! Whether Claude may use Parrot. Only a click in the window turns it on, and only an
//! exact `true` in the settings file counts: anything else is off. Everything that acts
//! for Claude reads it anew each time, so turning it off works at once.
//!
//! It's an ordinary setting. Whoever can change that file can also read the history and
//! the dictionary next to it, so this protects from Claude and not from other programs.

use std::path::Path;

use log::warn;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_opener::OpenerExt;

use crate::settings::{self, AppSettings};
use crate::{tray, utils};

/// How to connect Claude, step by step.
const HELP: &str = "https://superdone.co/parrot#claude";

pub fn is_on(settings_file: &Path) -> bool {
    std::fs::read(settings_file)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .is_some_and(|file| file["settings"]["claude_access"] == true)
}

pub fn is_on_for(app: &AppHandle) -> bool {
    crate::portable::resolve_app_data(app, settings::SETTINGS_STORE_PATH)
        .is_ok_and(|path| is_on(&path))
}

/// Whether both windows say that Claude has to be connected.
pub fn is_to_connect(settings: &AppSettings) -> bool {
    settings.claude_access && settings.claude_to_connect
}

/// Fails if it isn't in the file: what the windows show is what Claude goes by.
#[tauri::command]
#[specta::specta]
pub fn change_claude_access_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    let before = settings::get_settings(&app);
    let was_there = is_to_connect(&before);
    let is_saved = turn(before, enabled, |settings| {
        settings::write_settings(&app, settings);
        settings::are_saved(&app)
    });
    if !is_saved {
        return Err("The settings file can't be written.".into());
    }
    show_strip(&app, was_there, enabled);
    tell_windows(&app);
    Ok(())
}

/// Returns whether it's saved. If not, everything is as it was.
fn turn(before: AppSettings, enabled: bool, save: impl Fn(AppSettings) -> bool) -> bool {
    let after = AppSettings {
        claude_access: enabled,
        // Each time it's turned on: maybe Claude was never connected.
        claude_to_connect: enabled,
        ..before.clone()
    };
    let is_saved = save(after);
    if !is_saved {
        save(before);
    }
    is_saved
}

/// It can be changed in the main window and in the one under the menu bar icon.
fn tell_windows(app: &AppHandle) {
    tray::update_tray_menu(app);
    let _ = app.emit(
        "settings-changed",
        serde_json::json!({ "setting": "claude_access" }),
    );
}

/// Opens the help on how to connect Claude. The window can't choose the address.
#[tauri::command]
#[specta::specta]
pub fn show_how_to_connect_claude(app: AppHandle) -> Result<(), String> {
    app.opener()
        .open_url(HELP, None::<&str>)
        .map_err(|e| e.to_string())?;
    let mut settings = settings::get_settings(&app);
    let was_there = is_to_connect(&settings);
    settings.claude_to_connect = false;
    settings::write_settings(&app, settings);
    show_strip(&app, was_there, false);
    tell_windows(&app);
    Ok(())
}

/// The main window is higher while it says that Claude has to be connected. A hidden one
/// is freed after a while, and gets its height when it's built again.
fn show_strip(app: &AppHandle, was_there: bool, is_there: bool) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if was_there != is_there {
        if let Err(e) = utils::make_room_for_strip(&window, is_there) {
            warn!("Could not change the height of the window: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn what_is_not_saved_changes_nothing() {
        let before = settings::get_default_settings();
        let written = RefCell::new(Vec::new());
        let save = |works: bool| {
            let written = &written;
            move |settings: AppSettings| {
                written
                    .borrow_mut()
                    .push((settings.claude_access, is_to_connect(&settings)));
                works
            }
        };
        assert!(!turn(before.clone(), true, save(false)));
        assert_eq!(written.take(), [(true, true), (false, false)]);
        assert!(turn(before.clone(), true, save(true)));
        assert_eq!(written.take(), [(true, true)]);
        assert!(turn(before, false, save(true)));
        assert_eq!(written.take(), [(false, false)]);
    }

    #[test]
    fn nothing_is_left_to_do_with_the_access_off_or_the_help_seen() {
        let mut settings = settings::get_default_settings();
        assert!(!is_to_connect(&settings));
        settings.claude_to_connect = true;
        assert!(!is_to_connect(&settings));
        settings.claude_access = true;
        assert!(is_to_connect(&settings));
        settings.claude_to_connect = false;
        assert!(!is_to_connect(&settings));
    }

    #[test]
    fn only_an_exact_yes_counts() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings_store.json");
        assert!(!is_on(&path));
        for (text, on) in [
            (r#"{"settings":{"claude_access":true}}"#, true),
            (r#"{"settings":{"claude_access":false}}"#, false),
            (r#"{"settings":{"claude_access":"true"}}"#, false),
            (r#"{"settings":{"claude_access":1}}"#, false),
            (r#"{"settings":{"claude_access":[true]}}"#, false),
            (r#"{"settings":{}}"#, false),
            (r#"{"claude_access":true}"#, false),
            (r#"{"settings":{"claude_access":true}"#, false),
            ("true", false),
            ("", false),
        ] {
            std::fs::write(&path, text).unwrap();
            assert_eq!(is_on(&path), on, "{text}");
        }
    }
}
