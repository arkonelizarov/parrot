//! The window under the menu bar icon on macOS: the last dictations, and the
//! same three switches at the bottom as in every Superdone app. It is drawn in
//! `swift/menu_window.swift`; this side tells it what to show and does what its
//! buttons ask for. Other systems have the menu in `tray.rs`.

use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use log::error;
use serde::Serialize;
use tauri::tray::{MouseButtonState, TrayIcon, TrayIconEvent};
use tauri::{AppHandle, Manager};

use crate::autostart::{self, Refusal};
use crate::managers::history::HistoryManager;
use crate::settings::{self, AppSettings, ShortcutActivation};
use crate::tray_i18n::TrayStrings;
use crate::updates::UpdateStage;
use crate::{clipboard, shortcut, tray, updates};

// All of these must be called on the main thread.
unsafe extern "C" {
    fn parrot_menu_start(callback: extern "C" fn(*const c_char) -> bool);
    fn parrot_menu_attach(button: *mut c_void);
    fn parrot_menu_show_state(json: *const c_char) -> bool;
    fn parrot_menu_toggle();
    fn parrot_menu_highlight();
    fn parrot_menu_close();
}

static APP: OnceLock<AppHandle> = OnceLock::new();
static OPEN: AtomicBool = AtomicBool::new(false);
/// Until the window is opened again.
static LAUNCH_REFUSED: Mutex<Option<Refusal>> = Mutex::new(None);

fn lock(refused: &Mutex<Option<Refusal>>) -> MutexGuard<'_, Option<Refusal>> {
    refused.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the window shows, as `MenuState` in the Swift file reads it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MenuState<'a> {
    title: &'a str,
    hint: String,
    busy: bool,
    notices: Vec<String>,
    update: Option<String>,
    recent: Vec<Recent<'a>>,
    auto_launch: bool,
    /// What came of the last click on Auto-launch, if macOS refused.
    launch_note: Option<&'a str>,
    auto_update: bool,
    strings: serde_json::Value,
}

#[derive(Serialize)]
struct Recent<'a> {
    id: i64,
    line: &'a str,
}

/// What the window depends on besides the rest of the tray.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inputs {
    pub recording: bool,
    ready: bool,
    shortcut: String,
    activation: ShortcutActivation,
    update: updates::UpdateStatus,
    auto_launch: bool,
    launch_refused: Option<Refusal>,
    auto_update: bool,
    version: String,
}

impl Inputs {
    pub fn new(app: &AppHandle, settings: &AppSettings, recording: bool) -> Self {
        Self {
            recording,
            ready: settings.onboarding_completed,
            shortcut: settings
                .bindings
                .get("transcribe")
                .map(|binding| binding.current_binding.clone())
                .unwrap_or_default(),
            activation: settings.shortcut_activation,
            update: updates::status(app),
            auto_launch: autostart::was_on(),
            launch_refused: *lock(&LAUNCH_REFUSED),
            auto_update: settings.auto_update,
            version: app.package_info().version.to_string(),
        }
    }
}

/// Connects the window to the icon. Call again whenever the icon was hidden: macOS
/// makes a new one.
pub fn attach(app: &AppHandle, tray: &TrayIcon) {
    let _ = APP.set(app.clone());
    let attached = tray.with_inner_tray_icon(|tray| {
        let Some(button) = objc2::MainThreadMarker::new()
            .and_then(|mtm| tray.ns_status_item().and_then(|item| item.button(mtm)))
        else {
            return;
        };
        // SAFETY: on the main thread, and the button outlives the calls.
        unsafe {
            parrot_menu_start(on_action);
            parrot_menu_attach(objc2::rc::Retained::as_ptr(&button) as *mut c_void);
        }
    });
    if let Err(e) = attached {
        error!("Failed to connect the menu bar window: {e}");
    }
}

/// Opens the window when the mouse goes down, as menus do.
pub fn on_tray_event(app: &AppHandle, event: &TrayIconEvent) {
    let TrayIconEvent::Click { button_state, .. } = event else {
        return;
    };
    let pressed = *button_state == MouseButtonState::Down;
    let done = app.run_on_main_thread(move || {
        // SAFETY: on the main thread.
        unsafe {
            if pressed {
                parrot_menu_toggle();
            } else {
                parrot_menu_highlight();
            }
        }
    });
    if let Err(e) = done {
        error!("Failed to open the menu bar window: {e}");
    }
}

pub fn is_open() -> bool {
    OPEN.load(Ordering::SeqCst)
}

/// Gives the keyboard back to the app in front, and waits for that.
pub fn close_before_paste(app: &AppHandle) {
    if !is_open() {
        return;
    }
    let (done, closed) = mpsc::channel();
    let asked = app.run_on_main_thread(move || {
        close();
        let _ = done.send(());
    });
    if asked.is_ok() && closed.recv_timeout(Duration::from_millis(500)).is_ok() {
        // The window server tells the other app a moment later.
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// On the main thread only.
pub fn close() {
    // SAFETY: see above.
    unsafe { parrot_menu_close() }
}

/// On the main thread only. Returns whether the window took it.
pub fn show(
    inputs: &Inputs,
    busy: bool,
    notices: Vec<String>,
    recent: &[(i64, String)],
    strings: &TrayStrings,
) -> bool {
    let state = state(inputs, busy, notices, recent, strings);
    let Some(json) = serde_json::to_string(&state)
        .ok()
        .and_then(|json| CString::new(json).ok())
    else {
        return false;
    };
    // SAFETY: on the main thread, and the string lives until the call returns.
    unsafe { parrot_menu_show_state(json.as_ptr()) }
}

fn state<'a>(
    inputs: &Inputs,
    busy: bool,
    mut notices: Vec<String>,
    recent: &'a [(i64, String)],
    strings: &'a TrayStrings,
) -> MenuState<'a> {
    if !inputs.ready {
        notices.insert(0, strings.finish_setup.clone());
    }
    let title = match (busy, inputs.recording, inputs.ready) {
        (true, true, _) => &strings.recording,
        (true, false, _) => &strings.writing,
        (false, _, true) => &strings.ready,
        (false, _, false) => &strings.not_ready,
    };
    let hint = match (inputs.ready, inputs.shortcut.is_empty()) {
        (false, _) => String::new(),
        (true, true) => strings.no_shortcut.clone(),
        (true, false) => match inputs.activation {
            ShortcutActivation::Toggle => &strings.press,
            ShortcutActivation::PushToTalk | ShortcutActivation::HoldOrToggle => &strings.hold,
        }
        .replace("{{keys}}", &keycaps(&inputs.shortcut)),
    };
    let version = |text: &str, version: &str| text.replace("{{version}}", version);
    MenuState {
        title,
        hint,
        busy,
        notices,
        update: inputs
            .update
            .offered(inputs.auto_update)
            .map(|out| version(&strings.update_out, out)),
        recent: recent
            .iter()
            .map(|(id, line)| Recent { id: *id, line })
            .collect(),
        auto_launch: inputs.auto_launch,
        launch_note: inputs.launch_refused.map(|refusal| match refusal {
            Refusal::NeedsApproval => strings.launch_needs_approval.as_str(),
            Refusal::NeedsMove => strings.move_to_applications_title.as_str(),
            Refusal::Failed => strings.launch_failed.as_str(),
        }),
        auto_update: inputs.auto_update,
        strings: serde_json::json!({
            "settings": strings.settings,
            "quit": strings.quit,
            "cancel": strings.cancel,
            "update": strings.update,
            "details": strings.details,
            "empty": strings.empty,
            "copy": strings.copy,
            "copied": strings.copied,
            "openTip": strings.open_tip,
            "autoLaunch": strings.auto_launch,
            "autoLaunchOn": strings.auto_launch_on,
            "autoLaunchOff": strings.auto_launch_off,
            "autoUpdate": strings.auto_update,
            "autoUpdateOn": update_tip(inputs, strings),
            "autoUpdateOff": version(&strings.auto_update_off, &inputs.version),
        }),
    }
}

/// What the tip of Auto-update says while that is on.
fn update_tip(inputs: &Inputs, strings: &TrayStrings) -> String {
    let text = match inputs.update.stage {
        UpdateStage::Idle | UpdateStage::ByHand => &strings.auto_update_on,
        UpdateStage::Checking => &strings.update_checking,
        UpdateStage::UpToDate => &strings.update_up_to_date,
        UpdateStage::Installing => &strings.update_installing,
        UpdateStage::Failed => &strings.update_failed,
        UpdateStage::NeedsMove => &strings.update_needs_move,
    };
    let version = match (inputs.update.stage, &inputs.update.version) {
        (UpdateStage::Installing, Some(newer)) => newer,
        _ => &inputs.version,
    };
    text.replace("{{version}}", version)
}

/// "option+space" as "⌥ Space", like `keycapLabel` in `keyboard.ts`.
fn keycaps(binding: &str) -> String {
    binding
        .split('+')
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(|key| {
            let key = key.trim_end_matches("_left").trim_end_matches("_right");
            match key {
                "option" | "alt" => "⌥".to_string(),
                "command" | "cmd" | "meta" | "super" => "⌘".to_string(),
                "ctrl" | "control" => "⌃".to_string(),
                "shift" => "⇧".to_string(),
                "fn" => key.to_string(),
                _ => {
                    let mut letters = key.chars();
                    letters
                        .next()
                        .map(|first| first.to_uppercase().chain(letters).collect())
                        .unwrap_or_default()
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A button in the window. Returns whether it worked.
extern "C" fn on_action(action: *const c_char) -> bool {
    let Some(app) = APP.get() else {
        return false;
    };
    // SAFETY: Swift passes a string that lives until this returns.
    let action = unsafe { CStr::from_ptr(action) }.to_string_lossy();
    // A panic must not cross into Swift.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| act(app, &action))).unwrap_or(false)
}

fn act(app: &AppHandle, action: &str) -> bool {
    let result = match action {
        "opened" => {
            OPEN.store(true, Ordering::SeqCst);
            *lock(&LAUNCH_REFUSED) = None;
            // Off the main thread: it reads the history and may wait for it.
            let app = app.clone();
            std::thread::spawn(move || {
                autostart::is_on(&app);
                tray::sync_tray(&app);
            });
            Ok(())
        }
        "closed" => {
            OPEN.store(false, Ordering::SeqCst);
            Ok(())
        }
        "open" => {
            crate::show_main_window(app);
            Ok(())
        }
        "update" => {
            updates::install(app);
            Ok(())
        }
        "cancel" => {
            crate::utils::cancel_current_operation(app);
            Ok(())
        }
        "quit" => {
            app.exit(0);
            Ok(())
        }
        "auto-launch" => {
            // The other way around from what the icon shows.
            let on = autostart::was_on();
            let result = shortcut::change_autostart_setting(app.clone(), !on);
            *lock(&LAUNCH_REFUSED) = match &result {
                Ok(()) => None,
                Err(code) if code == Refusal::NeedsApproval.code() => Some(Refusal::NeedsApproval),
                Err(code) if code == Refusal::NeedsMove.code() => Some(Refusal::NeedsMove),
                Err(_) => Some(Refusal::Failed),
            };
            tray::update_tray_menu(app);
            result
        }
        "auto-update" => {
            let on = settings::get_settings(app).auto_update;
            shortcut::change_auto_update_setting(app.clone(), !on)
        }
        _ => copy(app, action),
    };
    if let Err(e) = &result {
        error!("The menu bar window couldn't do '{action}': {e}");
    }
    result.is_ok()
}

fn copy(app: &AppHandle, action: &str) -> Result<(), String> {
    let id = action
        .strip_prefix("copy:")
        .and_then(|id| id.parse().ok())
        .ok_or("unknown action")?;
    let text = app
        .state::<Arc<HistoryManager>>()
        .entry_text(id)
        .ok_or("the text is gone")?;
    clipboard::write_text_to_clipboard(app, &text)
}

#[cfg(test)]
pub fn test_inputs() -> Inputs {
    Inputs {
        recording: false,
        ready: true,
        shortcut: "fn".into(),
        activation: ShortcutActivation::HoldOrToggle,
        update: updates::UpdateStatus::default(),
        auto_launch: true,
        launch_refused: None,
        auto_update: false,
        version: "1.2.3".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::{test_inputs as inputs, *};
    use crate::tray_i18n::get_tray_translations;

    fn json(inputs: &Inputs, busy: bool) -> serde_json::Value {
        let strings = get_tray_translations(None);
        let recent = [(7, "Hello".to_string())];
        serde_json::to_value(state(inputs, busy, Vec::new(), &recent, &strings)).unwrap()
    }

    #[test]
    fn says_what_parrot_is_doing() {
        let mut inputs = inputs();
        assert_eq!(json(&inputs, false)["title"], "Ready");
        assert_eq!(json(&inputs, false)["hint"], "Hold fn to talk");
        assert_eq!(json(&inputs, true)["title"], "Writing");
        inputs.recording = true;
        assert_eq!(json(&inputs, true)["title"], "Recording");
        inputs.activation = ShortcutActivation::Toggle;
        inputs.shortcut = "option_right+space".into();
        assert_eq!(json(&inputs, false)["hint"], "Press ⌥ Space to talk");
        inputs.shortcut.clear();
        assert_eq!(json(&inputs, false)["hint"], "No shortcut");
    }

    #[test]
    fn is_not_ready_before_setup_is_done() {
        let mut inputs = inputs();
        inputs.ready = false;
        let shown = json(&inputs, false);
        assert_eq!(shown["title"], "Not ready yet");
        assert_eq!(shown["hint"], "");
        assert_eq!(shown["notices"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn fills_in_versions_and_names_every_text() {
        let mut inputs = inputs();
        inputs.update.version = Some("2.0.0".into());
        let shown = json(&inputs, false);
        assert_eq!(shown["update"], serde_json::Value::Null);
        assert_eq!(shown["strings"]["autoUpdateOff"], "Auto-update off, 1.2.3");
        assert!(!shown.to_string().contains("{{"));

        // Auto-update needs no button, and says what it is doing in its tip.
        inputs.auto_update = true;
        for (stage, tip) in [
            (UpdateStage::Idle, "Auto-update on, 1.2.3"),
            (UpdateStage::Checking, "Checking…"),
            (UpdateStage::UpToDate, "Up to date · 1.2.3"),
            (UpdateStage::Installing, "Updating to 2.0.0…"),
            (UpdateStage::Failed, "Could not update"),
        ] {
            inputs.update.stage = stage;
            let shown = json(&inputs, false);
            assert_eq!(shown["strings"]["autoUpdateOn"], tip);
            assert_eq!(shown["update"], serde_json::Value::Null, "{stage:?}");
        }
        inputs.update.stage = UpdateStage::ByHand;
        assert_eq!(json(&inputs, false)["update"], "Parrot 2.0.0 is out");

        // The Swift side asks for its texts by name.
        let swift = include_str!("../swift/menu_window.swift");
        for (name, text) in shown["strings"].as_object().unwrap() {
            assert!(swift.contains(&format!("\"{name}\"")), "{name} is unused");
            assert_ne!(text, "", "{name} has no text");
        }
    }

    #[test]
    fn says_why_auto_launch_stays_off() {
        let mut inputs = inputs();
        assert_eq!(json(&inputs, false)["launchNote"], serde_json::Value::Null);
        inputs.launch_refused = Some(Refusal::NeedsApproval);
        assert_eq!(
            json(&inputs, false)["launchNote"],
            "Allow Parrot in System Settings → General → Login Items."
        );
        inputs.launch_refused = Some(Refusal::NeedsMove);
        assert_eq!(
            json(&inputs, false)["launchNote"],
            "Move Parrot to Applications."
        );
        inputs.launch_refused = Some(Refusal::Failed);
        assert_eq!(
            json(&inputs, false)["launchNote"],
            "Could not change Auto-launch."
        );
    }

    #[test]
    fn swift_reads_the_state() {
        let strings = get_tray_translations(None);
        let recent = [(7, "Hello".to_string())];
        let state = state(&inputs(), false, vec!["A notice".into()], &recent, &strings);
        let mut json = serde_json::to_value(state).unwrap();
        let names: Vec<String> = json.as_object().unwrap().keys().cloned().collect();
        let swift = include_str!("../swift/menu_window.swift");
        for name in names {
            assert!(swift.contains(&format!("var {name}")), "{name} is not read");
        }
        assert_eq!(json["recent"][0].take()["id"], 7);
    }
}
