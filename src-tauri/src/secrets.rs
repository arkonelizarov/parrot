//! Where the user's AI keys are kept: the macOS Keychain, which encrypts them
//! and lets only Parrot read them. Other systems still keep them in the settings
//! file.

use std::collections::HashMap;

use log::{error, info};
use tauri::AppHandle;

use crate::notices::{self, Notice, NoticeCode, NoticeSource};
use crate::settings::{self, AppSettings};

/// Where a key is kept, by the name of its account.
#[cfg(target_os = "macos")]
#[cfg_attr(test, allow(dead_code))]
trait Items {
    fn read(&self, account: &str) -> Result<Option<String>, String>;
    fn set(&mut self, account: &str, key: &str) -> Result<(), String>;
    fn delete(&mut self, account: &str) -> Result<(), String>;
}

/// The account a new key waits in while the old one is taken away.
#[cfg(target_os = "macos")]
fn waiting(account: &str) -> String {
    format!("{account}.new")
}

/// Puts `key` in place of the old one, or removes both if it is empty. The old one
/// has to be deleted, not overwritten: an item keeps the owner it was made by, and
/// macOS asks for the Mac's password whenever another one reads it. So the new one is
/// saved next to it first, and there is a key to read at every moment.
#[cfg(target_os = "macos")]
fn replace(items: &mut impl Items, account: &str, key: &str) -> Result<(), String> {
    let waiting = waiting(account);
    items.delete(&waiting)?;
    if key.is_empty() {
        return items.delete(account);
    }
    items.set(&waiting, key)?;
    let saved = match items.read(&waiting) {
        Ok(Some(saved)) if saved == key => items.delete(account),
        Ok(_) => Err("it reads back differently".to_string()),
        Err(e) => Err(e),
    };
    if let Err(e) = saved {
        let _ = items.delete(&waiting);
        return Err(e);
    }
    match items.set(account, key) {
        Ok(()) => {
            if let Err(e) = items.delete(&waiting) {
                log::warn!("Could not delete the second copy of the AI key: {e}");
            }
        }
        // The key is read from where it waits.
        Err(e) => log::warn!("The AI key stays in its second place: {e}"),
    }
    Ok(())
}

/// The key, also where [`replace`] was interrupted.
#[cfg(target_os = "macos")]
fn read_either(items: &impl Items, account: &str) -> Result<Option<String>, String> {
    match items.read(account)? {
        Some(key) => Ok(Some(key)),
        None => items.read(&waiting(account)),
    }
}

#[cfg(all(target_os = "macos", not(test)))]
mod keychain {
    use super::Items;
    use security_framework::item::{ItemClass, ItemSearchOptions, Reference, SearchResult};
    use security_framework::passwords::{get_generic_password, set_generic_password};

    /// What the items are called in Keychain Access.
    const SERVICE: &str = "co.superdone.parrot.ai-key";
    /// Up to 0.3.1, see `renamed.rs`.
    const OLD_SERVICE: &str = "co.superdone.say.ai-key";
    /// `errSecItemNotFound`.
    const NOT_FOUND: i32 = -25300;

    struct Keychain;

    impl Items for Keychain {
        fn read(&self, account: &str) -> Result<Option<String>, String> {
            read_from(SERVICE, account)
        }

        fn set(&mut self, account: &str, key: &str) -> Result<(), String> {
            set_generic_password(SERVICE, account, key.as_bytes()).map_err(|e| e.to_string())
        }

        fn delete(&mut self, account: &str) -> Result<(), String> {
            delete(SERVICE, account)
        }
    }

    pub fn read(provider_id: &str) -> Option<String> {
        super::read_either(&Keychain, provider_id).unwrap_or_else(|e| {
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

    /// Without reading the key, which could make macOS ask for a password.
    pub fn has(provider_id: &str) -> bool {
        [
            (SERVICE, provider_id.to_string()),
            (SERVICE, super::waiting(provider_id)),
            (OLD_SERVICE, provider_id.to_string()),
        ]
        .iter()
        .any(|(service, account)| find(service, account).is_ok_and(|found| !found.is_empty()))
    }

    pub fn write(provider_id: &str, key: &str) -> Result<(), String> {
        super::replace(&mut Keychain, provider_id, key)?;
        match delete(OLD_SERVICE, provider_id) {
            Err(e) if !key.is_empty() => {
                log::warn!("Could not delete the AI key under the old name: {e}");
                Ok(())
            }
            result => result,
        }
    }

    /// macOS asks the user before it gives the new Parrot the old one's item. That
    /// goes only once the key can be read back under the new name.
    pub fn take_over(provider_id: &str) -> Result<(), String> {
        if super::read_either(&Keychain, provider_id)?.is_none() {
            let key = read_from(OLD_SERVICE, provider_id)?.ok_or("there is none")?;
            super::replace(&mut Keychain, provider_id, &key)?;
            if super::read_either(&Keychain, provider_id)?.as_deref() != Some(key.as_str()) {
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

/// Whether there is a key for a service, without reading it.
pub fn has_ai_key(settings: &AppSettings, provider_id: &str) -> bool {
    #[cfg(all(target_os = "macos", not(test)))]
    if keychain::has(provider_id) {
        return true;
    }
    settings
        .post_process_api_keys
        .get(provider_id)
        .is_some_and(|key| !key.is_empty())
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
    let all_moved = settings
        .post_process_api_keys
        .values()
        .all(String::is_empty);
    settings::write_settings(app, settings);
    if all_moved {
        notices::clear(app, NoticeSource::AiKey);
    }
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
    let mut all_moved = true;
    for (provider_id, key) in &saved {
        match set_ai_key(app, provider_id, key) {
            Ok(()) => info!("Moved the AI key for '{provider_id}' to the Keychain"),
            Err(e) => {
                error!("Could not move the AI key for '{provider_id}': {e}");
                all_moved = false;
            }
        }
    }
    if !all_moved {
        notices::raise(
            app,
            Notice::new(NoticeCode::AiKeyNotInKeychain, NoticeSource::AiKey),
        );
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// Stands in for the Keychain, and refuses the step it is told to.
    #[derive(Default)]
    struct Fake {
        items: HashMap<String, String>,
        refuses: Option<(&'static str, &'static str)>,
        /// Whether there was a key to read after every step.
        always_had_one: bool,
    }

    impl Fake {
        fn with(key: &str, refuses: Option<(&'static str, &'static str)>) -> Self {
            Self {
                items: HashMap::from([("ai".to_string(), key.to_string())]),
                refuses,
                always_had_one: true,
            }
        }

        fn step(&mut self, what: &str, account: &str) -> Result<(), String> {
            if self.refuses == Some((what, account)) {
                return Err("refused".to_string());
            }
            Ok(())
        }

        fn look(&mut self) {
            self.always_had_one &= read_either(self, "ai").unwrap().is_some();
        }
    }

    impl Items for Fake {
        fn read(&self, account: &str) -> Result<Option<String>, String> {
            Ok(self.items.get(account).cloned())
        }

        fn set(&mut self, account: &str, key: &str) -> Result<(), String> {
            self.step("set", account)?;
            self.items.insert(account.to_string(), key.to_string());
            self.look();
            Ok(())
        }

        fn delete(&mut self, account: &str) -> Result<(), String> {
            self.step("delete", account)?;
            self.items.remove(account);
            self.look();
            Ok(())
        }
    }

    #[test]
    fn a_new_key_is_there_before_the_old_one_goes() {
        let mut items = Fake::with("old", None);
        replace(&mut items, "ai", "new").unwrap();
        assert!(items.always_had_one);
        assert_eq!(
            items.items,
            HashMap::from([("ai".to_string(), "new".to_string())])
        );
    }

    #[test]
    fn a_refused_step_never_costs_the_key() {
        // The old key stays if the new one can't be saved or take its place.
        for refused in [("set", "ai.new"), ("delete", "ai")] {
            let mut items = Fake::with("old", Some(refused));
            assert!(replace(&mut items, "ai", "new").is_err(), "{refused:?}");
            assert_eq!(read_either(&items, "ai").unwrap().as_deref(), Some("old"));
            assert!(!items.items.contains_key("ai.new"), "{refused:?}");
        }
        // After that, the new one is read from its second place.
        let mut items = Fake::with("old", Some(("set", "ai")));
        replace(&mut items, "ai", "new").unwrap();
        assert!(items.always_had_one);
        assert_eq!(read_either(&items, "ai").unwrap().as_deref(), Some("new"));
    }

    #[test]
    fn removing_a_key_leaves_no_copy() {
        let mut items = Fake::with("old", None);
        items.items.insert("ai.new".to_string(), "new".to_string());
        replace(&mut items, "ai", "").unwrap();
        assert!(items.items.is_empty());
    }
}
