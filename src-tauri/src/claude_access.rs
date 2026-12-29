//! Whether Claude may use Parrot. Only a click in the window turns it on, and only an
//! exact `true` in the settings file counts: anything else is off. Everything that acts
//! for Claude reads it anew each time, so turning it off works at once.
//!
//! It's an ordinary setting. Whoever can change that file can also read the history and
//! the dictionary next to it, so this protects from Claude and not from other programs.

use std::path::Path;

use log::warn;
use tauri::{AppHandle, Manager};
use tauri_plugin_opener::OpenerExt;

use crate::{settings, utils};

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

/// Fails if it isn't in the file: what the window shows is what Claude goes by.
#[tauri::command]
#[specta::specta]
pub fn change_claude_access_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    let before = settings::get_settings(&app);
    let after = settings::AppSettings {
        claude_access: enabled,
        // Each time it's turned on: maybe Claude was never connected.
        claude_to_connect: enabled,
        ..before.clone()
    };
    let was_there = before.claude_access && before.claude_to_connect;
    settings::write_settings(&app, after);
    if settings::are_saved(&app) {
        show_strip(&app, was_there, enabled);
        return Ok(());
    }
    settings::write_settings(&app, before);
    Err("The settings file can't be written.".into())
}

/// Opens the help on how to connect Claude. The window can't choose the address.
#[tauri::command]
#[specta::specta]
pub fn show_how_to_connect_claude(app: AppHandle) -> Result<(), String> {
    app.opener()
        .open_url(HELP, None::<&str>)
        .map_err(|e| e.to_string())?;
    let mut settings = settings::get_settings(&app);
    let was_there = settings.claude_access && settings.claude_to_connect;
    settings.claude_to_connect = false;
    settings::write_settings(&app, settings);
    show_strip(&app, was_there, false);
    Ok(())
}

/// The window says that Claude has to be connected, and is higher meanwhile.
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
