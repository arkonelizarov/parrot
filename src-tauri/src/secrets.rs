//! Where the user's AI keys are kept: the macOS Keychain, which encrypts them
//! and lets only Parrot read them. Other systems still keep them in the settings
//! file.

use std::collections::HashMap;

use log::{error, info};
use tauri::AppHandle;

use crate::settings::{self, AppSettings};

#[cfg(all(target_os = "macos", not(test)))]
mod keychain {
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password,
    };

    /// What the items are called in Keychain Access.
    const SERVICE: &str = "co.superdone.say.ai-key";
    /// `errSecItemNotFound`.
    const NOT_FOUND: i32 = -25300;

    pub fn read(provider_id: &str) -> Option<String> {
        match get_generic_password(SERVICE, provider_id) {
            Ok(key) => String::from_utf8(key).ok(),
            Err(e) if e.code() == NOT_FOUND => None,
            Err(e) => {
                log::error!("Could not read the AI key from the Keychain: {e}");
                None
            }
        }
    }

    pub fn write(provider_id: &str, key: &str) -> Result<(), String> {
        if key.is_empty() {
            return match delete_generic_password(SERVICE, provider_id) {
                Err(e) if e.code() != NOT_FOUND => Err(e.to_string()),
                _ => Ok(()),
            };
        }
        set_generic_password(SERVICE, provider_id, key.as_bytes()).map_err(|e| e.to_string())
    }
}

/// The key for a service, or an empty string.
pub fn ai_key(settings: &AppSettings, provider_id: &str) -> String {
    #[cfg(all(target_os = "macos", not(test)))]
    if let Some(key) = keychain::read(provider_id) {
        return key;
    }
    // On macOS, only a key the Keychain refused to take.
    settings
        .post_process_api_keys
        .get(provider_id)
        .cloned()
        .unwrap_or_default()
}

/// Keeps `key` for a service; an empty one removes it.
pub fn set_ai_key(app: &AppHandle, provider_id: &str, key: &str) -> Result<(), String> {
    #[cfg(all(target_os = "macos", not(test)))]
    let in_settings = {
        keychain::write(provider_id, key)?;
        ""
    };
    #[cfg(not(all(target_os = "macos", not(test))))]
    let in_settings = key;

    let mut settings = settings::get_settings(app);
    settings
        .post_process_api_keys
        .insert(provider_id.to_string(), in_settings.to_string());
    settings::write_settings(app, settings);
    Ok(())
}

/// Takes the keys an earlier version left in the settings file out of it.
pub fn move_keys_to_keychain(app: &AppHandle) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let saved: HashMap<String, String> = settings::get_settings(app)
        .post_process_api_keys
        .iter()
        .filter(|(_, key)| !key.is_empty())
        .map(|(id, key)| (id.clone(), key.clone()))
        .collect();
    if saved.is_empty() {
        return;
    }
    for (provider_id, key) in &saved {
        match set_ai_key(app, provider_id, key) {
            Ok(()) => info!("Moved the AI key for '{provider_id}' to the Keychain"),
            Err(e) => error!("Could not move the AI key for '{provider_id}': {e}"),
        }
    }
    // At once, rather than with the next change of a setting.
    settings::save_now(app);
}
