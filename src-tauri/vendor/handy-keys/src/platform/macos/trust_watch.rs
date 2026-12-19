//! Wakes the tap threads when the accessibility permissions change.
//!
//! macOS posts a distributed notification for every change to the list of
//! trusted apps, ours or not. It is undocumented, so a slow check on a thread
//! of its own backs it up. That check never runs on a tap thread: while a tap
//! thread waits for an answer, the user's input waits for it.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, Once, PoisonError};
use std::thread;
use std::time::Duration;

use objc2_core_foundation::{
    CFDictionary, CFNotificationCenter, CFNotificationName, CFNotificationSuspensionBehavior,
    CFString,
};

use super::listener::TapRunLoop;
use super::permissions::check_accessibility;

/// How long a lost permission can go unnoticed if the notification fails.
const CHECK_EVERY: Duration = Duration::from_secs(3);

/// Counts the changes, so a listener can tell whether it has seen the last one.
static CHANGES: AtomicU64 = AtomicU64::new(0);
static NEXT_ID: AtomicU64 = AtomicU64::new(0);
static TAP_THREADS: Mutex<Vec<(u64, TapRunLoop)>> = Mutex::new(Vec::new());

fn tap_threads() -> std::sync::MutexGuard<'static, Vec<(u64, TapRunLoop)>> {
    TAP_THREADS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Have every tap thread take its taps down and check the permission.
fn permissions_changed() {
    CHANGES.fetch_add(1, Ordering::SeqCst);
    for (_, run_loop) in tap_threads().iter() {
        run_loop.stop();
    }
}

unsafe extern "C-unwind" fn on_notification(
    _center: *mut CFNotificationCenter,
    _observer: *mut c_void,
    _name: *const CFNotificationName,
    _object: *const c_void,
    _info: *const CFDictionary,
) {
    permissions_changed();
}

fn start() {
    static START: Once = Once::new();
    START.call_once(|| {
        if let Some(center) = CFNotificationCenter::distributed_center() {
            // SAFETY: no observer to outlive, and the callback is a plain function that
            // looks at none of its arguments.
            unsafe {
                center.add_observer(
                    std::ptr::null(),
                    Some(on_notification),
                    Some(&CFString::from_static_str("com.apple.accessibility.api")),
                    std::ptr::null(),
                    CFNotificationSuspensionBehavior::DeliverImmediately,
                );
            }
        }
        thread::spawn(|| {
            let mut trusted = true;
            loop {
                thread::sleep(CHECK_EVERY);
                if tap_threads().is_empty() {
                    continue;
                }
                let now = check_accessibility();
                if trusted && !now {
                    permissions_changed();
                }
                trusted = now;
            }
        });
    });
}

/// Keeps a tap thread's run loop registered for as long as it lives.
pub(super) struct TrustWatch {
    id: u64,
    seen: u64,
}

impl TrustWatch {
    pub(super) fn register(run_loop: TapRunLoop) -> Self {
        start();
        let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
        let seen = CHANGES.load(Ordering::SeqCst);
        tap_threads().push((id, run_loop));
        Self { id, seen }
    }

    /// Whether the permissions changed since the last call.
    pub(super) fn take_change(&mut self) -> bool {
        let now = CHANGES.load(Ordering::SeqCst);
        std::mem::replace(&mut self.seen, now) != now
    }
}

impl Drop for TrustWatch {
    fn drop(&mut self) {
        tap_threads().retain(|(id, _)| *id != self.id);
    }
}
