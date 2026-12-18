//! Where the user's AI keys are kept: the macOS Keychain, which encrypts them
//! and lets only Parrot read them. Other systems still keep them in the settings
//! file.

use std::collections::HashMap;

use log::{error, info};
use tauri::AppHandle;

use crate::settings::{self, AppSettings};

#[cfg(all(target_os = "macos", not(test)))]
mod keychain {
    use security_framework::item::{ItemClass, ItemSearchOptions, Reference, SearchResult};
    use security_framework::passwords::{get_generic_password, set_generic_password};

    /// What the items are called in Keychain Access.
    const SERVICE: &str = "co.superdone.parrot.ai-key";
    /// Up to 0.3.1, see `renamed.rs`.
    const OLD_SERVICE: &str = "co.superdone.say.ai-key";
    /// `errSecItemNotFound`.
    const NOT_FOUND: i32 = -25300;

    pub fn read(provider_id: &str) -> Option<String> {
        read_from(SERVICE, provider_id).unwrap_or_else(|e| {
            log::error!("Could not read the AI key from the Keychain: {e}");
            None
        })
    }

    fn read_from(service: &str, provider_id: &str) -> Result<Option<String>, String> {
        match get_generic_password(service, provider_id) {
            Ok(key) => String::from_utf8(key).map(Some).map_err(|e| e.to_string()),
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn write(provider_id: &str, key: &str) -> Result<(), String> {
        save(provider_id, key)?;
        match delete(OLD_SERVICE, provider_id) {
            Err(e) if !key.is_empty() => {
                log::warn!("Could not delete the AI key under the old name: {e}");
                Ok(())
            }
            result => result,
        }
    }

    fn save(provider_id: &str, key: &str) -> Result<(), String> {
        // Also before saving: an item keeps the owner it was made by, and macOS
        // asks for the Mac's password whenever another one reads it.
        delete(SERVICE, provider_id)?;
        if key.is_empty() {
            return Ok(());
        }
        set_generic_password(SERVICE, provider_id, key.as_bytes()).map_err(|e| e.to_string())
    }

    /// macOS asks the user before it gives the new Parrot the old one's item. That
    /// goes only once the key can be read back under the new name.
    pub fn take_over(provider_id: &str) -> Result<(), String> {
        if read_from(SERVICE, provider_id)?.is_none() {
            let key = read_from(OLD_SERVICE, provider_id)?.ok_or("there is none")?;
            save(provider_id, &key)?;
            if read_from(SERVICE, provider_id)?.as_deref() != Some(key.as_str()) {
                return Err("it reads back differently".to_string());
            }
        }
        if let Err(e) = delete(OLD_SERVICE, provider_id) {
            log::warn!("Could not delete the AI key under the old name: {e}");
        }
        Ok(())
    }

    /// `delete_generic_password` refuses an item made by a Parrot signed with
    /// another certificate, as the first versions were. Deleting what a search
    /// found doesn't, and never shows a prompt.
    fn delete(service: &str, provider_id: &str) -> Result<(), String> {
        for item in find(service, provider_id)? {
            if let SearchResult::Ref(Reference::KeychainItem(item)) = item {
                item.delete();
            }
        }
        if find(service, provider_id)?.is_empty() {
            Ok(())
        } else {
            Err("the Keychain kept the item".to_string())
        }
    }

    /// Finds the item without reading the key in it.
    fn find(service: &str, provider_id: &str) -> Result<Vec<SearchResult>, String> {
        let found = ItemSearchOptions::new()
            .class(ItemClass::generic_password())
            .service(service)
            .account(provider_id)
            .load_refs(true)
            .search();
        match found {
            Err(e) if e.code() == NOT_FOUND => Ok(Vec::new()),
            found => found.map_err(|e| e.to_string()),
        }
    }
}

/// Moves the key to the item with Parrot's new name.
pub fn take_over_ai_key(provider_id: &str) -> Result<(), String> {
    #[cfg(all(target_os = "macos", not(test)))]
    return keychain::take_over(provider_id);
    #[cfg(not(all(target_os = "macos", not(test))))]
    {
        let _ = provider_id;
        Ok(())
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
