//! Keeps Parrot up to date. It asks GitHub for the latest release now and then
//! and installs a newer one by itself while nobody is using the app, unless
//! Auto-update is off. Until then the window and the tray offer it for one click. `scripts/release.sh` publishes
//! the feed this reads.

#[cfg(target_os = "macos")]
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use log::{debug, info, warn};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_updater::{Update, UpdaterExt};
use tauri_specta::Event;
use tokio::sync::Notify;

use crate::notices::{self, Notice, NoticeCode, NoticeSource};
use crate::{cli::CliArgs, settings, tray};

/// Leaves the start to loading the model and the shortcuts.
const FIRST_CHECK: Duration = Duration::from_secs(10);
const CHECK_EVERY: Duration = Duration::from_secs(60 * 60);
/// After a check that failed: the Mac is often online again in a moment.
const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);
/// How often to see whether a check is due or an update can go in. Timers stand
/// still while the Mac sleeps, so a check is due by the clock on the wall.
const LOOK_EVERY: Duration = Duration::from_secs(60);
/// Each try downloads the whole app again.
const MAX_TRIES: u32 = 3;

/// Tell the Parrot started after an update what was installed, and whether the
/// window was closed.
const UPDATED_TO: &str = "HANDY_UPDATED_TO";
const UPDATED_HIDDEN: &str = "HANDY_UPDATED_HIDDEN";

/// The release to offer, if there is one, and whether it's being installed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type, Event)]
pub struct UpdateStatus {
    pub version: Option<String>,
    pub installing: bool,
}

#[derive(Default)]
pub struct UpdateState {
    status: Mutex<UpdateStatus>,
    /// Wakes `watch` for a check that shouldn't wait its turn.
    check_now: Notify,
}

impl UpdateState {
    fn lock(&self) -> MutexGuard<'_, UpdateStatus> {
        self.status.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The version to offer, or `None` while there is none or it's on its way.
pub fn offered(app: &AppHandle) -> Option<String> {
    let status = app.try_state::<UpdateState>()?.lock().clone();
    status.version.filter(|_| !status.installing)
}

/// The release that is out, and whether it's on its way.
#[cfg(target_os = "macos")]
pub fn status(app: &AppHandle) -> UpdateStatus {
    app.try_state::<UpdateState>()
        .map(|state| state.lock().clone())
        .unwrap_or_default()
}

/// Returns whether anything changed.
fn change(app: &AppHandle, update: impl FnOnce(&mut UpdateStatus)) -> bool {
    {
        let state = app.state::<UpdateState>();
        let mut status = state.lock();
        let before = status.clone();
        update(&mut status);
        if *status == before {
            return false;
        }
        // Under the lock, so the last event always matches the state.
        if let Err(e) = status.emit(app) {
            warn!("Failed to emit the update status: {e}");
        }
    }
    tray::update_tray_menu(app);
    true
}

/// Parrot starts again with the arguments it had. After an update it must not open
/// a window nobody asked for, or start recording.
pub fn adjust_args_after_update(args: &mut CliArgs) {
    if std::env::var_os(UPDATED_TO).is_none() {
        return;
    }
    args.start_hidden = std::env::var_os(UPDATED_HIDDEN).is_some();
    args.toggle_transcription = false;
    args.toggle_post_process = false;
}

/// Looks for an update right away, for when Auto-update is turned on.
pub fn check_now(app: &AppHandle) {
    if let Some(state) = app.try_state::<UpdateState>() {
        state.check_now.notify_one();
    }
}

/// Looks for updates for as long as Parrot runs. Never in a debug build, which an
/// update would replace.
pub fn watch(app: &AppHandle) {
    if cfg!(debug_assertions) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        let mut checked: Option<SystemTime> = None;
        let mut wait = CHECK_EVERY;
        let mut tries = Tries::after_start(std::env::var(UPDATED_TO).ok());
        loop {
            if settings::update_checks_effectively_enabled(&settings::get_settings(&app)) {
                if is_due(checked, wait, SystemTime::now()) {
                    checked = Some(SystemTime::now());
                    wait = CHECK_EVERY;
                    // Being offline is no news to the user.
                    if let Err(e) = check(&app).await {
                        debug!("Could not check for an update: {e}");
                        wait = RETRY_AFTER;
                    }
                }
                if let Some(version) = offered(&app) {
                    let wanted = settings::get_settings(&app).auto_update;
                    if wanted
                        && is_unattended(&app)
                        && can_replace_itself()
                        && tries.allow(&version)
                    {
                        install_by_itself(&app, &mut tries).await;
                    }
                }
            }
            tokio::select! {
                () = tokio::time::sleep(LOOK_EVERY) => {}
                () = app.state::<UpdateState>().inner().check_now.notified() => checked = None,
            }
        }
    });
}

fn is_due(checked: Option<SystemTime>, wait: Duration, now: SystemTime) -> bool {
    match checked.map(|at| now.duration_since(at)) {
        Some(Ok(since)) => since >= wait,
        // Never checked, or the clock was set back.
        _ => true,
    }
}

/// Counts failed installs, so a broken release isn't downloaded over and over.
#[derive(Default)]
struct Tries {
    version: String,
    failed: u32,
}

impl Tries {
    /// A release that was just installed and is still offered would restart Parrot
    /// forever, so that one is left to the user.
    fn after_start(installed: Option<String>) -> Self {
        match installed {
            Some(version) => Self {
                version,
                failed: MAX_TRIES,
            },
            None => Self::default(),
        }
    }

    fn allow(&mut self, version: &str) -> bool {
        if self.version != version {
            self.version = version.to_string();
            self.failed = 0;
        }
        self.failed < MAX_TRIES
    }
}

/// Whether a restart would go unnoticed: no dictation, and nothing is open.
fn is_unattended(app: &AppHandle) -> bool {
    !tray::dictation_in_progress(app) && !window_is_open(app)
}

fn window_is_open(app: &AppHandle) -> bool {
    #[cfg(target_os = "macos")]
    if crate::menu_window::is_open() {
        return true;
    }
    main_window_is_open(app)
}

fn main_window_is_open(app: &AppHandle) -> bool {
    app.get_webview_window("main")
        .is_some_and(|window| window.is_visible().unwrap_or(false))
}

/// Without these rights, installing asks for the password of the Mac. That must
/// only follow a click.
#[cfg(target_os = "macos")]
fn can_replace_itself() -> bool {
    let Ok(binary) = std::env::current_exe() else {
        return false;
    };
    // Parrot.app/Contents/MacOS/Parrot
    binary.ancestors().nth(3).is_some_and(|bundle| {
        bundle.extension().is_some_and(|ext| ext == "app")
            && is_writable(bundle)
            && bundle.parent().is_some_and(is_writable)
    })
}

/// The installers of other systems may show windows of their own.
#[cfg(not(target_os = "macos"))]
fn can_replace_itself() -> bool {
    false
}

#[cfg(target_os = "macos")]
fn is_writable(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(path.as_os_str().as_bytes())
        // SAFETY: the string is valid and ends with a zero for the whole call.
        .is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::W_OK) } == 0)
}

/// Failing is only logged: the user didn't ask for it, and still sees the offer.
async fn install_by_itself(app: &AppHandle, tries: &mut Tries) {
    if !change(app, |status| status.installing = true) {
        return;
    }
    match download(app).await {
        Ok(Some((update, bytes))) => {
            wait_for_dictation(app).await;
            if window_is_open(app) {
                debug!("The window was opened, the update waits");
            } else if let Err(e) = replace_and_restart(app, &update, bytes).await {
                warn!("Could not update by itself: {e}");
                tries.failed += 1;
            }
            change(app, |status| status.installing = false);
        }
        Ok(None) => {
            change(app, |status| *status = UpdateStatus::default());
        }
        Err(e) => {
            warn!("Could not download the update: {e}");
            tries.failed += 1;
            change(app, |status| status.installing = false);
        }
    }
}

/// The newer release, if there is one this system can run.
async fn find(app: &AppHandle) -> tauri_plugin_updater::Result<Option<Update>> {
    let found = app.updater()?.check().await?;
    Ok(found.filter(|update| {
        let system = tauri_plugin_os::version().to_string();
        let fits = fits_this_system(&update.raw_json, &system);
        if !fits {
            info!(
                "Parrot {} needs a newer system than {system}",
                update.version
            );
        }
        fits
    }))
}

/// An app that needs a newer macOS would replace this one and then not open.
/// Releases that don't say what they need are taken as before.
fn fits_this_system(release: &serde_json::Value, system: &str) -> bool {
    let parts = |version: &str| -> Option<Vec<u32>> {
        let mut parts = version
            .split('.')
            .map(|part| part.trim().parse().ok())
            .collect::<Option<Vec<u32>>>()?;
        parts.resize(3, 0);
        Some(parts)
    };
    let needed = release["minimum_system_version"].as_str().and_then(parts);
    match (needed, parts(system)) {
        (Some(needed), Some(system)) => system >= needed,
        _ => true,
    }
}

async fn check(app: &AppHandle) -> tauri_plugin_updater::Result<()> {
    let found = find(app).await?.map(|update| update.version);
    if let Some(version) = &found {
        info!("Parrot {version} is out");
    }
    change(app, |status| {
        if !status.installing {
            status.version = found;
        }
    });
    Ok(())
}

/// Installs the latest release and starts it. Does nothing if that's already
/// under way.
pub fn install(app: &AppHandle) {
    if !change(app, |status| status.installing = true) {
        return;
    }
    notices::clear(app, NoticeSource::Update);

    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let result = match download(&app).await {
            Ok(Some((update, bytes))) => {
                wait_for_dictation(&app).await;
                replace_and_restart(&app, &update, bytes).await
            }
            Ok(None) => {
                change(&app, |status| *status = UpdateStatus::default());
                Ok(())
            }
            Err(e) => Err(e),
        };
        if let Err(e) = result {
            warn!("Could not update: {e}");
            change(&app, |status| status.installing = false);
            notices::raise(
                &app,
                Notice::new(NoticeCode::UpdateFailed, NoticeSource::Update)
                    .with_detail(e.to_string()),
            );
        }
    });
}

/// `None` if there turned out to be nothing newer.
async fn download(app: &AppHandle) -> tauri_plugin_updater::Result<Option<(Update, Vec<u8>)>> {
    let Some(update) = find(app).await? else {
        return Ok(None);
    };
    let bytes = update.download(|_, _| {}, || {}).await?;
    // Here and not right before installing: it takes a moment, in which a
    // dictation could start.
    #[cfg(target_os = "macos")]
    let bytes = {
        let version = update.version.clone();
        tauri::async_runtime::spawn_blocking(move || verify(&bytes, &version).map(|()| bytes))
            .await
            .map_err(std::io::Error::other)??
    };
    Ok(Some((update, bytes)))
}

/// The restart would lose what is being said.
async fn wait_for_dictation(app: &AppHandle) {
    while tray::dictation_in_progress(app) {
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}

/// What macOS must confirm about an update: it's Parrot, from its developer, and
/// Apple has checked it.
#[cfg(target_os = "macos")]
const REQUIREMENT: &str = "=identifier \"co.superdone.say\" and anchor apple generic \
    and certificate leaf[subject.OU] = \"6HY86HTCHT\" and notarized";

/// The updater's own signature covers the archive, but not which version it is:
/// the feed only says so. Without this, whoever can change the feed could pass off
/// an old Parrot as a new one. The app is unpacked aside, so a wrong one never
/// touches the installed copy.
#[cfg(target_os = "macos")]
fn verify(archive: &[u8], version: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let folder = tempfile::tempdir()?;
    let mut unpack = Command::new("/usr/bin/tar")
        .args(["-xzf", "-", "-C"])
        .arg(folder.path())
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let written = unpack
        .stdin
        .take()
        .map_or(Ok(()), |mut stdin| stdin.write_all(archive));
    if !unpack.wait()?.success() {
        return Err(std::io::Error::other("the update can't be unpacked"));
    }
    written?;

    // The plugin installs whatever is in the archive, so there must be one app.
    let mut entries = std::fs::read_dir(folder.path())?;
    let (Some(app), None) = (entries.next().transpose()?, entries.next()) else {
        return Err(std::io::Error::other("the update isn't a single app"));
    };
    verify_app(&app.path(), version, REQUIREMENT)
}

#[cfg(target_os = "macos")]
fn verify_app(app: &Path, version: &str, requirement: &str) -> std::io::Result<()> {
    use std::process::Command;

    let signature = Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict", "-R"])
        .arg(requirement)
        .arg(app)
        .output()?;
    if !signature.status.success() {
        return Err(std::io::Error::other(format!(
            "the update isn't from Parrot's developer: {}",
            String::from_utf8_lossy(&signature.stderr).trim()
        )));
    }
    // Part of what the signature covers.
    let plist = Command::new("/usr/libexec/PlistBuddy")
        .args(["-c", "Print :CFBundleShortVersionString"])
        .arg(app.join("Contents/Info.plist"))
        .output()?;
    let found = String::from_utf8_lossy(&plist.stdout).trim().to_string();
    if found != version {
        return Err(std::io::Error::other(format!(
            "the update is Parrot {found}, not {version}"
        )));
    }
    Ok(())
}

/// Only returns if it fails.
async fn replace_and_restart(
    app: &AppHandle,
    update: &Update,
    bytes: Vec<u8>,
) -> tauri_plugin_updater::Result<()> {
    update.install(bytes)?;
    // One may have started while the app was being replaced.
    wait_for_dictation(app).await;
    info!("Updated to {}, restarting", update.version);
    std::env::set_var(UPDATED_TO, &update.version);
    if main_window_is_open(app) {
        std::env::remove_var(UPDATED_HIDDEN);
    } else {
        std::env::set_var(UPDATED_HIDDEN, "1");
    }
    app.restart()
}

#[tauri::command]
#[specta::specta]
pub fn get_update_status(state: State<'_, UpdateState>) -> UpdateStatus {
    state.lock().clone()
}

#[tauri::command]
#[specta::specta]
pub fn install_update(app: AppHandle) {
    install(&app);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An app signed without a developer, as anyone can make one.
    #[cfg(target_os = "macos")]
    fn signed_app(folder: &Path, version: &str) -> std::path::PathBuf {
        let app = folder.join("Parrot.app");
        let contents = app.join("Contents");
        std::fs::create_dir_all(contents.join("MacOS")).unwrap();
        std::fs::copy("/usr/bin/true", contents.join("MacOS/Parrot")).unwrap();
        std::fs::write(
            contents.join("Info.plist"),
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>
                <key>CFBundleExecutable</key><string>Parrot</string>
                <key>CFBundleIdentifier</key><string>co.superdone.say</string>
                <key>CFBundlePackageType</key><string>APPL</string>
                <key>CFBundleShortVersionString</key><string>{version}</string>
                </dict></plist>"#
            ),
        )
        .unwrap();
        let signed = std::process::Command::new("/usr/bin/codesign")
            .args(["--force", "--sign", "-"])
            .arg(&app)
            .output()
            .unwrap();
        assert!(signed.status.success(), "{signed:?}");
        app
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn takes_only_the_version_it_was_promised() {
        let folder = tempfile::tempdir().unwrap();
        let app = signed_app(folder.path(), "0.1.9");
        let parrot = "=identifier \"co.superdone.say\"";

        verify_app(&app, "0.1.9", parrot).unwrap();
        let old = verify_app(&app, "0.3.0", parrot).unwrap_err().to_string();
        assert!(old.contains("is Parrot 0.1.9, not 0.3.0"), "{old}");

        std::fs::write(app.join("Contents/Info.plist"), "changed").unwrap();
        assert!(verify_app(&app, "0.1.9", parrot).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn takes_an_update_only_from_its_developer() {
        let folder = tempfile::tempdir().unwrap();
        signed_app(folder.path(), "0.3.0");
        let archive = std::process::Command::new("/usr/bin/tar")
            .args(["-czf", "-", "-C"])
            .arg(folder.path())
            .arg("Parrot.app")
            .output()
            .unwrap()
            .stdout;

        let stranger = verify(&archive, "0.3.0").unwrap_err().to_string();
        assert!(
            stranger.contains("isn't from Parrot's developer"),
            "{stranger}"
        );
        assert!(verify(b"not an archive", "0.3.0").is_err());
    }

    /// Run before a release: PARROT_ARCHIVE=Parrot.app.tar.gz PARROT_VERSION=0.3.0
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "needs a notarized build"]
    fn takes_the_release() {
        let archive = std::fs::read(std::env::var("PARROT_ARCHIVE").unwrap()).unwrap();
        verify(&archive, &std::env::var("PARROT_VERSION").unwrap()).unwrap();
        assert!(verify(&archive, "99.0.0").is_err());
    }

    #[test]
    fn leaves_out_a_release_this_system_cannot_run() {
        let release = serde_json::json!({ "minimum_system_version": "14.0" });
        assert!(!fits_this_system(&release, "13.7.1"));
        assert!(fits_this_system(&release, "14.0.0"));
        assert!(fits_this_system(&release, "14"));
        assert!(fits_this_system(&release, "26.1"));
        // Older feeds don't say.
        assert!(fits_this_system(&serde_json::json!({}), "13.7.1"));
    }

    #[test]
    fn checks_by_the_clock() {
        let now = SystemTime::now();
        assert!(is_due(None, CHECK_EVERY, now));
        assert!(!is_due(Some(now - CHECK_EVERY / 2), CHECK_EVERY, now));
        assert!(is_due(Some(now - CHECK_EVERY), CHECK_EVERY, now));
        // A failed check is tried again sooner.
        assert!(is_due(Some(now - RETRY_AFTER), RETRY_AFTER, now));
        // The clock was set back.
        assert!(is_due(Some(now + CHECK_EVERY), CHECK_EVERY, now));
    }

    #[test]
    fn gives_up_on_a_release_that_keeps_failing() {
        let mut tries = Tries::after_start(None);
        for _ in 0..MAX_TRIES {
            assert!(tries.allow("1.0.1"));
            tries.failed += 1;
        }
        assert!(!tries.allow("1.0.1"));
        assert!(tries.allow("1.0.2"));
    }

    #[test]
    fn never_installs_the_same_release_twice_in_a_row() {
        let mut tries = Tries::after_start(Some("1.0.1".into()));
        assert!(!tries.allow("1.0.1"));
        assert!(tries.allow("1.0.2"));
    }
}
