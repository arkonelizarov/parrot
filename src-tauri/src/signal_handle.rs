//! Starting and stopping a dictation from outside the app. Not on macOS, where
//! only the shortcuts and Parrot's own windows do.

#[cfg(not(target_os = "macos"))]
use crate::TranscriptionCoordinator;
#[cfg(not(target_os = "macos"))]
use log::warn;
#[cfg(not(target_os = "macos"))]
use tauri::{AppHandle, Manager};

/// Send a transcription input to the coordinator.
/// Used by signal handlers, CLI flags, and any other external trigger.
#[cfg(not(target_os = "macos"))]
pub fn send_transcription_input(app: &AppHandle, binding_id: &str, source: &str) {
    if let Some(c) = app.try_state::<TranscriptionCoordinator>() {
        c.send_external_input(binding_id, source);
    } else {
        warn!("TranscriptionCoordinator not initialized");
    }
}

/// Listen for SIGUSR2, which remotely toggles plain transcription.
///
/// SIGUSR1 is not handled: WebKitGTK's JavaScriptCore garbage collector sends it
/// to its own threads to suspend them, so handling it caused phantom recordings on
/// every GC cycle (#1660). Use `handy --toggle-post-process` instead.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn setup_signal_handler(app_handle: AppHandle) {
    use signal_hook::{consts::SIGUSR2, iterator::Signals};

    let mut signals =
        Signals::new([SIGUSR2]).expect("failed to register transcription signal handlers");
    log::debug!("Signal handler registered (SIGUSR2; SIGUSR1 is left to WebKitGTK)");
    std::thread::spawn(move || {
        for _ in signals.forever() {
            log::debug!("Received SIGUSR2");
            send_transcription_input(&app_handle, "transcribe", "SIGUSR2");
        }
    });
}

/// Makes SIGUSR1 and SIGUSR2 do nothing; unhandled, they would end the process.
#[cfg(unix)]
pub fn ignore_user_signals() {
    // SAFETY: setting a signal's disposition to SIG_IGN has no preconditions.
    unsafe {
        libc::signal(libc::SIGUSR1, libc::SIG_IGN);
        libc::signal(libc::SIGUSR2, libc::SIG_IGN);
    }
}
