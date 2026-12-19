//! Parrot was first called Say, and up to 0.3.1 macOS knew it by that name:
//! `co.superdone.say`. To macOS the new name is another app, so the first start
//! under it takes over what the old one kept. Permissions can't be taken over.

use std::path::{Path, PathBuf};

use log::{info, warn};
use serde::Serialize;
use specta::Type;
use tauri::AppHandle;

use crate::{portable, secrets, settings, shortcut};

const OLD: &str = "co.superdone.say";
pub const NEW: &str = "co.superdone.parrot";

/// In the data folder from the move until the user has allowed Parrot again. It
/// says what is known about Auto-launch.
const NOTE: &str = "renamed";
/// Nothing to tell.
const SETTLED: &str = "";
/// Only the old Parrot could ask macOS whether it was on, and it didn't get to.
const AUTO_LAUNCH_UNKNOWN: &str = "auto-launch-unknown";
/// It was on, and macOS has to be told again under the new name; see `claim_auto_launch`.
const AUTO_LAUNCH_CLAIMED: &str = "auto-launch-claimed";
/// It was turned off because of that.
const AUTO_LAUNCH_OFF: &str = "auto-launch-off";

/// Must run before anything opens the settings, the history or the log.
#[cfg(target_os = "macos")]
pub fn take_over() {
    if portable::data_dir().is_some() {
        return;
    }
    let Some(library) = std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library"))
    else {
        return;
    };
    let support = library.join("Application Support");
    let (old, new) = (support.join(OLD), support.join(NEW));
    if old.is_dir() && !new.exists() {
        if !old_app::quit() {
            // Two at once would both listen to the keys and write the same files.
            eprintln!("The old Parrot doesn't quit");
            std::process::exit(1);
        }
        // Only an update comes with this, and then the old Parrot has put the
        // setting right, see 0.3.1.
        let updated = crate::updates::was_just_updated();
        let note = if updated {
            SETTLED
        } else {
            AUTO_LAUNCH_UNKNOWN
        };
        if let Err(e) = move_folder(&old, &new, note) {
            eprintln!("Could not move Parrot's data, using it where it is: {e}");
            portable::use_data_dir(old);
            return;
        }
        remove_leftovers(&library);
        if updated {
            start_again();
        }
    } else if !old.exists() {
        // Again, in case it didn't work out last time.
        remove_leftovers(&library);
    }
}

/// In one step, so there is never half of it in either place.
#[cfg(any(target_os = "macos", test))]
fn move_folder(old: &Path, new: &Path, note: &str) -> std::io::Result<()> {
    std::fs::write(old.join(NOTE), note)?;
    std::fs::rename(old, new).inspect_err(|_| {
        let _ = std::fs::remove_file(old.join(NOTE));
    })
}

/// What macOS and Parrot make again by themselves.
#[cfg(any(target_os = "macos", test))]
fn remove_leftovers(library: &Path) {
    for folder in ["Logs", "Caches", "WebKit", "HTTPStorages"] {
        let path = library.join(folder).join(OLD);
        // Says no more than that it isn't there, which is the normal case.
        let _ = std::fs::remove_dir_all(path);
    }
    let _ = std::fs::remove_file(library.join("Preferences").join(format!("{OLD}.plist")));
}

/// Up to 0.3.1, an update starts Parrot as a child of the old one, and macOS may
/// count the permissions a child asks for as its parent's.
#[cfg(target_os = "macos")]
fn start_again() {
    let Ok(binary) = std::env::current_exe() else {
        return;
    };
    let Some(bundle) = crate::updates::bundle_of(&binary) else {
        return;
    };
    let args: &[std::ffi::OsString] = if crate::updates::was_updated_hidden() {
        &["--start-hidden".into()]
    } else {
        &[]
    };
    // If it doesn't work, this one goes on.
    if crate::reopen::after_quitting(bundle, &[], args).is_ok() {
        std::process::exit(0);
    }
}

#[cfg(target_os = "macos")]
mod old_app {
    use std::time::{Duration, Instant};

    use objc2_app_kit::NSRunningApplication;
    use objc2_foundation::NSString;

    const STEP: Duration = Duration::from_millis(100);

    /// Asks the old Parrot to quit, and makes it if it doesn't. Whether none runs.
    pub fn quit() -> bool {
        let found = NSRunningApplication::runningApplicationsWithBundleIdentifier(
            &NSString::from_str(super::OLD),
        );
        if found.is_empty() {
            return true;
        }
        for app in &found {
            app.terminate();
        }
        if all_gone(&found, Duration::from_secs(10)) {
            return true;
        }
        for app in &found {
            app.forceTerminate();
        }
        all_gone(&found, Duration::from_secs(3))
    }

    /// Asks the system: without a run loop, `isTerminated` never changes.
    fn all_gone(apps: &objc2_foundation::NSArray<NSRunningApplication>, limit: Duration) -> bool {
        let start = Instant::now();
        loop {
            let gone = apps.iter().all(|app| {
                let pid = app.processIdentifier();
                // SAFETY: signal 0 only asks whether the process is there.
                pid <= 0 || unsafe { libc::kill(pid, 0) } != 0
            });
            if gone || start.elapsed() > limit {
                return gone;
            }
            std::thread::sleep(STEP);
        }
    }
}

fn note_path(app: &AppHandle) -> Option<PathBuf> {
    portable::resolve_app_data(app, NOTE).ok()
}

/// Leaves Auto-launch off if nobody knows whether it was on in macOS. Must run
/// before the setting is applied.
pub fn settle_auto_launch(app: &AppHandle) {
    let Some(path) = note_path(app) else {
        return;
    };
    if !std::fs::read_to_string(&path).is_ok_and(|note| note == AUTO_LAUNCH_UNKNOWN) {
        return;
    }
    let mut settings = settings::get_settings(app);
    let was_on = settings.autostart_enabled;
    settings.autostart_enabled = false;
    settings::write_settings(app, settings);
    let note = if was_on { AUTO_LAUNCH_OFF } else { SETTLED };
    if let Err(e) = std::fs::write(&path, note) {
        warn!("Could not note that Auto-launch is off: {e}");
    }
}

/// Whether Parrot has to add itself to the login items under its new name: the old one
/// took itself out just before the update. True only once, so that it never undoes what
/// the user does in System Settings later.
pub fn claim_auto_launch(app: &AppHandle) -> bool {
    note_path(app).is_some_and(|path| claim(&path))
}

fn claim(note: &std::path::Path) -> bool {
    std::fs::read_to_string(note).is_ok_and(|text| text == SETTLED)
        && std::fs::write(note, AUTO_LAUNCH_CLAIMED).is_ok()
}

/// Whether Parrot needs its permissions again because of its new name.
#[tauri::command]
#[specta::specta]
pub fn is_just_renamed(app: AppHandle) -> bool {
    note_path(&app).is_some_and(|path| path.exists())
}

/// What the user has to do again.
#[derive(Serialize, Type)]
pub struct AfterRename {
    auto_launch: bool,
    ai_key: bool,
}

/// Finishes the move once the user is there, because macOS may ask them for the
/// password of the Mac before it hands over the AI key.
#[tauri::command]
#[specta::specta]
pub async fn finish_rename(app: AppHandle) -> Result<AfterRename, String> {
    let nothing = AfterRename {
        auto_launch: false,
        ai_key: false,
    };
    let Some(path) = note_path(&app) else {
        return Ok(nothing);
    };
    let Ok(note) = std::fs::read_to_string(&path) else {
        return Ok(nothing);
    };
    // First, so that macOS asks only once, whatever the answer.
    std::fs::remove_file(&path).map_err(|e| e.to_string())?;

    let settings = settings::get_settings(&app);
    let mut ai_key = false;
    if settings.post_process_enabled {
        let provider = settings.post_process_provider_id;
        let taken =
            tauri::async_runtime::spawn_blocking(move || secrets::take_over_ai_key(&provider))
                .await
                .map_err(|e| e.to_string())?;
        match taken {
            Ok(()) => info!("The AI key is under Parrot's new name"),
            Err(e) => {
                warn!("macOS didn't hand over the AI key: {e}");
                ai_key = true;
                shortcut::change_post_process_enabled_setting(app, false)?;
            }
        }
    }
    Ok(AfterRename {
        auto_launch: note == AUTO_LAUNCH_OFF,
        ai_key,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn the_data_moves_as_a_whole() {
        let folder = tempfile::tempdir().unwrap();
        let (old, new) = (folder.path().join(OLD), folder.path().join(NEW));
        fs::create_dir_all(old.join("recordings")).unwrap();
        fs::write(old.join("history.db"), "texts").unwrap();
        fs::write(old.join("recordings/1.wav"), "sound").unwrap();

        move_folder(&old, &new, AUTO_LAUNCH_UNKNOWN).unwrap();
        assert!(!old.exists());
        assert_eq!(fs::read_to_string(new.join("history.db")).unwrap(), "texts");
        assert_eq!(
            fs::read_to_string(new.join("recordings/1.wav")).unwrap(),
            "sound"
        );
        assert_eq!(
            fs::read_to_string(new.join(NOTE)).unwrap(),
            AUTO_LAUNCH_UNKNOWN
        );
    }

    #[test]
    fn the_new_name_gets_the_login_item_once() {
        let folder = tempfile::tempdir().unwrap();
        let note = folder.path().join(NOTE);
        // An ordinary start, long after the rename.
        assert!(!claim(&note));
        assert!(!note.exists());
        fs::write(&note, AUTO_LAUNCH_OFF).unwrap();
        assert!(!claim(&note));

        fs::write(&note, SETTLED).unwrap();
        assert!(claim(&note));
        assert!(!claim(&note));
        // The permissions are still to be asked for.
        assert!(note.exists());
    }

    #[test]
    fn a_failed_move_leaves_everything_where_it_was() {
        let folder = tempfile::tempdir().unwrap();
        let (old, new) = (folder.path().join(OLD), folder.path().join(NEW));
        fs::create_dir(&old).unwrap();
        fs::write(old.join("history.db"), "texts").unwrap();
        // Something is already there.
        fs::create_dir(&new).unwrap();
        fs::write(new.join("history.db"), "other").unwrap();

        assert!(move_folder(&old, &new, SETTLED).is_err());
        assert_eq!(fs::read_to_string(old.join("history.db")).unwrap(), "texts");
        assert_eq!(fs::read_to_string(new.join("history.db")).unwrap(), "other");
        assert!(!old.join(NOTE).exists());
    }

    #[test]
    fn only_its_own_leftovers_go() {
        let library = tempfile::tempdir().unwrap();
        let library = library.path();
        for name in [OLD, NEW, "com.example"] {
            fs::create_dir_all(library.join("Logs").join(name)).unwrap();
        }
        fs::create_dir(library.join("Preferences")).unwrap();
        fs::write(library.join("Preferences/co.superdone.say.plist"), "").unwrap();

        remove_leftovers(library);
        assert!(!library.join("Logs").join(OLD).exists());
        assert!(library.join("Logs").join(NEW).exists());
        assert!(library.join("Logs/com.example").exists());
        assert!(!library.join("Preferences/co.superdone.say.plist").exists());
        remove_leftovers(library);
    }
}
