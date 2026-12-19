//! Launch-at-login (autostart) handling.
//!
//! All platforms apply the setting through tauri-plugin-autostart, except
//! macOS where the app registers itself as a login item via
//! `SMAppService`. The plugin's launch agent plist carries no app
//! association, so the System Settings Login Items pane attributes it to the
//! code-signing certificate's developer name instead of the app (#337).
//! `SMAppService` login items are attributed to the app bundle itself and
//! appear under "Open at Login" with the app's name and icon.

use tauri::AppHandle;
#[cfg(not(target_os = "macos"))]
use tauri_plugin_autostart::ManagerExt;

use crate::settings::{self, AppSettings};

/// Why Auto-launch isn't what the user asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Only the user can allow it, in System Settings.
    NeedsApproval,
    Failed,
}

impl Refusal {
    /// What the main window gets. It has the texts for them.
    pub fn code(self) -> &'static str {
        match self {
            Self::NeedsApproval => "needs-approval",
            Self::Failed => "failed",
        }
    }
}

/// Whether Parrot really opens at login.
#[cfg(target_os = "macos")]
pub fn is_on(_app: &AppHandle) -> bool {
    macos::is_on()
}

/// Turns it on or off in macOS, and looks at what came of it.
#[cfg(target_os = "macos")]
pub fn set(_app: &AppHandle, enabled: bool) -> Result<(), Refusal> {
    let result = macos::set_login_item(enabled);
    macos::is_on();
    result
}

/// Saves what the user chose, and whether they chose it on the disk image.
pub fn remember(settings: &mut AppSettings, enabled: bool, in_disk_image: bool) {
    settings.autostart_enabled = enabled;
    settings.autostart_in_disk_image = in_disk_image.then_some(enabled);
}

/// What [`is_on`] last found, for the menu bar window, which asks often.
#[cfg(target_os = "macos")]
pub fn was_on() -> bool {
    macos::WAS_ON.load(std::sync::atomic::Ordering::SeqCst)
}

/// At start. Never turns it on by itself: the user may have turned it off in System
/// Settings. Only what older versions did another way is done the new way.
#[cfg(target_os = "macos")]
pub fn settle(app: &AppHandle) {
    if crate::updates::runs_from_a_disk_image() {
        macos::is_on();
        return;
    }
    let had_agent = macos::remove_plugin_launch_agent(app);
    let to_add = crate::renamed::claim_auto_launch(app) || had_agent;
    let saved = settings::get_settings(app);
    if let Some(enabled) = change_at_start(&saved, settings::were_reset(app), to_add) {
        let result = macos::set_login_item(enabled);
        if let Err(e) = result {
            log::warn!("Could not settle Auto-launch (enabled={enabled}): {e:?}");
        }
        // Otherwise the next start tries again.
        if saved.autostart_in_disk_image == Some(true) && result != Err(Refusal::Failed) {
            let mut settings = settings::get_settings(app);
            settings.autostart_in_disk_image = None;
            settings::write_settings(app, settings);
        }
    }
    macos::is_on();
}

#[cfg(target_os = "macos")]
fn change_at_start(saved: &AppSettings, were_reset: bool, to_add: bool) -> Option<bool> {
    if were_reset {
        // Nobody knows whether it was on, and the user is told that it's off.
        return Some(false);
    }
    // Turned on from the disk image, macOS may still open that one.
    let moved = saved.autostart_in_disk_image == Some(true);
    ((to_add || moved) && saved.autostart_enabled).then_some(true)
}

#[cfg(not(target_os = "macos"))]
pub fn is_on(app: &AppHandle) -> bool {
    settings::get_settings(app).autostart_enabled
}

#[cfg(not(target_os = "macos"))]
pub fn set(app: &AppHandle, enabled: bool) -> Result<(), Refusal> {
    let manager = app.autolaunch();
    let result = if enabled {
        manager.enable()
    } else {
        manager.disable()
    };
    result.map_err(|e| {
        log::warn!("Failed to apply autostart setting (enabled={enabled}): {e}");
        Refusal::Failed
    })
}

/// At start, the preference is applied again.
#[cfg(not(target_os = "macos"))]
pub fn settle(app: &AppHandle) {
    let _ = set(app, is_on(app));
}

/// Whether macOS started Parrot as a login item, so nobody asked for its window.
/// Only answers while the app is launching: call it from `setup`.
#[cfg(target_os = "macos")]
pub fn launched_at_login() -> bool {
    macos::launched_as_login_item()
}

#[cfg(target_os = "macos")]
mod macos {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};

    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager};
    use objc2_service_management::{SMAppService, SMAppServiceStatus};
    use tauri::{AppHandle, Manager};

    use super::Refusal;

    /// `keyAEPropData` and `keyAELaunchedAsLogInItem`, from AERegistry.h.
    const PROP_DATA: u32 = u32::from_be_bytes(*b"prdt");
    const LAUNCHED_AS_LOGIN_ITEM: u32 = u32::from_be_bytes(*b"lgit");

    /// The event that opens an app says when it's opened as a login item.
    pub fn launched_as_login_item() -> bool {
        let Some(event) = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent() else {
            return false;
        };
        is_login_launch(&event)
    }

    fn is_login_launch(event: &NSAppleEventDescriptor) -> bool {
        // SAFETY: the selectors take and return what NSAppleEventDescriptor.h
        // declares; objc2-foundation has them only with another crate.
        unsafe {
            let data: Option<Retained<NSAppleEventDescriptor>> =
                msg_send![event, paramDescriptorForKeyword: PROP_DATA];
            data.is_some_and(|data| {
                let code: u32 = msg_send![&*data, enumCodeValue];
                code == LAUNCHED_AS_LOGIN_ITEM
            })
        }
    }

    pub static WAS_ON: AtomicBool = AtomicBool::new(false);

    pub fn is_on() -> bool {
        // SAFETY: no arguments; the calls only ask macOS, from any thread.
        let status = unsafe { SMAppService::mainAppService().status() };
        let on = status == SMAppServiceStatus::Enabled;
        WAS_ON.store(on, Ordering::SeqCst);
        on
    }

    /// Opening Parrot at login, as macOS keeps it.
    trait LoginItem {
        fn status(&self) -> SMAppServiceStatus;
        fn register(&self) -> Result<(), String>;
        fn unregister(&self) -> Result<(), String>;
    }

    impl LoginItem for SMAppService {
        fn status(&self) -> SMAppServiceStatus {
            // SAFETY: no arguments, it only asks macOS.
            unsafe { self.status() }
        }

        fn register(&self) -> Result<(), String> {
            // SAFETY: the service is the app's own, and the error comes back as a `Result`.
            unsafe { self.registerAndReturnError() }.map_err(|e| e.to_string())
        }

        fn unregister(&self) -> Result<(), String> {
            // SAFETY: as above.
            unsafe { self.unregisterAndReturnError() }.map_err(|e| e.to_string())
        }
    }

    pub fn set_login_item(enabled: bool) -> Result<(), Refusal> {
        // SAFETY: no arguments.
        change(&*unsafe { SMAppService::mainAppService() }, enabled)
    }

    fn change(item: &impl LoginItem, enabled: bool) -> Result<(), Refusal> {
        // Without an item, taking it out is an error.
        if !enabled && result_of(false, item.status()).is_ok() {
            return Ok(());
        }
        // Also before turning it on: the item that is there may lead to a disk image
        // that was ejected.
        let mut done = Ok(());
        if !enabled || item.status() == SMAppServiceStatus::Enabled {
            done = item.unregister();
        }
        if enabled && done.is_ok() {
            done = item.register();
        }
        // Fails in dev (no signed app bundle) and when the user has switched the
        // item off in System Settings, which apps are not allowed to override.
        if let Err(e) = done {
            log::warn!("Failed to change the login item (enabled={enabled}): {e}");
            return match result_of(enabled, item.status()) {
                Err(Refusal::NeedsApproval) => Err(Refusal::NeedsApproval),
                _ => Err(Refusal::Failed),
            };
        }
        log::info!("Changed the login item (enabled={enabled})");
        // What macOS says it did is what counts.
        result_of(enabled, item.status())
    }

    fn result_of(enabled: bool, status: SMAppServiceStatus) -> Result<(), Refusal> {
        match (enabled, status) {
            (true, SMAppServiceStatus::Enabled) => Ok(()),
            (true, SMAppServiceStatus::RequiresApproval) => Err(Refusal::NeedsApproval),
            (false, SMAppServiceStatus::NotRegistered | SMAppServiceStatus::NotFound) => Ok(()),
            _ => Err(Refusal::Failed),
        }
    }

    /// Remove the launch agent plist that tauri-plugin-autostart (via the
    /// auto-launch crate) wrote on older versions, so login doesn't start the
    /// app twice after migrating to `SMAppService`. Runs on every launch;
    /// missing file is the normal case. Returns whether there was one.
    pub fn remove_plugin_launch_agent(app: &AppHandle) -> bool {
        let Ok(home) = app.path().home_dir() else {
            return false;
        };
        remove_launch_agent_file(&plugin_launch_agent_path(&home, &app.package_info().name))
    }

    /// Path of the plist the auto-launch crate writes:
    /// `~/Library/LaunchAgents/{app name}.plist`.
    fn plugin_launch_agent_path(home: &Path, app_name: &str) -> PathBuf {
        home.join("Library")
            .join("LaunchAgents")
            .join(format!("{}.plist", app_name))
    }

    fn remove_launch_agent_file(path: &Path) -> bool {
        let result = std::fs::remove_file(path);
        match &result {
            Ok(()) => log::info!("Removed legacy autostart launch agent {:?}", path),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => log::warn!("Failed to remove legacy launch agent {:?}: {}", path, e),
        }
        result.is_ok()
    }

    #[cfg(test)]
    mod tests {
        use super::super::{change_at_start, remember};
        use super::*;
        use crate::settings::get_default_settings;
        use objc2::runtime::AnyClass;
        use std::cell::{Cell, RefCell};

        struct Fake {
            status: Cell<SMAppServiceStatus>,
            refuses: Cell<bool>,
            calls: RefCell<Vec<&'static str>>,
        }

        impl Fake {
            fn new(status: SMAppServiceStatus) -> Self {
                Self {
                    status: Cell::new(status),
                    refuses: Cell::new(false),
                    calls: RefCell::default(),
                }
            }

            fn call(&self, name: &'static str, then: SMAppServiceStatus) -> Result<(), String> {
                self.calls.borrow_mut().push(name);
                if self.refuses.get() {
                    return Err("refused".to_string());
                }
                self.status.set(then);
                Ok(())
            }
        }

        impl LoginItem for Fake {
            fn status(&self) -> SMAppServiceStatus {
                self.status.get()
            }

            fn register(&self) -> Result<(), String> {
                self.call("register", SMAppServiceStatus::Enabled)
            }

            fn unregister(&self) -> Result<(), String> {
                self.call("unregister", SMAppServiceStatus::NotRegistered)
            }
        }

        #[test]
        fn a_new_login_item_replaces_the_old_one() {
            let item = Fake::new(SMAppServiceStatus::Enabled);
            assert_eq!(change(&item, true), Ok(()));
            assert_eq!(*item.calls.borrow(), ["unregister", "register"]);

            let item = Fake::new(SMAppServiceStatus::NotRegistered);
            assert_eq!(change(&item, true), Ok(()));
            assert_eq!(*item.calls.borrow(), ["register"]);
        }

        #[test]
        fn says_when_the_old_login_item_stays() {
            let item = Fake::new(SMAppServiceStatus::Enabled);
            item.refuses.set(true);
            assert_eq!(change(&item, true), Err(Refusal::Failed));
            assert_eq!(*item.calls.borrow(), ["unregister"]);
        }

        #[test]
        fn leaves_what_was_switched_off_in_system_settings() {
            let item = Fake::new(SMAppServiceStatus::RequiresApproval);
            item.refuses.set(true);
            assert_eq!(change(&item, true), Err(Refusal::NeedsApproval));
            assert_eq!(*item.calls.borrow(), ["register"]);
        }

        #[test]
        fn takes_out_only_what_is_there() {
            let item = Fake::new(SMAppServiceStatus::NotRegistered);
            assert_eq!(change(&item, false), Ok(()));
            assert!(item.calls.borrow().is_empty());

            let item = Fake::new(SMAppServiceStatus::Enabled);
            assert_eq!(change(&item, false), Ok(()));
            assert_eq!(*item.calls.borrow(), ["unregister"]);
        }

        #[test]
        fn a_choice_made_on_the_disk_image_holds_after_the_move() {
            let mut saved = get_default_settings();
            // Nothing was pressed there, so nothing happens at the start.
            assert_eq!(change_at_start(&saved, false, false), None);

            remember(&mut saved, true, true);
            assert_eq!(change_at_start(&saved, false, false), Some(true));
            remember(&mut saved, false, true);
            assert_eq!(change_at_start(&saved, false, false), None);
            assert_eq!(change_at_start(&saved, false, true), None);

            // In Applications it is macOS's from then on.
            remember(&mut saved, true, false);
            assert_eq!(change_at_start(&saved, false, false), None);
            assert_eq!(change_at_start(&saved, false, true), Some(true));
            assert_eq!(change_at_start(&saved, true, true), Some(false));
        }

        #[test]
        fn says_what_macos_made_of_it() {
            use SMAppServiceStatus as Status;
            assert_eq!(result_of(true, Status::Enabled), Ok(()));
            assert_eq!(
                result_of(true, Status::RequiresApproval),
                Err(Refusal::NeedsApproval)
            );
            assert_eq!(result_of(true, Status::NotRegistered), Err(Refusal::Failed));
            assert_eq!(result_of(true, Status::NotFound), Err(Refusal::Failed));
            assert_eq!(result_of(false, Status::NotRegistered), Ok(()));
            assert_eq!(result_of(false, Status::NotFound), Ok(()));
            assert_eq!(result_of(false, Status::Enabled), Err(Refusal::Failed));
        }

        #[test]
        fn tells_a_login_launch_from_any_other() {
            // An "open application" event, with the reason macOS gives, if any.
            let event = |reason: Option<u32>| unsafe {
                let oapp: Retained<NSAppleEventDescriptor> = msg_send![
                    AnyClass::get(c"NSAppleEventDescriptor").unwrap(),
                    appleEventWithEventClass: u32::from_be_bytes(*b"aevt"),
                    eventID: u32::from_be_bytes(*b"oapp"),
                    targetDescriptor: None::<&NSAppleEventDescriptor>,
                    returnID: -1i16,
                    transactionID: 0i32,
                ];
                if let Some(reason) = reason {
                    let value: Retained<NSAppleEventDescriptor> = msg_send![
                        AnyClass::get(c"NSAppleEventDescriptor").unwrap(),
                        descriptorWithEnumCode: reason,
                    ];
                    let _: () =
                        msg_send![&*oapp, setParamDescriptor: &*value, forKeyword: PROP_DATA];
                }
                oapp
            };
            assert!(is_login_launch(&event(Some(LAUNCHED_AS_LOGIN_ITEM))));
            assert!(!is_login_launch(&event(Some(u32::from_be_bytes(*b"svit")))));
            assert!(!is_login_launch(&event(None)));
        }

        #[test]
        fn launch_agent_path_matches_auto_launch_crate() {
            let path = plugin_launch_agent_path(Path::new("/Users/someone"), "Handy");
            assert_eq!(
                path,
                Path::new("/Users/someone/Library/LaunchAgents/Handy.plist")
            );
        }

        #[test]
        fn removes_existing_launch_agent() {
            let dir = tempfile::tempdir().unwrap();
            let plist = dir.path().join("Handy.plist");
            std::fs::write(&plist, "<plist/>").unwrap();

            assert!(remove_launch_agent_file(&plist));
            assert!(!plist.exists());
        }

        #[test]
        fn missing_launch_agent_is_a_no_op() {
            let dir = tempfile::tempdir().unwrap();
            assert!(!remove_launch_agent_file(&dir.path().join("Handy.plist")));
        }
    }
}
