//! Keeps Parrot up to date. It asks GitHub for the latest release now and then,
//! the window and the tray offer a newer one, and installing it takes one
//! click. `scripts/release.sh` publishes the feed this reads.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use log::{debug, info, warn};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_updater::UpdaterExt;
use tauri_specta::Event;

use crate::notices::{self, Notice, NoticeCode, NoticeSource};
use crate::{settings, tray};

/// Leaves the start to loading the model and the shortcuts.
const FIRST_CHECK: Duration = Duration::from_secs(10);
const CHECK_EVERY: Duration = Duration::from_secs(4 * 60 * 60);

/// The release to offer, if there is one, and whether it's being installed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type, Event)]
pub struct UpdateStatus {
    pub version: Option<String>,
    pub installing: bool,
}

#[derive(Default)]
pub struct UpdateState(Mutex<UpdateStatus>);

impl UpdateState {
    fn lock(&self) -> MutexGuard<'_, UpdateStatus> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The version to offer, or `None` while there is none or it's on its way.
pub fn offered(app: &AppHandle) -> Option<String> {
    let status = app.try_state::<UpdateState>()?.lock().clone();
    status.version.filter(|_| !status.installing)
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

/// Looks for updates for as long as Parrot runs. Never in a debug build, which an
/// update would replace.
pub fn watch(app: &AppHandle) {
    if cfg!(debug_assertions) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        loop {
            if settings::update_checks_effectively_enabled(&settings::get_settings(&app)) {
                // Being offline is no news, the next check is soon enough.
                if let Err(e) = check(&app).await {
                    debug!("Could not check for an update: {e}");
                }
            }
            tokio::time::sleep(CHECK_EVERY).await;
        }
    });
}

async fn check(app: &AppHandle) -> tauri_plugin_updater::Result<()> {
    let found = app.updater()?.check().await?.map(|update| update.version);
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
        match download_and_replace(&app).await {
            Ok(true) => {
                info!("Updated, restarting");
                app.restart();
            }
            Ok(false) => {
                change(&app, |status| *status = UpdateStatus::default());
            }
            Err(e) => {
                warn!("Could not update: {e}");
                change(&app, |status| status.installing = false);
                notices::raise(
                    &app,
                    Notice::new(NoticeCode::UpdateFailed, NoticeSource::Update)
                        .with_detail(e.to_string()),
                );
            }
        }
    });
}

/// `false` if there turned out to be nothing newer.
async fn download_and_replace(app: &AppHandle) -> tauri_plugin_updater::Result<bool> {
    let Some(update) = app.updater()?.check().await? else {
        return Ok(false);
    };
    let bytes = update.download(|_, _| {}, || {}).await?;
    // The restart would lose what is being said.
    while tray::dictation_in_progress(app) {
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    update.install(bytes)?;
    Ok(true)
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
