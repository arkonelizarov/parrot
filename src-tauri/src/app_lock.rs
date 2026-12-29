//! Held for as long as Parrot is open. The process that Claude starts replaces Parrot
//! only while it has this lock itself, so an open Parrot is never replaced from
//! outside, and none starts in the middle of it. The system lets go of the lock
//! however a process ends.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use log::{info, warn};
use tauri::AppHandle;

const FILE: &str = "app.lock";
/// Replacing the app takes a moment.
const WAIT: Duration = Duration::from_secs(3);

static HELD: OnceLock<File> = OnceLock::new();
/// Tells the Parrot that is opened in place of this one not to do the same once more.
const REOPENED: &str = "PARROT_REOPENED";

/// `None` if another process has the lock called `name`.
pub fn try_named(folder: &Path, name: &str) -> io::Result<Option<File>> {
    // Rust closes it in every process that Parrot starts, or one would keep the lock.
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(folder.join(name))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

fn try_take(folder: &Path) -> io::Result<Option<File>> {
    try_named(folder, FILE)
}

/// `None` if Parrot is open. A process that is just being started may still have a lock
/// that was let go, for a few milliseconds, so this looks more than once.
pub fn take_if_closed(folder: &Path) -> io::Result<Option<File>> {
    take_within(folder, Duration::from_millis(300))
}

fn take_within(folder: &Path, wait: Duration) -> io::Result<Option<File>> {
    let started = Instant::now();
    loop {
        let taken = try_take(folder)?;
        if taken.is_some() || started.elapsed() >= wait {
            return Ok(taken);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// For the start of the app. If it was replaced while it started, the new one opens in
/// its place and this doesn't return.
pub fn hold(app: &AppHandle) {
    let folder = match crate::portable::app_data_dir(app) {
        Ok(folder) => folder,
        Err(e) => return warn!("No folder for the lock: {e}"),
    };
    let taken = std::fs::create_dir_all(&folder).and_then(|()| take_within(&folder, WAIT));
    match taken {
        Ok(Some(lock)) => {
            let _ = HELD.set(lock);
        }
        Ok(None) => {
            warn!("Another process has the lock of the app");
            std::thread::spawn(move || loop {
                match take_within(&folder, Duration::from_secs(60)) {
                    Ok(None) => {}
                    Ok(Some(lock)) => {
                        let _ = HELD.set(lock);
                        return;
                    }
                    Err(e) => return warn!("Could not take the lock of the app: {e}"),
                }
            });
        }
        Err(e) => warn!("Could not take the lock of the app: {e}"),
    }
    if let Err(e) = open_the_newer_one() {
        warn!("Could not open the newer Parrot: {e}");
    }
}

fn is_newer_on_disk(bundle: &Path, this: Option<u64>) -> bool {
    let there = crate::version::on_disk(bundle).build;
    matches!((this, there), (Some(this), Some(there)) if there > this)
}

fn open_the_newer_one() -> io::Result<()> {
    if std::env::var_os(REOPENED).is_some() {
        return Ok(());
    }
    let binary = std::env::current_exe()?;
    let Some(bundle) = crate::updates::bundle_of(&binary) else {
        return Ok(());
    };
    if !is_newer_on_disk(bundle, crate::version::own().build) {
        return Ok(());
    }
    info!("Parrot was replaced while it started, so the new one opens");
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    crate::reopen::after_quitting(bundle, &[format!("{REOPENED}=1")], &args)?;
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    #[test]
    fn only_one_has_it_at_a_time() {
        let folder = tempfile::tempdir().unwrap();
        let held = try_take(folder.path()).unwrap().unwrap();
        assert!(try_take(folder.path()).unwrap().is_none());
        // Another lock is no matter.
        assert!(try_named(folder.path(), "other.lock").unwrap().is_some());
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(200));
                drop(held);
            });
            assert!(take_within(folder.path(), WAIT).unwrap().is_some());
        });
    }

    /// Opened in the middle of a replacement, Parrot waits for its end and then sees that
    /// it's the old one.
    #[test]
    fn a_start_during_a_replacement_waits_and_finds_the_new_one() {
        use crate::release::tests::{made_up_app, made_up_release, made_up_update};
        let folder = tempfile::tempdir().unwrap();
        let applications = tempfile::tempdir().unwrap();
        let bundle = made_up_app(applications.path(), "1.1.0", 22);
        let update = made_up_update(made_up_release("1.2.0", 23), &bundle).unwrap();
        assert!(!is_newer_on_disk(&bundle, Some(22)));
        let replacing = try_take(folder.path()).unwrap().unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(300));
                update.put_in_place().unwrap();
                drop(replacing);
            });
            assert!(take_within(folder.path(), WAIT).unwrap().is_some());
            assert!(is_newer_on_disk(&bundle, Some(22)));
        });
        // The new one doesn't open yet another.
        assert!(!is_newer_on_disk(&bundle, Some(23)));
        assert!(!is_newer_on_disk(&bundle, None));
    }

    /// The speech worker may outlive Parrot for a moment.
    #[test]
    fn a_process_that_parrot_started_does_not_keep_it() {
        let folder = tempfile::tempdir().unwrap();
        let held = try_take(folder.path()).unwrap().unwrap();
        let mut child = Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        drop(held);
        assert!(take_if_closed(folder.path()).unwrap().is_some());
        child.kill().unwrap();
        child.wait().unwrap();
    }

    #[test]
    fn it_is_free_after_a_crash() {
        let folder = tempfile::tempdir().unwrap();
        // Perl can take the same kind of lock.
        let mut child = Command::new("/usr/bin/perl")
            .args([
                "-e",
                "use Fcntl ':flock'; open(F, '>', $ARGV[0]); flock(F, LOCK_EX); \
                 $| = 1; print 'x'; sleep 60",
            ])
            .arg(folder.path().join(FILE))
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut ready = [0];
        io::Read::read_exact(child.stdout.as_mut().unwrap(), &mut ready).unwrap();
        assert!(try_take(folder.path()).unwrap().is_none());
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(take_if_closed(folder.path()).unwrap().is_some());
    }
}
