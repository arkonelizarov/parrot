//! Keeps Parrot up to date while Auto-update is on. It asks GitHub for the latest
//! release at once when that is turned on, and then now and again. A newer one is
//! downloaded right away and put in place as soon as nobody is using the app. While
//! Auto-update is off, nothing here contacts GitHub, and no update is offered.
//! `scripts/release.sh` publishes the feed this reads.

#[cfg(target_os = "macos")]
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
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
const FIRST_CHECK: Duration = Duration::from_secs(60);
const CHECK_EVERY: Duration = Duration::from_secs(60 * 60);
/// How often to see whether a check is due. Timers stand
/// still while the Mac sleeps, so a check is due by the clock on the wall.
const LOOK_EVERY: Duration = Duration::from_secs(60);
/// How often a downloaded update looks whether it can go in.
const WAIT_STEP: Duration = Duration::from_secs(1);
/// A window nobody has touched for this long doesn't hold an update up.
const UNTOUCHED: Duration = Duration::from_secs(5 * 60);
/// A network that takes the question and never answers must not stop the checks.
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// How long "Up to date" and "Could not update" stay.
const RESULT_STAYS: Duration = Duration::from_secs(4);
/// Each try downloads the whole app again.
const MAX_TRIES: u32 = 3;

/// The archive is kept in memory until it is checked. It is about 15 MB now.
const MAX_DOWNLOAD: usize = 100 * 1024 * 1024;

/// Tell the Parrot started after an update what was installed, and whether the
/// window was closed.
const UPDATED_TO: &str = "HANDY_UPDATED_TO";
const UPDATED_HIDDEN: &str = "HANDY_UPDATED_HIDDEN";

/// The newer release, if there is one, and what is being done about updates.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type, Event)]
pub struct UpdateStatus {
    pub version: Option<String>,
    pub stage: UpdateStage,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStage {
    #[default]
    Idle,
    Checking,
    /// For a moment after a check.
    UpToDate,
    Installing,
    Failed,
    /// macOS runs a fresh download from a place where it can't be replaced.
    NeedsMove,
    /// Only a click can install it: that may ask for the password of the Mac.
    ByHand,
}

impl UpdateStatus {
    /// The version to offer for a click: only where Auto-update is on and can't
    /// install it by itself.
    pub fn offered(&self, auto_update: bool) -> Option<&str> {
        self.version
            .as_deref()
            .filter(|_| auto_update && self.stage == UpdateStage::ByHand)
    }
}

#[derive(Default)]
pub struct UpdateState {
    status: Mutex<UpdateStatus>,
    /// Counts the checks, so that one doesn't clear the result of the next.
    checks: AtomicU32,
    /// Wakes `watch` for a check that shouldn't wait its turn.
    check_now: Notify,
}

impl UpdateState {
    fn lock(&self) -> MutexGuard<'_, UpdateStatus> {
        self.status.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The version to offer for a click.
pub fn offered(app: &AppHandle, auto_update: bool) -> Option<String> {
    status(app).offered(auto_update).map(str::to_string)
}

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

/// Whether an older Parrot replaced itself with this one and started it.
#[cfg(target_os = "macos")]
pub fn was_just_updated() -> bool {
    std::env::var_os(UPDATED_TO).is_some()
}

/// Whether it did so without a window.
#[cfg(target_os = "macos")]
pub fn was_updated_hidden() -> bool {
    std::env::var_os(UPDATED_HIDDEN).is_some()
}

/// Parrot starts again with the arguments it had. After an update it must not open
/// a window nobody asked for, or start recording.
pub fn adjust_args_after_update(args: &mut CliArgs) {
    if std::env::var_os(UPDATED_TO).is_none() {
        return;
    }
    args.start_hidden = std::env::var_os(UPDATED_HIDDEN).is_some();
    #[cfg(not(target_os = "macos"))]
    {
        args.toggle_transcription = false;
        args.toggle_post_process = false;
    }
}

/// Looks for an update right away, for when Auto-update is turned on. Turning it
/// off and on again is how to check for updates.
pub fn check_now(app: &AppHandle) {
    if let Some(state) = app.try_state::<UpdateState>() {
        state.check_now.notify_one();
    }
}

/// Forgets what was found, for when Auto-update is turned off. A check or a download
/// under way sees the setting by itself and stops, see [`unless_turned_off`].
pub fn turned_off(app: &AppHandle) {
    if app.try_state::<UpdateState>().is_some() {
        begin(app, UpdateStage::Idle);
        change(app, |status| {
            if status.stage != UpdateStage::Installing {
                status.version = None;
            }
        });
    }
}

/// Drops `work`, and with it the connection to GitHub, once Auto-update is off.
async fn unless_turned_off<T>(
    app: &AppHandle,
    work: impl std::future::Future<Output = T>,
) -> Option<T> {
    let off = async {
        while auto_update_is_on(app) {
            tokio::time::sleep(WAIT_STEP).await;
        }
    };
    unless(off, work).await
}

/// `None` if `stop` came first.
async fn unless<T>(
    stop: impl std::future::Future<Output = ()>,
    work: impl std::future::Future<Output = T>,
) -> Option<T> {
    tokio::select! {
        biased;
        () = stop => None,
        result = work => Some(result),
    }
}

/// Looks for updates for as long as Parrot runs and Auto-update is on. Never in a
/// debug build, which an update would replace.
pub fn watch(app: &AppHandle) {
    if cfg!(debug_assertions) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let check_now = &app.state::<UpdateState>().inner().check_now;
        let mut asked = tokio::select! {
            () = tokio::time::sleep(FIRST_CHECK) => false,
            () = check_now.notified() => true,
        };
        let mut checked: Option<SystemTime> = None;
        let mut tries = Tries::after_start(std::env::var(UPDATED_TO).ok());
        loop {
            if auto_update_is_on(&app) && (asked || is_due(checked, SystemTime::now())) {
                if asked {
                    tries.start_over();
                }
                look(&app, &mut tries).await;
                // After the look: it may have waited long for the window to close.
                checked = Some(SystemTime::now());
            }
            asked = tokio::select! {
                () = tokio::time::sleep(LOOK_EVERY) => false,
                () = check_now.notified() => true,
            };
        }
    });
}

fn is_due(checked: Option<SystemTime>, now: SystemTime) -> bool {
    match checked.map(|at| now.duration_since(at)) {
        Some(Ok(since)) => since >= CHECK_EVERY,
        // Never checked, or the clock was set back.
        _ => true,
    }
}

/// Counts failed installs, so a broken release isn't downloaded over and over.
#[derive(Default)]
struct Tries {
    version: String,
    failed: u32,
    /// What this Parrot was started by.
    installed: Option<String>,
}

impl Tries {
    /// A release that was just installed and is still offered would restart Parrot
    /// forever, so that one is left to the user.
    fn after_start(installed: Option<String>) -> Self {
        Self {
            installed,
            ..Self::default()
        }
    }

    /// For when the user asks for a check. It doesn't let in what was just installed.
    fn start_over(&mut self) {
        self.failed = 0;
    }

    fn allow(&mut self, version: &str) -> bool {
        if self.version != version {
            self.version = version.to_string();
            self.failed = 0;
        }
        self.failed < MAX_TRIES && self.installed.as_deref() != Some(version)
    }
}

/// Whether a restart would go unnoticed: no dictation, and no window is in use.
fn is_unattended(app: &AppHandle) -> bool {
    !tray::dictation_in_progress(app) && !window_is_in_use(app)
}

fn window_is_in_use(app: &AppHandle) -> bool {
    #[cfg(target_os = "macos")]
    if crate::menu_window::is_open() && idle::of_the_mac() < UNTOUCHED {
        return true;
    }
    main_window_is_open(app)
        && (UNSAVED_INPUT.load(Ordering::SeqCst) || idle::of_the_main_window() < UNTOUCHED)
}

/// Whether something was typed into the main window that a restart would lose.
static UNSAVED_INPUT: AtomicBool = AtomicBool::new(false);

#[tauri::command]
#[specta::specta]
pub fn set_unsaved_input(unsaved: bool) {
    UNSAVED_INPUT.store(unsaved, Ordering::SeqCst);
}

/// For a main window that is about to be built: nothing is typed into it yet. The page
/// of the last one went with its window, and couldn't say that its text is gone.
pub fn main_window_is_new() {
    UNSAVED_INPUT.store(false, Ordering::SeqCst);
}

/// How long ago something was last done.
pub mod idle {
    use std::sync::{Mutex, PoisonError};
    use std::time::{Duration, Instant};

    /// When the main window last lost the keyboard. `None` while it has it.
    static LEFT: Mutex<Option<Instant>> = Mutex::new(None);

    pub fn main_window_focused(focused: bool) {
        *LEFT.lock().unwrap_or_else(PoisonError::into_inner) = (!focused).then(Instant::now);
    }

    pub fn of_the_main_window() -> Duration {
        let left = *LEFT.lock().unwrap_or_else(PoisonError::into_inner);
        since_touched(left, of_the_mac())
    }

    /// What is done on the Mac while the window has the keyboard is done in it.
    pub(super) fn since_touched(left: Option<Instant>, of_the_mac: Duration) -> Duration {
        left.map_or(of_the_mac, |left| left.elapsed())
    }

    /// Since the last key, click or move of the pointer.
    #[cfg(target_os = "macos")]
    pub fn of_the_mac() -> Duration {
        #[link(name = "CoreGraphics", kind = "framework")]
        unsafe extern "C" {
            fn CGEventSourceSecondsSinceLastEventType(state: i32, event: u32) -> f64;
        }
        /// `kCGEventSourceStateHIDSystemState` and `kCGAnyInputEventType`.
        const OF_THE_USER: i32 = 1;
        const ANY: u32 = u32::MAX;
        // SAFETY: takes and returns plain numbers, on any thread.
        let seconds = unsafe { CGEventSourceSecondsSinceLastEventType(OF_THE_USER, ANY) };
        Duration::try_from_secs_f64(seconds).unwrap_or_default()
    }

    /// Nothing is installed there without a click.
    #[cfg(not(target_os = "macos"))]
    pub fn of_the_mac() -> Duration {
        Duration::ZERO
    }
}

fn main_window_is_open(app: &AppHandle) -> bool {
    app.get_webview_window("main")
        .is_some_and(|window| window.is_visible().unwrap_or(false))
}

fn auto_update_is_on(app: &AppHandle) -> bool {
    let settings = settings::get_settings(app);
    settings.auto_update && settings::update_checks_effectively_enabled(&settings)
}

/// Without these rights, installing asks for the password of the Mac. That must
/// only follow a click.
#[cfg(target_os = "macos")]
fn can_replace_itself() -> bool {
    let Ok(binary) = std::env::current_exe() else {
        return false;
    };
    bundle_of(&binary)
        .is_some_and(|bundle| is_writable(bundle) && bundle.parent().is_some_and(is_writable))
}

/// Whether moving Parrot to Applications would let it replace itself.
#[cfg(target_os = "macos")]
fn needs_move() -> bool {
    std::env::current_exe().is_ok_and(|binary| {
        bundle_of(&binary).is_some_and(|bundle| !bundle.starts_with("/Applications"))
    })
}

#[cfg(not(target_os = "macos"))]
fn needs_move() -> bool {
    false
}

/// Whether Parrot was opened right from the disk image it came in, or from the place
/// where macOS puts a download that was never moved. Both can only be read.
#[tauri::command]
#[specta::specta]
pub fn runs_from_a_disk_image() -> bool {
    #[cfg(target_os = "macos")]
    return std::env::current_exe().is_ok_and(|binary| is_on_a_read_only_disk(&binary));
    #[cfg(not(target_os = "macos"))]
    false
}

#[cfg(target_os = "macos")]
fn is_on_a_read_only_disk(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    let mut disk = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the string ends with a zero, and `disk` has room for what is written.
    if unsafe { libc::statfs(path.as_ptr(), disk.as_mut_ptr()) } != 0 {
        return false;
    }
    // SAFETY: it succeeded, so `disk` is filled in.
    let flags = unsafe { disk.assume_init() }.f_flags;
    flags & libc::MNT_RDONLY as u32 != 0
}

/// Parrot.app for Parrot.app/Contents/MacOS/Parrot
#[cfg(target_os = "macos")]
pub fn bundle_of(binary: &Path) -> Option<&Path> {
    let bundle = binary.ancestors().nth(3)?;
    bundle
        .extension()
        .is_some_and(|ext| ext == "app")
        .then_some(bundle)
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

/// One check, and the update if there is one. Failing only shows in the tip of
/// Auto-update, for a moment.
async fn look(app: &AppHandle, tries: &mut Tries) {
    // Not over an update that a click has started.
    if !begin(app, UpdateStage::Checking) {
        return;
    }
    let check = app
        .state::<UpdateState>()
        .checks
        .fetch_add(1, Ordering::SeqCst)
        + 1;
    let Some(found) = unless_turned_off(app, find(app)).await else {
        turned_off(app);
        return;
    };
    let update = match found {
        Ok(Some(update)) => update,
        Ok(None) => {
            finish_check(app, UpdateStage::UpToDate, Some(None));
            clear_result_later(app, check);
            return;
        }
        Err(e) => {
            debug!("Could not check for an update: {e}");
            finish_check(app, UpdateStage::Failed, None);
            clear_result_later(app, check);
            return;
        }
    };
    let version = update.version.clone();
    info!("Parrot {version} is out");
    let stage = if !can_replace_itself() {
        if needs_move() {
            UpdateStage::NeedsMove
        } else {
            UpdateStage::ByHand
        }
    } else if !tries.allow(&version) {
        UpdateStage::Failed
    } else {
        UpdateStage::Installing
    };
    if !finish_check(app, stage, Some(Some(release_label(&update)))) {
        return;
    }
    if stage != UpdateStage::Installing {
        clear_result_later(app, check);
        // It may have been turned off just before this was shown.
        if !auto_update_is_on(app) {
            turned_off(app);
        }
        return;
    }

    let installed = match unless_turned_off(app, download(&update)).await {
        Some(Ok(bytes)) => replace_and_restart(app, &update, bytes, Start::ByItself).await,
        Some(Err(e)) => Err(e),
        None => Ok(()),
    };
    match installed {
        Ok(()) => {
            debug!("Nothing to install any more, so the update is dropped");
            change(app, |status| *status = UpdateStatus::default());
        }
        Err(e) => {
            warn!("Could not update by itself: {e}");
            tries.failed += 1;
            change(app, |status| status.stage = UpdateStage::Failed);
            clear_result_later(app, check);
        }
    }
}

/// Returns `false` while an update is being installed, which nothing may interrupt.
fn begin(app: &AppHandle, stage: UpdateStage) -> bool {
    let mut free = false;
    change(app, |status| {
        free = status.stage != UpdateStage::Installing;
        if free {
            status.stage = stage;
        }
    });
    free
}

/// Shows what a check found, unless a click has started an update meanwhile, which
/// returns `false`.
fn finish_check(app: &AppHandle, stage: UpdateStage, found: Option<Option<String>>) -> bool {
    let mut free = false;
    change(app, |status| {
        free = status.stage != UpdateStage::Installing;
        if free {
            status.stage = stage;
            if let Some(version) = found {
                status.version = version;
            }
        }
    });
    free
}

fn clear_result_later(app: &AppHandle, check: u32) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(RESULT_STAYS).await;
        if app.state::<UpdateState>().checks.load(Ordering::SeqCst) == check {
            change(&app, |status| {
                if matches!(status.stage, UpdateStage::UpToDate | UpdateStage::Failed) {
                    status.stage = UpdateStage::Idle;
                }
            });
        }
    });
}

async fn in_time<T>(
    limit: Duration,
    work: impl std::future::Future<Output = tauri_plugin_updater::Result<T>>,
) -> tauri_plugin_updater::Result<T> {
    tokio::time::timeout(limit, work)
        .await
        .map_err(std::io::Error::from)?
}

/// The newer release, if there is one this system can run.
async fn find(app: &AppHandle) -> tauri_plugin_updater::Result<Option<Update>> {
    let found = in_time(CHECK_TIMEOUT, app.updater()?.check()).await?;
    let this_build = crate::version::installed_build(app);
    Ok(found.filter(|update| {
        if !is_newer_build(&update.raw_json, this_build) {
            info!(
                "Parrot {} is not a newer build than {this_build:?}",
                update.version
            );
            return false;
        }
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

/// The build a release says it is: "build" in latest.json.
fn feed_build(release: &serde_json::Value) -> Option<u64> {
    let build = &release["build"];
    build
        .as_u64()
        .or_else(|| build.as_str().and_then(|text| text.trim().parse().ok()))
}

/// The plugin installs a newer version. The build must be newer as well, so that an
/// old build can't pass for a new one. A release that doesn't say its build is
/// older than every copy that checks it.
fn is_newer_build(release: &serde_json::Value, this_build: Option<u64>) -> bool {
    feed_build(release).is_some_and(|build| build > this_build.unwrap_or(0))
}

/// "1.0.2 (12)" for a release.
fn release_label(update: &Update) -> String {
    crate::version::label(&update.version, feed_build(&update.raw_json))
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

/// Installs the latest release and starts it, for a click. Does nothing if that's
/// already under way, or if Auto-update is off.
pub fn install(app: &AppHandle) {
    if !auto_update_is_on(app) || !begin(app, UpdateStage::Installing) {
        return;
    }
    notices::clear(app, NoticeSource::Update);

    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let result = match unless_turned_off(&app, find(&app)).await {
            Some(Ok(Some(update))) => match unless_turned_off(&app, download(&update)).await {
                Some(Ok(bytes)) => replace_and_restart(&app, &update, bytes, Start::ByClick).await,
                Some(Err(e)) => Err(e),
                None => Ok(()),
            },
            Some(Err(e)) => Err(e),
            Some(Ok(None)) | None => Ok(()),
        };
        // Only still here if there is nothing to install any more, or it failed.
        if result.is_ok() {
            change(&app, |status| *status = UpdateStatus::default());
        }
        if let Err(e) = result {
            warn!("Could not update: {e}");
            // Still there for another click.
            change(&app, |status| status.stage = UpdateStage::ByHand);
            notices::raise(
                &app,
                Notice::new(NoticeCode::UpdateFailed, NoticeSource::Update)
                    .with_detail(e.to_string()),
            );
        }
    });
}

/// Who started an update.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Start {
    ByItself,
    ByClick,
}

async fn download(update: &Update) -> tauri_plugin_updater::Result<Vec<u8>> {
    let too_big = Notify::new();
    let mut size = 0;
    let download = update.download(
        |chunk, _| {
            size += chunk;
            if size > MAX_DOWNLOAD {
                too_big.notify_one();
            }
        },
        || {},
    );
    let bytes = in_time(DOWNLOAD_TIMEOUT, unless_too_big(&too_big, download)).await?;
    // Already here, so that a wrong download fails before it waits for anything.
    verified(update, bytes).await
}

/// Returns what it was given, once macOS has confirmed it.
async fn verified(update: &Update, bytes: Vec<u8>) -> tauri_plugin_updater::Result<Vec<u8>> {
    #[cfg(target_os = "macos")]
    let bytes = {
        let version = update.version.clone();
        let build = feed_build(&update.raw_json)
            .ok_or_else(|| std::io::Error::other("the update doesn't say its build"))?;
        tauri::async_runtime::spawn_blocking(move || {
            verify(&bytes, &version, build).map(|()| bytes)
        })
        .await
        .map_err(std::io::Error::other)??
    };
    #[cfg(not(target_os = "macos"))]
    let _ = update;
    Ok(bytes)
}

/// Drops `download` as soon as it says that it got too much.
async fn unless_too_big<T>(
    too_big: &Notify,
    download: impl std::future::Future<Output = tauri_plugin_updater::Result<T>>,
) -> tauri_plugin_updater::Result<T> {
    tokio::select! {
        biased;
        () = too_big.notified() => {
            Err(std::io::Error::other("the update is bigger than Parrot can be").into())
        }
        result = download => result,
    }
}

/// A restart would lose what is being said. One that nobody clicked for also waits
/// until no window is in use.
fn may_restart(app: &AppHandle, start: Start) -> bool {
    match start {
        Start::ByItself => is_unattended(app),
        Start::ByClick => !tray::dictation_in_progress(app),
    }
}

/// Returns `false` if Auto-update was turned off meanwhile.
async fn wait_for_restart(app: &AppHandle, start: Start) -> bool {
    loop {
        if !auto_update_is_on(app) {
            return false;
        }
        if may_restart(app, start) {
            return true;
        }
        tokio::time::sleep(WAIT_STEP).await;
    }
}

/// What macOS must confirm about an update: it's Parrot, from its developer, and
/// Apple has checked it.
#[cfg(target_os = "macos")]
const REQUIREMENT: &str = "=identifier \"co.superdone.parrot\" and anchor apple generic \
    and certificate leaf[subject.OU] = \"6HY86HTCHT\" and notarized";

/// The updater's own signature covers the archive, but not which version it is:
/// the feed only says so. Without this, whoever can change the feed could pass off
/// an old Parrot as a new one. The app is unpacked aside, so a wrong one never
/// touches the installed copy.
#[cfg(target_os = "macos")]
fn verify(archive: &[u8], version: &str, build: u64) -> std::io::Result<()> {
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
    // A link would have something else checked than what is installed.
    if !app.file_type()?.is_dir() {
        return Err(std::io::Error::other("the update isn't an app"));
    }
    verify_app(&app.path(), version, build, REQUIREMENT)
}

#[cfg(target_os = "macos")]
fn verify_app(app: &Path, version: &str, build: u64, requirement: &str) -> std::io::Result<()> {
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
    let read = |key: &str| crate::version::plist_value(app, key);
    let found = format!(
        "{} ({})",
        read("CFBundleShortVersionString")?,
        read("CFBundleVersion")?
    );
    let promised = crate::version::label(version, Some(build));
    if found != promised {
        return Err(std::io::Error::other(format!(
            "the update is Parrot {found}, not {promised}"
        )));
    }
    Ok(())
}

/// Only returns if it fails, or if Auto-update was turned off before it could go in.
async fn replace_and_restart(
    app: &AppHandle,
    update: &Update,
    mut bytes: Vec<u8>,
    start: Start,
) -> tauri_plugin_updater::Result<()> {
    loop {
        if !wait_for_restart(app, start).await {
            return Ok(());
        }
        // Once more, because the wait may have been long.
        bytes = verified(update, bytes).await?;
        // That takes a moment, in which a dictation could start.
        if may_restart(app, start) && auto_update_is_on(app) {
            break;
        }
    }
    // Someone may have put a newer one there meanwhile.
    let installed = crate::version::installed_build(app);
    if !is_newer_build(&update.raw_json, installed) {
        info!("Parrot {installed:?} is already on the disk");
        return Ok(());
    }
    update.install(bytes)?;
    // The new one is in place, so only a dictation can still hold it up.
    while tray::dictation_in_progress(app) {
        tokio::time::sleep(WAIT_STEP).await;
    }
    info!("Updated to {}, restarting", update.version);
    std::env::set_var(UPDATED_TO, &update.version);
    // One that nobody clicked for opens without a window: somebody may be typing in
    // another app by now.
    if start == Start::ByClick && main_window_is_open(app) {
        std::env::remove_var(UPDATED_HIDDEN);
    } else {
        std::env::set_var(UPDATED_HIDDEN, "1");
    }
    #[cfg(target_os = "macos")]
    if let Err(e) = quit_and_reopen(app) {
        warn!("Could not leave the restart to macOS: {e}");
    }
    app.restart()
}

/// Only returns if it fails.
#[cfg(target_os = "macos")]
fn quit_and_reopen(app: &AppHandle) -> std::io::Result<()> {
    let binary = std::env::current_exe()?;
    let bundle =
        bundle_of(&binary).ok_or_else(|| std::io::Error::other("Parrot isn't in an app"))?;
    let env: Vec<String> = [UPDATED_TO, UPDATED_HIDDEN]
        .iter()
        .filter_map(|name| Some(format!("{name}={}", std::env::var(name).ok()?)))
        .collect();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    crate::reopen::after_quitting(bundle, &env, &args)?;
    app.exit(0);
    loop {
        std::thread::sleep(Duration::MAX);
    }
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

    const IDENTIFIER: &str = "co.superdone.parrot";

    /// An app signed without a developer, as anyone can make one.
    #[cfg(target_os = "macos")]
    fn signed_app(folder: &Path, version: &str, identifier: &str) -> std::path::PathBuf {
        let app = folder.join("Parrot.app");
        let contents = app.join("Contents");
        std::fs::create_dir_all(contents.join("MacOS")).unwrap();
        std::fs::copy("/usr/bin/true", contents.join("MacOS/Parrot")).unwrap();
        std::fs::write(
            contents.join("Info.plist"),
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>
                <key>CFBundleExecutable</key><string>Parrot</string>
                <key>CFBundleIdentifier</key><string>{identifier}</string>
                <key>CFBundlePackageType</key><string>APPL</string>
                <key>CFBundleShortVersionString</key><string>{version}</string>
                <key>CFBundleVersion</key><string>7</string>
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
        let app = signed_app(folder.path(), "0.1.9", IDENTIFIER);
        let parrot = "=identifier \"co.superdone.parrot\"";

        verify_app(&app, "0.1.9", 7, parrot).unwrap();
        let old = verify_app(&app, "0.3.0", 7, parrot)
            .unwrap_err()
            .to_string();
        assert!(old.contains("is Parrot 0.1.9 (7), not 0.3.0 (7)"), "{old}");
        let older = verify_app(&app, "0.1.9", 8, parrot)
            .unwrap_err()
            .to_string();
        assert!(
            older.contains("is Parrot 0.1.9 (7), not 0.1.9 (8)"),
            "{older}"
        );

        std::fs::write(app.join("Contents/Info.plist"), "changed").unwrap();
        assert!(verify_app(&app, "0.1.9", 7, parrot).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn takes_an_update_only_under_its_own_identifier() {
        // The test apps have no developer, so only the part about the identifier.
        let (name, developer) = REQUIREMENT.split_once(" and ").unwrap();
        assert!(developer.starts_with("anchor apple generic"), "{developer}");
        for (identifier, good) in [
            (IDENTIFIER, true),
            ("co.superdone.say", false),
            ("co.superdone.parrot2", false),
        ] {
            let folder = tempfile::tempdir().unwrap();
            let app = signed_app(folder.path(), "0.4.0", identifier);
            assert_eq!(verify_app(&app, "0.4.0", 7, name).is_ok(), good);
            assert!(verify_app(&app, "0.4.0", 7, REQUIREMENT).is_err());
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn takes_an_update_only_from_its_developer() {
        let folder = tempfile::tempdir().unwrap();
        signed_app(folder.path(), "0.3.0", IDENTIFIER);
        let archive = std::process::Command::new("/usr/bin/tar")
            .args(["-czf", "-", "-C"])
            .arg(folder.path())
            .arg("Parrot.app")
            .output()
            .unwrap()
            .stdout;

        let stranger = verify(&archive, "0.3.0", 7).unwrap_err().to_string();
        assert!(
            stranger.contains("isn't from Parrot's developer"),
            "{stranger}"
        );
        assert!(verify(b"not an archive", "0.3.0", 7).is_err());
    }

    /// An archive with these files, or with links where there is a target.
    #[cfg(target_os = "macos")]
    fn archive_of(entries: &[(&str, Option<&str>)]) -> Vec<u8> {
        let mut archive = Vec::new();
        for (name, target) in entries {
            let mut header = [0u8; 512];
            let mut put = |at: usize, text: &str| {
                header[at..at + text.len()].copy_from_slice(text.as_bytes());
            };
            put(0, name);
            put(100, "0000755");
            put(108, "0000000");
            put(116, "0000000");
            put(124, "00000000000");
            put(136, "00000000000");
            put(148, "        ");
            put(156, if target.is_some() { "2" } else { "0" });
            put(157, target.unwrap_or_default());
            put(257, "ustar\x0000");
            let sum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();
            header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
            archive.extend_from_slice(&header);
        }
        archive.extend_from_slice(&[0; 1024]);
        archive
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn takes_nothing_but_a_single_app_from_the_archive() {
        let refused = |entries: &[(&str, Option<&str>)]| {
            verify(&archive_of(entries), "0.3.0", 7)
                .unwrap_err()
                .to_string()
        };
        let app = ("Parrot.app/Contents/Info.plist", None);
        assert!(refused(&[app]).contains("isn't from Parrot's developer"));
        assert!(refused(&[app, ("More.app/file", None)]).contains("isn't a single app"));
        assert!(refused(&[]).contains("isn't a single app"));
        assert!(refused(&[("Parrot.app", Some("/Applications"))]).contains("isn't an app"));
        assert!(refused(&[("Parrot.app", None)]).contains("isn't an app"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn unpacks_nothing_outside_its_own_folder() {
        let outside = tempfile::tempdir().unwrap();
        let target = outside.path().to_str().unwrap();
        // The folder it unpacks into is next to this one.
        let neighbor = outside.path().file_name().unwrap().to_str().unwrap();
        let entries = [
            vec![(format!("../{neighbor}/file"), None)],
            vec![(format!("{target}/file"), None)],
            vec![
                ("Parrot.app".to_string(), Some(target)),
                ("Parrot.app/file".to_string(), None),
            ],
        ];
        for entries in entries {
            let entries: Vec<_> = entries.iter().map(|(n, t)| (n.as_str(), *t)).collect();
            assert!(verify(&archive_of(&entries), "0.3.0", 7).is_err());
            let found = std::fs::read_dir(outside.path()).unwrap().count();
            assert_eq!(found, 0, "{entries:?}");
        }
    }

    #[test]
    fn whatever_the_feed_says_is_either_understood_or_passed_over() {
        let mut random = crate::random_test_data::Random::new();
        for _ in 0..2000 {
            let release = serde_json::json!({ "minimum_system_version": random.text(12) });
            fits_this_system(&release, "14.0");
            let feed = random.damage(br#"{"minimum_system_version":"14.0","version":"0.5.0"}"#);
            if let Ok(feed) = serde_json::from_slice(&feed) {
                fits_this_system(&feed, &random.text(8));
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_damaged_archive_is_never_taken() {
        let mut random = crate::random_test_data::Random::new();
        let good = archive_of(&[("Parrot.app/Contents/Info.plist", None)]);
        for _ in 0..20 {
            assert!(
                verify(&random.damage(&good), "0.3.0", 7).is_err(),
                "{random:?}"
            );
        }
    }

    /// Run before a release: PARROT_ARCHIVE=Parrot.app.tar.gz PARROT_VERSION=0.3.0 PARROT_BUILD=21
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "needs a notarized build"]
    fn takes_the_release() {
        let archive = std::fs::read(std::env::var("PARROT_ARCHIVE").unwrap()).unwrap();
        let version = std::env::var("PARROT_VERSION").unwrap();
        let build = std::env::var("PARROT_BUILD").unwrap().parse().unwrap();
        verify(&archive, &version, build).unwrap();
        assert!(verify(&archive, "99.0.0", build).is_err());
        assert!(verify(&archive, &version, build + 1).is_err());
    }

    #[test]
    fn takes_only_a_newer_build() {
        let release = |build| serde_json::json!({ "build": build });
        assert!(is_newer_build(&release(serde_json::json!(22)), Some(21)));
        assert!(is_newer_build(&release(serde_json::json!("22")), Some(21)));
        assert!(!is_newer_build(&release(serde_json::json!(21)), Some(21)));
        assert!(!is_newer_build(&release(serde_json::json!(20)), Some(21)));
        assert!(!is_newer_build(&release(serde_json::json!("x")), Some(21)));
        // A copy whose build was its version, "1.0.0", takes any numbered build.
        assert!(is_newer_build(&release(serde_json::json!(21)), None));
        // A feed that doesn't say its build is never newer.
        assert!(!is_newer_build(&serde_json::json!({}), Some(21)));
        assert!(!is_newer_build(&serde_json::json!({}), None));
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
        assert!(is_due(None, now));
        assert!(!is_due(Some(now - CHECK_EVERY / 2), now));
        assert!(is_due(Some(now - CHECK_EVERY), now));
        // The clock was set back.
        assert!(is_due(Some(now + CHECK_EVERY), now));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn knows_a_disk_that_can_only_be_read() {
        // macOS itself is on one.
        assert!(is_on_a_read_only_disk(Path::new("/System")));
        let folder = tempfile::tempdir().unwrap();
        assert!(!is_on_a_read_only_disk(folder.path()));
        assert!(!is_on_a_read_only_disk(&folder.path().join("missing")));
    }

    #[test]
    fn text_lost_with_its_window_holds_no_update_back() {
        set_unsaved_input(true);
        assert!(UNSAVED_INPUT.load(Ordering::SeqCst));
        main_window_is_new();
        assert!(!UNSAVED_INPUT.load(Ordering::SeqCst));
    }

    #[test]
    fn a_window_is_free_once_nobody_touches_it() {
        use std::time::Instant;
        let just_now = Duration::from_secs(1);
        let left = |ago: Duration| Instant::now().checked_sub(ago);
        // It has the keyboard, so what counts is the Mac.
        assert!(idle::since_touched(None, just_now) < UNTOUCHED);
        assert!(idle::since_touched(None, UNTOUCHED) >= UNTOUCHED);
        // Somebody works in another app, and the window just stands there.
        assert!(idle::since_touched(left(just_now), just_now) < UNTOUCHED);
        if let Some(left) = left(UNTOUCHED) {
            assert!(idle::since_touched(Some(left), just_now) >= UNTOUCHED);
        }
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
        // Not even when asked: it would restart again and again.
        tries.start_over();
        assert!(!tries.allow("1.0.1"));
        assert!(tries.allow("1.0.2"));
        assert!(!tries.allow("1.0.1"));
    }

    #[test]
    fn tries_again_when_asked() {
        let mut tries = Tries::after_start(None);
        assert!(tries.allow("1.0.1"));
        tries.failed = MAX_TRIES;
        assert!(!tries.allow("1.0.1"));
        tries.start_over();
        assert!(tries.allow("1.0.1"));
    }

    #[test]
    fn stops_waiting_for_a_silent_network() {
        let silent = std::future::pending::<tauri_plugin_updater::Result<()>>();
        let result = tauri::async_runtime::block_on(async {
            in_time(Duration::from_millis(10), silent).await
        });
        assert!(result.is_err());
    }

    #[test]
    fn drops_a_download_that_is_too_big() {
        let too_big = Notify::new();
        let endless = async {
            too_big.notify_one();
            std::future::pending::<tauri_plugin_updater::Result<()>>().await
        };
        let run = |work| tauri::async_runtime::block_on(work);
        assert!(run(unless_too_big(&too_big, endless)).is_err());
        let quiet = Notify::new();
        let small = unless_too_big(&quiet, std::future::ready(Ok(1)));
        assert_eq!(tauri::async_runtime::block_on(small).unwrap(), 1);
    }

    #[test]
    fn offers_a_click_only_when_it_is_needed() {
        let status = |stage| UpdateStatus {
            version: Some("1.0.1".into()),
            stage,
        };
        use UpdateStage::*;
        for stage in [Idle, Checking, Installing, Failed, NeedsMove] {
            assert_eq!(status(stage).offered(true), None, "{stage:?}");
            assert_eq!(status(stage).offered(false), None, "{stage:?}");
        }
        assert_eq!(status(ByHand).offered(true), Some("1.0.1"));
        // Turned off means that Parrot leaves updates alone.
        assert_eq!(status(ByHand).offered(false), None);
    }

    #[test]
    fn drops_the_work_once_it_is_turned_off() {
        let run = |stop: bool| {
            let dropped = std::sync::Arc::new(());
            let held = dropped.clone();
            let off = async move {
                if !stop {
                    std::future::pending::<()>().await;
                }
            };
            let work = async move {
                let _held = held;
                if stop {
                    std::future::pending::<()>().await;
                }
                1
            };
            let result = tauri::async_runtime::block_on(unless(off, work));
            assert_eq!(std::sync::Arc::strong_count(&dropped), 1);
            result
        };
        assert_eq!(run(true), None);
        assert_eq!(run(false), Some(1));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn finds_its_own_bundle() {
        let bundle = |path: &str| bundle_of(Path::new(path)).map(Path::to_path_buf);
        assert_eq!(
            bundle("/Applications/Parrot.app/Contents/MacOS/Parrot"),
            Some("/Applications/Parrot.app".into())
        );
        assert_eq!(bundle("/Users/me/say/target/release/handy"), None);
    }
}
