//! How Claude asks an open Parrot to update. The process that Claude starts sends a
//! signal with nothing in it, and Parrot writes how far it is into a file. Whoever
//! else sends the signal only makes Parrot look for an update.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use log::warn;
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

#[cfg(target_os = "macos")]
const SIGNAL: &std::ffi::CStr = c"co.superdone.parrot.update";
const FILE: &str = "update-status.json";
/// A result is given again for this long instead of asking GitHub again.
pub const CHECK_AGAIN_AFTER: Duration = Duration::from_secs(60);

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn notify_post(name: *const libc::c_char) -> u32;
    fn notify_register_file_descriptor(
        name: *const libc::c_char,
        file: *mut libc::c_int,
        flags: libc::c_int,
        token: *mut libc::c_int,
    ) -> u32;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Progress {
    Working,
    UpToDate,
    /// Downloaded, but somebody is using Parrot.
    InUse,
    TurnedOff,
    NeedsMove,
    NeedsPassword,
    CouldNotCheck,
    CouldNotInstall,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// In milliseconds since 1970.
    pub at: u64,
    pub progress: Progress,
    /// The version that is being installed.
    pub version: Option<String>,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

/// Asks an open Parrot.
#[cfg(target_os = "macos")]
pub fn ask() -> io::Result<()> {
    // SAFETY: the name ends with a zero.
    match unsafe { notify_post(SIGNAL.as_ptr()) } {
        0 => Ok(()),
        code => Err(io::Error::other(format!("notify_post: {code}"))),
    }
}

/// What an open Parrot has written, if it can be read.
pub fn status(folder: &Path) -> Option<Status> {
    serde_json::from_slice(&std::fs::read(folder.join(FILE)).ok()?).ok()
}

pub fn write(folder: &Path, status: &Status) -> io::Result<()> {
    crate::settings_file::write(&folder.join(FILE), &serde_json::to_vec(status)?)
}

/// When Claude last asked, while that isn't done. 0 if it is.
static ASKED: AtomicU64 = AtomicU64::new(0);
static LAST: Mutex<Option<Status>> = Mutex::new(None);

/// The request that isn't done yet, or 0.
pub fn pending() -> u64 {
    ASKED.load(Ordering::SeqCst)
}

/// Nothing more is told until Claude asks again. A request that came after `request`
/// still counts.
pub fn end(request: u64) {
    let _ = ASKED.compare_exchange(request, 0, Ordering::SeqCst, Ordering::SeqCst);
}

/// Whether `last` still has to be written for a request of `asked`.
fn is_news(last: Option<&Status>, asked: u64, progress: Progress, version: Option<&str>) -> bool {
    last.is_none_or(|last| {
        last.at < asked || last.progress != progress || last.version.as_deref() != version
    })
}

/// Tells Claude, if it has asked.
pub fn tell(app: &AppHandle, progress: Progress, version: Option<&str>) {
    let asked = ASKED.load(Ordering::SeqCst);
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if asked == 0 || !is_news(last.as_ref(), asked, progress, version) {
        return;
    }
    let status = Status {
        at: now(),
        progress,
        version: version.map(str::to_string),
    };
    let written = crate::portable::app_data_dir(app)
        .map_err(io::Error::other)
        .and_then(|folder| write(&folder, &status));
    if let Err(e) = written {
        warn!("Could not tell Claude about the update: {e}");
    }
    *last = Some(status);
}

/// The result of a check that is too fresh to be made again.
fn fresh_result(last: Option<&Status>, now: u64) -> Option<Status> {
    let last = last?;
    let is_result = matches!(
        last.progress,
        Progress::UpToDate | Progress::CouldNotCheck | Progress::CouldNotInstall
    );
    let age = now.checked_sub(last.at)?;
    (is_result && u128::from(age) < CHECK_AGAIN_AFTER.as_millis()).then(|| last.clone())
}

/// Calls `check` when Claude asks and has access.
#[cfg(target_os = "macos")]
pub fn listen(app: &AppHandle, check: impl Fn(&AppHandle) + Send + 'static) {
    let (mut file, mut token) = (-1, 0);
    // SAFETY: the name ends with a zero, and both places can be written to.
    let code =
        unsafe { notify_register_file_descriptor(SIGNAL.as_ptr(), &mut file, 0, &mut token) };
    if code != 0 {
        warn!("Claude can't ask for updates: {code}");
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        use std::io::Read;
        use std::os::fd::FromRawFd;
        // SAFETY: just opened, and nothing else uses it.
        let mut signals = unsafe { std::fs::File::from_raw_fd(file) };
        // Each is the token, which says nothing with only one.
        while signals.read_exact(&mut [0; 4]).is_ok() {
            if !crate::claude_access::is_on_for(&app) {
                continue;
            }
            ASKED.store(now(), Ordering::SeqCst);
            let fresh = {
                let last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
                fresh_result(last.as_ref(), now())
            };
            match fresh {
                Some(last) => {
                    tell(&app, last.progress, last.version.as_deref());
                    end(pending());
                }
                None => {
                    tell(&app, Progress::Working, None);
                    check(&app);
                }
            }
        }
        warn!("Claude can't ask for updates any more");
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(at: u64, progress: Progress) -> Status {
        Status {
            at,
            progress,
            version: None,
        }
    }

    #[test]
    fn a_status_is_read_as_it_was_written() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(status(folder.path()), None);
        let written = Status {
            at: now(),
            progress: Progress::InUse,
            version: Some("1.3.0".into()),
        };
        write(folder.path(), &written).unwrap();
        assert_eq!(status(folder.path()), Some(written));
        std::fs::write(folder.path().join(FILE), "{").unwrap();
        assert_eq!(status(folder.path()), None);
    }

    #[test]
    fn every_request_gets_an_answer_of_its_own() {
        let last = at(100, Progress::InUse);
        assert!(!is_news(Some(&last), 90, Progress::InUse, None));
        assert!(is_news(Some(&last), 110, Progress::InUse, None));
        assert!(is_news(Some(&last), 90, Progress::Working, None));
        assert!(is_news(None, 90, Progress::Working, None));
    }

    #[test]
    fn a_fresh_result_is_not_asked_for_again() {
        let result = at(1_000, Progress::UpToDate);
        assert_eq!(fresh_result(Some(&result), 60_999), Some(result.clone()));
        assert_eq!(fresh_result(Some(&result), 61_000), None);
        // The clock was set back.
        assert_eq!(fresh_result(Some(&result), 999), None);
        assert_eq!(fresh_result(Some(&at(1_000, Progress::InUse)), 2_000), None);
    }
}
