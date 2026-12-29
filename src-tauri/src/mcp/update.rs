//! Looks for a newer Parrot for Claude, and installs it. An open Parrot does that itself,
//! once nobody is using it, because replacing it from outside would end a dictation. A
//! closed one is replaced from here and stays closed.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::release::{Installed, Ready, Release};
use crate::update_request::{self, Progress, CHECK_AGAIN_AFTER};
use crate::{app_lock, claude_access, settings, version};

/// Claude waits this long for an answer. The work goes on after it.
const ANSWER_WITHIN: Duration = Duration::from_secs(45);
/// An open Parrot answers at once that it is looking.
const APP_ANSWERS_WITHIN: Duration = Duration::from_secs(5);
const LOOK_EVERY: Duration = Duration::from_millis(100);

const NO_ANSWER: &str = "GitHub could not be reached. Check the internet connection and try again.";
const DOWNLOADING: &str = "Parrot is still downloading the update. Ask again in a minute.";
const IN_USE: &str = "The update is ready. Parrot installs it by itself once nobody is using it.";
const OPENED: &str = "Parrot was opened meanwhile. Ask again.";
const ANOTHER: &str = "Another process is installing the update. Ask again in a minute.";
const NO_APP: &str = "This Parrot isn't an app, so it can't be updated.";
const NEEDS_MOVE: &str = "Parrot has to be in Applications. The person can move it there.";
const NEEDS_PASSWORD: &str = "macOS asks for a password to replace Parrot. The person can open \
    Parrot, turn on Auto-update and click Update.";
const NOT_ALLOWED: &str = "macOS didn't let this process replace Parrot. The person can open \
    Parrot, then ask again.";
const NOT_INSTALLED: &str = "The update could not be downloaded or checked, so the installed \
    Parrot stays. Try again later.";
const TURNED_OFF: &str = "Updating was stopped in Parrot's window.";
const NO_ACCESS: &str = "Claude access was turned off meanwhile, so nothing was installed.";
const RECONNECT: &str = "Parrot was updated, and this connection is still to the old one. \
    Reconnect it to use the new version: type /mcp in Claude Code, or quit and reopen the \
    Claude app.";
const SILENT: &str = "Parrot is open but didn't answer. The person can quit it and open it again.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    UpToDate,
    Available,
    Waiting,
    Installed,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Report {
    pub state: State,
    /// "1.2.0 (23)", as it is on the disk now.
    installed: String,
    /// "1.2.1", if there is a newer one.
    latest: Option<String>,
    reason: Option<&'static str>,
}

/// Where releases come from.
pub trait Releases: Send + Sync + 'static {
    fn newer_than(&self, installed: &Installed) -> io::Result<Option<Release>>;
    fn prepare(&self, release: Release, bundle: &Path) -> io::Result<Ready>;
    /// Asks the open Parrot.
    fn ask_the_app(&self) -> io::Result<()>;
}

pub struct GitHub;

impl Releases for GitHub {
    fn newer_than(&self, installed: &Installed) -> io::Result<Option<Release>> {
        let system = tauri_plugin_os::version().to_string();
        tauri::async_runtime::block_on(Release::newer_than(installed, &system))
    }

    fn prepare(&self, release: Release, bundle: &Path) -> io::Result<Ready> {
        tauri::async_runtime::block_on(release.prepare(bundle))
    }

    fn ask_the_app(&self) -> io::Result<()> {
        update_request::ask()
    }
}

/// What came of an installation.
type Outcome = (State, Option<String>, Option<&'static str>);

struct Installation {
    outcome: Receiver<Outcome>,
    thread: JoinHandle<()>,
    version: Option<String>,
}

pub struct Updates {
    /// Parrot's own folder, with its locks.
    folder: PathBuf,
    bundle: Option<PathBuf>,
    releases: Arc<dyn Releases>,
    /// Whether nobody waits for the answer any more.
    is_unwanted: Box<dyn Fn() -> bool + Send>,
    /// The last look, which counts for a minute.
    looked: Option<(Instant, Result<Option<Release>, ()>)>,
    /// The last installation that came to an end, which counts as long.
    tried: Option<(Instant, Outcome)>,
    installation: Option<Installation>,
    answer_within: Duration,
}

impl Updates {
    pub fn new(
        folder: PathBuf,
        bundle: Option<PathBuf>,
        releases: Arc<dyn Releases>,
        is_unwanted: Box<dyn Fn() -> bool + Send>,
    ) -> Self {
        Self {
            folder,
            bundle,
            releases,
            is_unwanted,
            looked: None,
            tried: None,
            installation: None,
            answer_within: ANSWER_WITHIN,
        }
    }

    fn installed(&self) -> Installed {
        self.bundle
            .as_deref()
            .map_or_else(version::own, version::on_disk)
    }

    fn report(&self, (state, latest, reason): Outcome) -> Report {
        Report {
            state,
            installed: self.installed().label(),
            latest,
            reason,
        }
    }

    fn look(&mut self) -> Result<Option<Release>, ()> {
        match &self.looked {
            Some((at, found)) if at.elapsed() < CHECK_AGAIN_AFTER => found.clone(),
            _ => {
                let found = self.releases.newer_than(&self.installed()).map_err(|_| ());
                self.looked = Some((Instant::now(), found.clone()));
                found
            }
        }
    }

    pub fn check(&mut self) -> Report {
        let outcome = match self.look() {
            Ok(None) => (State::UpToDate, None, None),
            Ok(Some(release)) => (State::Available, Some(release.version), None),
            Err(()) => (State::Failed, None, Some(NO_ANSWER)),
        };
        self.report(outcome)
    }

    pub fn update(&mut self) -> Report {
        let outcome = self.outcome();
        self.report(outcome)
    }

    fn outcome(&mut self) -> Outcome {
        let Some(bundle) = self.bundle.clone() else {
            return (State::Failed, None, Some(NO_APP));
        };
        if self.installation.is_none() {
            let fresh = |at: &Instant| at.elapsed() < CHECK_AGAIN_AFTER;
            if let Some((_, outcome)) = self.tried.as_ref().filter(|(at, _)| fresh(at)) {
                return outcome.clone();
            }
            match app_lock::take_if_closed(&self.folder) {
                Ok(None) => return self.ask_the_app(&bundle),
                // Only to see that it's closed. It may open again until it is replaced.
                Ok(Some(lock)) => drop(lock),
                Err(_) => return (State::Failed, None, Some(NOT_ALLOWED)),
            }
            let release = match self.look() {
                Ok(None) => return (State::UpToDate, None, None),
                Ok(Some(release)) => release,
                Err(()) => return (State::Failed, None, Some(NO_ANSWER)),
            };
            self.begin(release, bundle);
        }
        self.wait()
    }

    fn begin(&mut self, release: Release, bundle: PathBuf) {
        let (tell, outcome) = mpsc::channel();
        let (folder, releases) = (self.folder.clone(), Arc::clone(&self.releases));
        let version = Some(release.version.clone());
        let thread = std::thread::spawn(move || {
            let _ = tell.send(install(&folder, &*releases, release, &bundle));
        });
        self.installation = Some(Installation {
            outcome,
            thread,
            version,
        });
    }

    fn wait(&mut self) -> Outcome {
        let started = Instant::now();
        while let Some(installation) = &self.installation {
            let outcome = match installation.outcome.recv_timeout(LOOK_EVERY) {
                Ok(outcome) => outcome,
                Err(RecvTimeoutError::Timeout) => {
                    if started.elapsed() < self.answer_within && !(self.is_unwanted)() {
                        continue;
                    }
                    let version = installation.version.clone();
                    return (State::Waiting, version, Some(DOWNLOADING));
                }
                Err(RecvTimeoutError::Disconnected) => {
                    let version = installation.version.clone();
                    (State::Failed, version, Some(NOT_INSTALLED))
                }
            };
            self.installation = None;
            if outcome.0 == State::Failed {
                self.tried = Some((Instant::now(), outcome.clone()));
            }
            return outcome;
        }
        (State::Failed, None, Some(NOT_INSTALLED))
    }

    fn ask_the_app(&self, bundle: &Path) -> Outcome {
        let before = version::on_disk(bundle).build;
        let asked = update_request::now();
        let started = Instant::now();
        if self.releases.ask_the_app().is_err() {
            return (State::Failed, None, Some(SILENT));
        }
        let mut latest = None;
        loop {
            std::thread::sleep(LOOK_EVERY);
            // It says nothing after it has replaced itself.
            let now = version::on_disk(bundle);
            if now.build > before {
                return (State::Installed, Some(now.version), Some(RECONNECT));
            }
            let status = update_request::status(&self.folder).filter(|status| status.at >= asked);
            if status.is_none() && started.elapsed() > APP_ANSWERS_WITHIN {
                return (State::Failed, None, Some(SILENT));
            }
            if let Some(status) = status {
                latest = status.version;
                let (state, reason) = match status.progress {
                    Progress::Working => (State::Waiting, None),
                    Progress::UpToDate => (State::UpToDate, None),
                    Progress::InUse => (State::Waiting, Some(IN_USE)),
                    Progress::TurnedOff => (State::Failed, Some(TURNED_OFF)),
                    Progress::NeedsMove => (State::Failed, Some(NEEDS_MOVE)),
                    Progress::NeedsPassword => (State::Failed, Some(NEEDS_PASSWORD)),
                    Progress::CouldNotCheck => (State::Failed, Some(NO_ANSWER)),
                    Progress::CouldNotInstall => (State::Failed, Some(NOT_INSTALLED)),
                };
                if status.progress != Progress::Working {
                    return (state, latest, reason);
                }
            }
            if started.elapsed() > self.answer_within || (self.is_unwanted)() {
                return (State::Waiting, latest, Some(DOWNLOADING));
            }
        }
    }

    /// What was begun is not left half done.
    pub fn finish(self) {
        if let Some(installation) = self.installation {
            let _ = installation.thread.join();
        }
    }
}

/// Replaces a closed Parrot.
fn install(folder: &Path, releases: &dyn Releases, release: Release, bundle: &Path) -> Outcome {
    let latest = Some(release.version.clone());
    let _only = match app_lock::try_named(folder, "update.lock") {
        Ok(Some(lock)) => lock,
        Ok(None) => return (State::Waiting, latest, Some(ANOTHER)),
        Err(_) => return (State::Failed, latest, Some(NOT_ALLOWED)),
    };
    if !crate::updates::can_replace(bundle) {
        let reason = if bundle.starts_with("/Applications") {
            NEEDS_PASSWORD
        } else {
            NEEDS_MOVE
        };
        return (State::Failed, latest, Some(reason));
    }
    // It may be turned off at any time, and then nothing new is begun.
    let may_go_on = || claude_access::is_on(&folder.join(settings::SETTINGS_STORE_PATH));
    if !may_go_on() {
        return (State::Failed, latest, Some(NO_ACCESS));
    }
    let build = release.build;
    let Ok(ready) = releases.prepare(release, bundle) else {
        return (State::Failed, latest, Some(NOT_INSTALLED));
    };
    // Nothing can have changed it so far, but the check is what lets it in.
    if ready.check().is_err() {
        return (State::Failed, latest, Some(NOT_INSTALLED));
    }
    // Held until the new one is there, so that none starts in between.
    let _closed = match app_lock::take_if_closed(folder) {
        Ok(Some(lock)) => lock,
        Ok(None) => return (State::Waiting, latest, Some(OPENED)),
        Err(_) => return (State::Failed, latest, Some(NOT_ALLOWED)),
    };
    if !may_go_on() {
        return (State::Failed, latest, Some(NO_ACCESS));
    }
    // Someone may have put a newer one there meanwhile.
    let is_there = || {
        version::on_disk(bundle)
            .build
            .is_some_and(|there| there >= build)
    };
    if !is_there() && ready.put_in_place().is_err() {
        return (State::Failed, latest, Some(NOT_ALLOWED));
    }
    if is_there() {
        (State::Installed, latest, Some(RECONNECT))
    } else {
        (State::Failed, latest, Some(NOT_INSTALLED))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::release::tests::{made_up_app, made_up_release, made_up_update};
    use crate::update_request::Status;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Mutex;

    type Act = Box<dyn FnOnce() + Send>;

    /// GitHub with one release, build 23, and an open Parrot that does what it's told.
    #[derive(Default)]
    pub struct MadeUp {
        pub offline: AtomicBool,
        broken: AtomicBool,
        pub looks: AtomicUsize,
        downloads: AtomicUsize,
        /// Before a download is finished.
        during: Mutex<Option<Act>>,
        /// The open Parrot, when it's asked.
        app: Mutex<Option<Act>>,
    }

    impl Releases for MadeUp {
        fn newer_than(&self, installed: &Installed) -> io::Result<Option<Release>> {
            self.looks.fetch_add(1, Ordering::SeqCst);
            if self.offline.load(Ordering::SeqCst) {
                return Err(io::Error::other("offline"));
            }
            let is_newer = installed.build.is_none_or(|build| build < 23);
            Ok(is_newer.then(|| made_up_release("1.2.0", 23)))
        }

        fn prepare(&self, release: Release, bundle: &Path) -> io::Result<Ready> {
            self.downloads.fetch_add(1, Ordering::SeqCst);
            if let Some(during) = self.during.lock().unwrap().take() {
                during();
            }
            if self.broken.load(Ordering::SeqCst) {
                return Err(io::Error::other("broken"));
            }
            made_up_update(release, bundle)
        }

        fn ask_the_app(&self) -> io::Result<()> {
            if let Some(app) = self.app.lock().unwrap().take() {
                std::thread::spawn(app);
            }
            Ok(())
        }
    }

    struct Mac {
        data: tempfile::TempDir,
        _applications: tempfile::TempDir,
        bundle: PathBuf,
        releases: Arc<MadeUp>,
    }

    impl Mac {
        fn with(version: &str, build: u64) -> Self {
            let applications = tempfile::tempdir().unwrap();
            let data = tempfile::tempdir().unwrap();
            access(data.path(), true);
            Self {
                data,
                bundle: made_up_app(applications.path(), version, build),
                _applications: applications,
                releases: Arc::default(),
            }
        }

        fn updates(&self) -> Updates {
            let folder = self.data.path().to_path_buf();
            let releases = Arc::clone(&self.releases) as Arc<dyn Releases>;
            let bundle = Some(self.bundle.clone());
            Updates::new(folder, bundle, releases, Box::new(|| false))
        }

        fn label(&self) -> String {
            version::on_disk(&self.bundle).label()
        }
    }

    fn access(folder: &Path, on: bool) {
        let settings = format!(r#"{{"settings":{{"claude_access":{on}}}}}"#);
        std::fs::write(folder.join(settings::SETTINGS_STORE_PATH), settings).unwrap();
    }

    fn write_status(folder: &Path, progress: Progress) {
        let status = Status {
            at: update_request::now(),
            progress,
            version: Some("1.2.0".into()),
        };
        update_request::write(folder, &status).unwrap();
    }

    #[test]
    fn checks_at_most_once_a_minute_and_installs_nothing() {
        let mac = Mac::with("1.1.0", 22);
        let mut updates = mac.updates();
        let found = updates.check();
        assert_eq!(
            serde_json::to_value(&found).unwrap(),
            serde_json::json!({
                "state": "available",
                "installed": "1.1.0 (22)",
                "latest": "1.2.0",
                "reason": null,
            })
        );
        assert_eq!(updates.check(), found);
        assert_eq!(mac.releases.looks.load(Ordering::SeqCst), 1);
        assert_eq!(mac.label(), "1.1.0 (22)");

        let mac = Mac::with("1.2.0", 23);
        assert_eq!(mac.updates().check().state, State::UpToDate);
        assert_eq!(mac.updates().update().state, State::UpToDate);

        mac.releases.offline.store(true, Ordering::SeqCst);
        let failed = mac.updates().check();
        assert_eq!(
            (failed.state, failed.reason),
            (State::Failed, Some(NO_ANSWER))
        );
    }

    #[test]
    fn replaces_a_closed_parrot() {
        let mac = Mac::with("1.1.0", 22);
        let done = mac.updates().update();
        assert_eq!(done.state, State::Installed);
        assert_eq!(done.reason, Some(RECONNECT));
        assert_eq!(done.installed, "1.2.0 (23)");
        assert_eq!(mac.label(), "1.2.0 (23)");
        // It can be opened again.
        assert!(app_lock::take_if_closed(mac.data.path()).unwrap().is_some());
    }

    #[test]
    fn says_that_it_failed_and_downloads_no_more_for_a_minute() {
        let mac = Mac::with("1.1.0", 22);
        mac.releases.broken.store(true, Ordering::SeqCst);
        let mut updates = mac.updates();
        for _ in 0..3 {
            let failed = updates.update();
            assert_eq!(
                (failed.state, failed.reason),
                (State::Failed, Some(NOT_INSTALLED))
            );
        }
        assert_eq!(mac.releases.downloads.load(Ordering::SeqCst), 1);
        assert_eq!(mac.label(), "1.1.0 (22)");
    }

    #[test]
    fn a_long_download_goes_on_after_the_answer() {
        let mac = Mac::with("1.1.0", 22);
        *mac.releases.during.lock().unwrap() =
            Some(Box::new(|| std::thread::sleep(Duration::from_millis(600))));
        let mut updates = mac.updates();
        updates.answer_within = Duration::from_millis(200);
        let waiting = updates.update();
        assert_eq!(
            (waiting.state, waiting.reason),
            (State::Waiting, Some(DOWNLOADING))
        );
        assert_eq!(waiting.installed, "1.1.0 (22)");
        updates.finish();
        assert_eq!(mac.label(), "1.2.0 (23)");
        assert_eq!(mac.releases.downloads.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn does_not_replace_a_parrot_that_was_opened_meanwhile() {
        let mac = Mac::with("1.1.0", 22);
        let held = Arc::new(Mutex::new(None));
        let (folder, holder) = (mac.data.path().to_path_buf(), Arc::clone(&held));
        *mac.releases.during.lock().unwrap() = Some(Box::new(move || {
            *holder.lock().unwrap() = app_lock::take_if_closed(&folder).unwrap();
        }));
        let mut updates = mac.updates();
        let waiting = updates.update();
        assert_eq!(
            (waiting.state, waiting.reason),
            (State::Waiting, Some(OPENED))
        );
        assert_eq!(mac.label(), "1.1.0 (22)");
        held.lock().unwrap().take();
        assert_eq!(updates.update().state, State::Installed);
    }

    #[test]
    fn installs_nothing_once_access_is_turned_off() {
        let mac = Mac::with("1.1.0", 22);
        let folder = mac.data.path().to_path_buf();
        *mac.releases.during.lock().unwrap() = Some(Box::new(move || access(&folder, false)));
        let failed = mac.updates().update();
        assert_eq!(
            (failed.state, failed.reason),
            (State::Failed, Some(NO_ACCESS))
        );
        assert_eq!(mac.label(), "1.1.0 (22)");
    }

    #[test]
    fn only_one_installs_at_a_time() {
        let mac = Mac::with("1.1.0", 22);
        let _other = app_lock::try_named(mac.data.path(), "update.lock").unwrap();
        let waiting = mac.updates().update();
        assert_eq!(
            (waiting.state, waiting.reason),
            (State::Waiting, Some(ANOTHER))
        );
        assert_eq!(mac.releases.downloads.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn says_why_it_cannot_be_replaced() {
        use std::os::unix::fs::PermissionsExt;
        let mac = Mac::with("1.1.0", 22);
        let applications = mac.bundle.parent().unwrap();
        let mode = |mode| {
            std::fs::set_permissions(applications, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        mode(0o500);
        let failed = mac.updates().update();
        mode(0o700);
        assert_eq!(
            (failed.state, failed.reason),
            (State::Failed, Some(NEEDS_MOVE))
        );
        assert_eq!(mac.releases.downloads.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn asks_an_open_parrot_and_tells_what_it_says() {
        let mac = Mac::with("1.1.0", 22);
        let _open = app_lock::take_if_closed(mac.data.path()).unwrap().unwrap();
        // An answer to somebody else, from before.
        write_status(mac.data.path(), Progress::UpToDate);
        std::thread::sleep(Duration::from_millis(5));
        for (progress, state, reason) in [
            (Progress::InUse, State::Waiting, Some(IN_USE)),
            (Progress::UpToDate, State::UpToDate, None),
            (Progress::CouldNotCheck, State::Failed, Some(NO_ANSWER)),
            (Progress::NeedsPassword, State::Failed, Some(NEEDS_PASSWORD)),
        ] {
            let folder = mac.data.path().to_path_buf();
            *mac.releases.app.lock().unwrap() = Some(Box::new(move || {
                write_status(&folder, Progress::Working);
                std::thread::sleep(Duration::from_millis(300));
                write_status(&folder, progress);
            }));
            let told = mac.updates().update();
            assert_eq!((told.state, told.reason), (state, reason), "{progress:?}");
        }
        // It is never touched from here.
        assert_eq!(mac.releases.downloads.load(Ordering::SeqCst), 0);
        assert_eq!(mac.label(), "1.1.0 (22)");
    }

    #[test]
    fn sees_that_an_open_parrot_has_replaced_itself() {
        let mac = Mac::with("1.1.0", 22);
        let _open = app_lock::take_if_closed(mac.data.path()).unwrap().unwrap();
        let (folder, bundle) = (mac.data.path().to_path_buf(), mac.bundle.clone());
        *mac.releases.app.lock().unwrap() = Some(Box::new(move || {
            write_status(&folder, Progress::Working);
            let update = made_up_update(made_up_release("1.2.0", 23), &bundle);
            update.unwrap().put_in_place().unwrap();
        }));
        let done = mac.updates().update();
        assert_eq!(done.state, State::Installed);
        assert_eq!(done.reason, Some(RECONNECT));
        assert_eq!(done.installed, "1.2.0 (23)");
    }

    #[test]
    fn an_open_parrot_that_says_nothing_is_not_waited_for_long() {
        let mac = Mac::with("1.1.0", 22);
        let _open = app_lock::take_if_closed(mac.data.path()).unwrap().unwrap();
        let started = Instant::now();
        let failed = mac.updates().update();
        assert_eq!((failed.state, failed.reason), (State::Failed, Some(SILENT)));
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
