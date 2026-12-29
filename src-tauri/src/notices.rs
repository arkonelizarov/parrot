//! Notices: how Handy reports a failure that happens in the background.
//! [`raise`] is the one way to do it; see "Error notices" in `AGENTS.md` for
//! how to add one.
//!
//! A dictation notice replaces the overlay, so a failure site calls [`raise`]
//! instead of hiding it. If another session owns the overlay by then, call
//! [`raise_without_overlay`].

use crate::overlay;
use crate::tray;
use crate::tray_i18n::TrayStrings;
use log::warn;
use serde::{Deserialize, Serialize};
use specta::Type;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use tauri::{AppHandle, Manager, Runtime, State};
use tauri_specta::Event;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum NoticeLevel {
    /// Nothing came out, or Handy can't do its job.
    Error,
    /// The user got a result, but not the one they set up.
    Warning,
}

/// Each source has one slot in the store. Only dictation notices use the
/// overlay: a file job finishes while the user is doing something else, and
/// `Model` and `Update` are things the user asked for in the window or the tray.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum NoticeSource {
    Dictation,
    Model,
    Update,
    /// The settings were lost.
    Settings,
    /// The settings can't be written.
    Saving,
    /// The user's words were lost.
    Dictionary,
    /// The history was lost, or can't be opened.
    History,
    /// A dictation didn't get into the history.
    HistoryEntry,
    /// Something couldn't be deleted from the history when its time was up.
    HistoryCleanup,
    /// The Keychain didn't take over an older key.
    AiKey,
    /// Parrot runs from where it can't stay.
    Place,
}

/// The frontend maps each code to its text in `src/lib/notices.ts`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum NoticeCode {
    TranscriptionFailed,
    PasteFailed,
    PasteBlockedElevated,
    NoMicrophone,
    MicrophoneSilent,
    MicPermissionDenied,
    RecordingFailed,
    ModelLoadFailed,
    NoModelSelected,
    PostProcessFailed,
    AiKeyRejected,
    AiOffline,
    UpdateFailed,
    SettingsReset,
    SettingsNotSaved,
    DictionaryReset,
    HistoryReset,
    HistoryUnavailable,
    HistoryNotSaved,
    HistoryNotDeleted,
    AiKeyNotInKeychain,
    MoveToApplications,
}

impl NoticeCode {
    fn level(self) -> NoticeLevel {
        match self {
            Self::TranscriptionFailed
            | Self::PasteFailed
            | Self::PasteBlockedElevated
            | Self::NoMicrophone
            | Self::MicrophoneSilent
            | Self::MicPermissionDenied
            | Self::RecordingFailed
            | Self::ModelLoadFailed
            | Self::NoModelSelected
            | Self::UpdateFailed
            | Self::SettingsNotSaved
            | Self::HistoryUnavailable
            | Self::HistoryNotDeleted => NoticeLevel::Error,
            Self::PostProcessFailed
            | Self::AiKeyRejected
            | Self::AiOffline
            | Self::SettingsReset
            | Self::DictionaryReset
            | Self::HistoryReset
            | Self::HistoryNotSaved
            | Self::AiKeyNotInKeychain
            | Self::MoveToApplications => NoticeLevel::Warning,
        }
    }

    /// The same `errors.*Title` string the frontend shows (see `build.rs`).
    pub fn tray_title(self, strings: &TrayStrings) -> &str {
        match self {
            Self::TranscriptionFailed => &strings.transcription_failed_title,
            Self::PasteFailed => &strings.paste_failed_title,
            Self::PasteBlockedElevated => &strings.paste_blocked_elevated_title,
            Self::NoMicrophone => &strings.no_input_device_title,
            Self::MicrophoneSilent => &strings.microphone_silent_title,
            Self::MicPermissionDenied => &strings.mic_permission_denied_title,
            Self::RecordingFailed => &strings.recording_failed_title,
            Self::ModelLoadFailed => &strings.model_load_failed_title,
            Self::NoModelSelected => &strings.no_model_selected_title,
            Self::PostProcessFailed => &strings.post_process_failed_title,
            Self::AiKeyRejected => &strings.ai_key_rejected_title,
            Self::AiOffline => &strings.ai_offline_title,
            Self::UpdateFailed => &strings.update_failed_title,
            Self::SettingsReset => &strings.settings_reset_title,
            Self::SettingsNotSaved => &strings.settings_not_saved_title,
            Self::DictionaryReset => &strings.dictionary_reset_title,
            Self::HistoryReset => &strings.history_reset_title,
            Self::HistoryUnavailable => &strings.history_unavailable_title,
            Self::HistoryNotSaved => &strings.history_not_saved_title,
            Self::HistoryNotDeleted => &strings.history_not_deleted_title,
            Self::AiKeyNotInKeychain => &strings.ai_key_not_in_keychain_title,
            Self::MoveToApplications => &strings.move_to_applications_title,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Notice {
    pub code: NoticeCode,
    pub level: NoticeLevel,
    pub source: NoticeSource,
    /// What only Rust knows, such as a model name or a raw error.
    pub detail: Option<String>,
}

impl Notice {
    pub fn new(code: NoticeCode, source: NoticeSource) -> Self {
        Self {
            code,
            level: code.level(),
            source,
            detail: None,
        }
    }

    pub fn with_detail(mut self, detail: impl Into<Option<String>>) -> Self {
        self.detail = detail.into();
        self
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct NoticesChanged {
    /// Every active notice, newest first.
    pub notices: Vec<Notice>,
    /// `None` when a notice was cleared.
    pub raised: Option<Notice>,
}

/// The active notices, newest first.
#[derive(Default)]
pub struct NoticeStore {
    active: Mutex<Vec<Notice>>,
    events_ready: AtomicBool,
}

impl NoticeStore {
    fn lock(&self) -> MutexGuard<'_, Vec<Notice>> {
        self.active.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn insert(active: &mut Vec<Notice>, notice: Notice) {
    remove(active, notice.source, None);
    active.insert(0, notice);
}

/// Removes the source's notice, if it has `code` when one is given. Returns
/// whether one was removed.
fn remove(active: &mut Vec<Notice>, source: NoticeSource, code: Option<NoticeCode>) -> bool {
    let before = active.len();
    active.retain(|notice| notice.source != source || code.is_some_and(|code| notice.code != code));
    active.len() != before
}

/// The notice the tray shows: the newest at the highest level.
fn headline(active: &[Notice]) -> Option<&Notice> {
    active
        .iter()
        .find(|notice| notice.level == NoticeLevel::Error)
        .or(active.first())
}

/// Call once the events are mounted. tauri-specta panics on one that is sent before.
pub fn events_are_ready<R: Runtime>(app: &AppHandle<R>) {
    app.state::<NoticeStore>()
        .events_ready
        .store(true, Ordering::Release);
}

/// Sent under the store's lock, so the last event always matches the store. Before
/// the events are ready there is no window either, and a new one asks for the notices.
fn publish<R: Runtime>(app: &AppHandle<R>, active: &[Notice], raised: Option<Notice>) {
    if !app
        .state::<NoticeStore>()
        .events_ready
        .load(Ordering::Acquire)
    {
        return;
    }
    let event = NoticesChanged {
        notices: active.to_vec(),
        raised,
    };
    if let Err(e) = event.emit(app) {
        warn!("Failed to emit notices-changed: {e}");
    }
}

/// Replaces the source's previous notice. A dictation notice also replaces the
/// overlay.
pub fn raise(app: &AppHandle, notice: Notice) {
    if notice.source == NoticeSource::Dictation {
        overlay::show_overlay_notice(app, &notice);
    }
    raise_without_overlay(app, notice);
}

/// [`raise`] for a failure that isn't the session on the overlay, such as a
/// late paste from an earlier one.
pub fn raise_without_overlay(app: &AppHandle, notice: Notice) {
    add(app, notice);
    tray::refresh_tray_icon(app);
}

fn add<R: Runtime>(app: &AppHandle<R>, notice: Notice) {
    let store = app.state::<NoticeStore>();
    let mut active = store.lock();
    insert(&mut active, notice.clone());
    publish(app, &active, Some(notice));
}

/// Call when `source` next succeeds, before raising anything about that run.
pub fn clear(app: &AppHandle, source: NoticeSource) {
    clear_matching(app, source, None);
}

/// Clears the source's notice, but only if it has `code` when one is given.
pub fn clear_matching(app: &AppHandle, source: NoticeSource, code: Option<NoticeCode>) {
    let cleared = {
        let store = app.state::<NoticeStore>();
        let mut active = store.lock();
        let cleared = remove(&mut active, source, code);
        if cleared {
            publish(app, &active, None);
        }
        cleared
    };
    if cleared {
        tray::refresh_tray_icon(app);
    }
}

pub fn tray_headline(app: &AppHandle) -> Option<Notice> {
    let store = app.state::<NoticeStore>();
    let active = store.lock();
    headline(&active).cloned()
}

#[tauri::command]
#[specta::specta]
pub fn get_active_notices(store: State<'_, NoticeStore>) -> Vec<Notice> {
    store.lock().clone()
}

/// The user is done with a notice. Matching the code leaves alone a newer
/// notice that replaced it after the user's view was drawn.
#[tauri::command]
#[specta::specta]
pub fn dismiss_notice(app: AppHandle, source: NoticeSource, code: NoticeCode) {
    clear_matching(&app, source, Some(code));
}

/// Hides the overlay notice; it stays active in the tray and footer.
#[tauri::command]
#[specta::specta]
pub fn dismiss_overlay_notice(app: AppHandle) {
    overlay::dismiss_overlay_notice(&app);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dictation(code: NoticeCode) -> Notice {
        Notice::new(code, NoticeSource::Dictation)
    }

    fn update(code: NoticeCode) -> Notice {
        Notice::new(code, NoticeSource::Update)
    }

    #[test]
    fn each_source_keeps_only_its_newest_notice_newest_first() {
        let mut active = Vec::new();
        insert(&mut active, dictation(NoticeCode::PasteFailed));
        insert(&mut active, update(NoticeCode::UpdateFailed));
        insert(&mut active, dictation(NoticeCode::PostProcessFailed));

        assert_eq!(
            active,
            vec![
                dictation(NoticeCode::PostProcessFailed),
                update(NoticeCode::UpdateFailed),
            ]
        );
    }

    /// The settings are read, and may fail to be written, before `setup` runs.
    #[test]
    fn a_notice_raised_before_the_events_are_ready_is_kept() {
        let app = tauri::test::mock_app();
        app.manage(NoticeStore::default());
        let not_saved = Notice::new(NoticeCode::SettingsNotSaved, NoticeSource::Saving);
        add(app.handle(), not_saved.clone());
        assert_eq!(
            *app.state::<NoticeStore>().lock(),
            std::slice::from_ref(&not_saved)
        );

        tauri_specta::Builder::<tauri::test::MockRuntime>::new()
            .events(tauri_specta::collect_events![NoticesChanged])
            .mount_events(&app);
        events_are_ready(app.handle());
        let (sent, received) = std::sync::mpsc::channel();
        NoticesChanged::listen(app.handle(), move |event| {
            sent.send(event.payload).unwrap();
        });
        add(app.handle(), not_saved.clone());
        assert_eq!(received.try_recv().unwrap().raised, Some(not_saved));
    }

    #[test]
    fn no_model_selected_is_an_error() {
        assert_eq!(NoticeCode::NoModelSelected.level(), NoticeLevel::Error);
    }

    #[test]
    fn clearing_removes_only_that_source() {
        let mut active = vec![update(NoticeCode::UpdateFailed)];

        assert!(!remove(&mut active, NoticeSource::Dictation, None));
        assert!(remove(&mut active, NoticeSource::Update, None));
        assert!(active.is_empty());
    }

    #[test]
    fn dismissing_spares_a_newer_notice_from_the_same_source() {
        let mut active = vec![dictation(NoticeCode::PasteFailed)];

        let stale = Some(NoticeCode::PostProcessFailed);
        assert!(!remove(&mut active, NoticeSource::Dictation, stale));
        assert_eq!(active, vec![dictation(NoticeCode::PasteFailed)]);

        let shown = Some(NoticeCode::PasteFailed);
        assert!(remove(&mut active, NoticeSource::Dictation, shown));
        assert!(active.is_empty());
    }

    #[test]
    fn headline_prefers_an_older_error_to_a_newer_warning() {
        let mut active = Vec::new();
        assert_eq!(headline(&active), None);

        insert(&mut active, update(NoticeCode::UpdateFailed));
        insert(&mut active, dictation(NoticeCode::PostProcessFailed));
        assert_eq!(headline(&active), Some(&update(NoticeCode::UpdateFailed)));
    }
}
