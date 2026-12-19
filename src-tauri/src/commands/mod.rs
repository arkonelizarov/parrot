pub mod audio;
pub mod history;
pub mod models;

use crate::settings::{
    get_settings, update_checks_forced_disabled, write_settings, AppSettings, LogLevel,
};
use crate::utils::cancel_current_operation;
use tauri::{AppHandle, Manager};
use tauri_plugin_opener::OpenerExt;

#[tauri::command]
#[specta::specta]
pub fn cancel_operation(app: AppHandle) {
    cancel_current_operation(&app);
}

#[tauri::command]
#[specta::specta]
pub fn is_update_checks_locked() -> bool {
    update_checks_forced_disabled()
}

#[tauri::command]
#[specta::specta]
pub fn get_app_settings(app: AppHandle) -> Result<AppSettings, String> {
    let mut settings = get_settings(&app);
    // What really is, not what was chosen.
    settings.autostart_enabled = crate::autostart::is_on(&app);
    settings.keyboard_implementation = crate::shortcut::implementation(&settings);
    Ok(settings)
}

#[tauri::command]
#[specta::specta]
pub fn get_default_settings() -> Result<AppSettings, String> {
    Ok(crate::settings::get_default_settings())
}

#[specta::specta]
#[tauri::command]
pub fn set_log_level(app: AppHandle, level: LogLevel) -> Result<(), String> {
    let tauri_log_level: tauri_plugin_log::LogLevel = level.into();
    let log_level: log::Level = tauri_log_level.into();
    // Update the file log level atomic so the filter picks up the new level
    crate::FILE_LOG_LEVEL.store(
        log_level.to_level_filter() as u8,
        std::sync::atomic::Ordering::Relaxed,
    );

    let mut settings = get_settings(&app);
    settings.log_level = level;
    write_settings(&app, settings);

    Ok(())
}

#[specta::specta]
#[tauri::command]
pub fn open_recordings_folder(app: AppHandle) -> Result<(), String> {
    let app_data_dir = crate::portable::app_data_dir(&app)
        .map_err(|e| format!("Failed to get app data directory: {}", e))?;

    let recordings_dir = app_data_dir.join("recordings");

    let path = recordings_dir.to_string_lossy().as_ref().to_string();
    app.opener()
        .open_path(path, None::<String>)
        .map_err(|e| format!("Failed to open recordings folder: {}", e))?;

    Ok(())
}

/// Try to initialize Enigo (keyboard/mouse simulation).
/// On macOS, this will return an error if accessibility permissions are not granted.
#[specta::specta]
#[tauri::command]
pub fn initialize_enigo(app: AppHandle) -> Result<(), String> {
    use crate::input::EnigoState;

    // Check if already initialized
    if app.try_state::<EnigoState>().is_some() {
        log::debug!("Enigo already initialized");
        return Ok(());
    }

    // Try to initialize
    match EnigoState::new() {
        Ok(enigo_state) => {
            app.manage(enigo_state);
            log::info!("Enigo initialized successfully after permission grant");
            Ok(())
        }
        Err(e) => {
            if cfg!(target_os = "macos") {
                log::warn!(
                    "Failed to initialize Enigo: {} (accessibility permissions may not be granted)",
                    e
                );
            } else {
                log::warn!("Failed to initialize Enigo: {}", e);
            }
            Err(format!("Failed to initialize input system: {}", e))
        }
    }
}

/// Marker state to track if shortcuts have been initialized.
pub struct ShortcutsInitialized;

/// Initialize keyboard shortcuts.
/// On macOS, this should be called after accessibility permissions are granted.
/// This is idempotent - calling it multiple times is safe.
#[specta::specta]
#[tauri::command]
pub fn initialize_shortcuts(app: AppHandle) -> Result<(), String> {
    // Check if already initialized
    if app.try_state::<ShortcutsInitialized>().is_some() {
        log::debug!("Shortcuts already initialized");
        return Ok(());
    }

    // Initialize shortcuts
    crate::shortcut::init_shortcuts(&app);

    // Mark as initialized before reconciling the macOS Secure Input fallback.
    app.manage(ShortcutsInitialized);
    crate::secure_input::reconcile_fallback(&app);

    log::info!("Shortcuts initialized successfully");
    Ok(())
}

pub fn shortcuts_initialized(app: &AppHandle) -> bool {
    app.try_state::<ShortcutsInitialized>().is_some()
}

/// Mark onboarding as finished; called when its last screen closes, so quitting
/// midway resumes the flow. Turns on Auto-launch, which waits until here so that
/// a login never opens an unfinished setup.
#[specta::specta]
#[tauri::command]
pub fn complete_onboarding(app: AppHandle) -> Result<(), String> {
    let mut settings = crate::settings::get_settings(&app);
    if !finishes_setup(&mut settings, crate::updates::runs_from_a_disk_image()) {
        return Ok(());
    }
    let turn_on = wants_auto_launch(&mut settings);
    crate::settings::write_settings(&app, settings);
    if !turn_on {
        return Ok(());
    }
    // Setup is done either way, and the icon shows that it is off.
    if let Err(e) = crate::shortcut::change_autostart_setting(app, true) {
        log::warn!("Could not turn Auto-launch on after setup: {e}");
    }
    Ok(())
}

/// `false` if setup was finished before: it can come back for a missing permission,
/// and Auto-launch is the user's choice by then. On a disk image it doesn't count: it
/// will once Parrot is where it stays.
fn finishes_setup(settings: &mut AppSettings, in_disk_image: bool) -> bool {
    !in_disk_image && !std::mem::replace(&mut settings.onboarding_completed, true)
}

/// Not if it was turned off while Parrot was on the disk image.
fn wants_auto_launch(settings: &mut AppSettings) -> bool {
    settings.autostart_in_disk_image.take() != Some(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::get_default_settings;

    #[test]
    fn only_the_first_setup_turns_auto_launch_on() {
        let mut settings = get_default_settings();
        assert!(!settings.autostart_enabled);
        assert!(finishes_setup(&mut settings, false));
        assert!(!finishes_setup(&mut settings, false));
    }

    #[test]
    fn setup_on_a_disk_image_does_not_count() {
        let mut settings = get_default_settings();
        assert!(!finishes_setup(&mut settings, true));
        assert!(!settings.onboarding_completed);
        // Moved to Applications, it is the first one.
        assert!(wants_auto_launch(&mut settings));
        assert!(finishes_setup(&mut settings, false));
    }

    #[test]
    fn auto_launch_turned_off_on_a_disk_image_stays_off() {
        let mut settings = get_default_settings();
        crate::autostart::remember(&mut settings, false, true);
        assert!(!wants_auto_launch(&mut settings));
        assert_eq!(settings.autostart_in_disk_image, None);
    }
}
