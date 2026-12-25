use crate::settings::get_settings;
use crate::transcription_coordinator::Received;
use crate::TranscriptionCoordinator;
use log::warn;
#[cfg(unix)]
use log::{debug, error};
use tauri::{AppHandle, Manager};

/// Legacy combined transcribe + post-process trigger id, predating Smart Modes.
const LEGACY_POST_PROCESS_ID: &str = "transcribe_with_post_process";

#[cfg(unix)]
use signal_hook::consts::{SIGUSR1, SIGUSR2};
#[cfg(unix)]
use signal_hook::iterator::Signals;
#[cfg(unix)]
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
#[cfg(unix)]
use std::thread;

/// Resolve the effective coordinator binding id for an external (CLI / signal) trigger.
///
/// `LEGACY_POST_PROCESS_ID` predates Smart Modes. After the v1.2→v1.3 migration it is no
/// longer a registered binding, and its prompt source (`post_process_prompts`) is a frozen
/// snapshot that never tracks Smart Mode edits. Re-route it to the active Smart Mode so a
/// CLI/signal post-process trigger runs the same pipeline as pressing the active mode's
/// shortcut. All other ids (e.g. plain `transcribe`) pass through unchanged. Falls back to
/// the legacy id when no active Smart Mode is configured.
fn resolve_effective_binding(binding_id: &str, active_mode_id: Option<&str>) -> String {
    match (binding_id, active_mode_id) {
        (LEGACY_POST_PROCESS_ID, Some(id)) => format!("smart_mode_{id}"),
        _ => binding_id.to_string(),
    }
}

/// Send a transcription input to the coordinator.
/// Used by signal handlers, CLI flags, and any other external trigger.
/// `received` is taken when the trigger comes in, before anything else.
pub fn send_transcription_input(
    app: &AppHandle,
    received: Received,
    binding_id: &str,
    source: &str,
) {
    if let Some(c) = app.try_state::<TranscriptionCoordinator>() {
        forward_trigger(&c, received, binding_id, source, || {
            get_settings(app).smart_mode_active_id
        });
    } else {
        warn!("TranscriptionCoordinator not initialized");
    }
}

fn forward_trigger(
    coordinator: &TranscriptionCoordinator,
    received: Received,
    binding_id: &str,
    source: &str,
    read_active_mode: impl FnOnce() -> Option<String>,
) {
    // Only read settings for the legacy post-process id; everything else passes through.
    let active_mode_id = if binding_id == LEGACY_POST_PROCESS_ID {
        read_active_mode()
    } else {
        None
    };
    let effective_id = resolve_effective_binding(binding_id, active_mode_id.as_deref());
    coordinator.send_input(received, &effective_id, source, true, false);
}

/// The last signal of one kind, as noted by the signal handler: the thread that
/// reads the signals may only wake up after a later cancel (#149).
#[cfg(unix)]
struct SignalPress {
    /// [`Received`] of the last signal plus one, or [`Self::NONE`] once taken.
    received: Arc<AtomicU64>,
}

#[cfg(unix)]
impl SignalPress {
    const NONE: u64 = 0;

    fn register(signal: i32, coordinator: &TranscriptionCoordinator) -> std::io::Result<Self> {
        let cancels = coordinator.cancel_count();
        let received = Arc::new(AtomicU64::new(Self::NONE));
        let noted = Arc::clone(&received);
        // SAFETY: the handler only uses atomics, which is allowed in a signal
        // handler, and it cannot panic.
        unsafe {
            signal_hook::low_level::register(signal, move || {
                Self::note(&noted, cancels.load(Ordering::SeqCst));
            })?;
        }
        Ok(Self { received })
    }

    /// Handler side: a signal came after `cancels` cancels. Handlers can
    /// overlap on several threads: the newest signal wins, not the last writer.
    fn note(noted: &AtomicU64, cancels: u64) {
        noted.fetch_max(cancels + 1, Ordering::SeqCst);
    }

    /// `None` if this signal was already taken together with the one before.
    fn take(&self) -> Option<Received> {
        match self.received.swap(Self::NONE, Ordering::SeqCst) {
            Self::NONE => None,
            noted => Some(Received(noted - 1)),
        }
    }
}

#[cfg(unix)]
pub fn setup_signal_handler(app_handle: AppHandle) {
    let registered = {
        let Some(coordinator) = app_handle.try_state::<TranscriptionCoordinator>() else {
            warn!("TranscriptionCoordinator not initialized");
            return;
        };
        // Handlers run in the order they were registered: the press is noted
        // before the thread below is woken.
        SignalPress::register(SIGUSR1, &coordinator).and_then(|usr1| {
            let usr2 = SignalPress::register(SIGUSR2, &coordinator)?;
            Ok((usr1, usr2, Signals::new([SIGUSR1, SIGUSR2])?))
        })
    };
    let (usr1, usr2, mut signals) = match registered {
        Ok(registered) => registered,
        Err(e) => {
            error!("Failed to register the signal handlers: {e}");
            return;
        }
    };
    debug!("Signal handlers registered (SIGUSR1, SIGUSR2)");
    thread::spawn(move || {
        for sig in signals.forever() {
            let (press, binding_id, signal_name) = match sig {
                SIGUSR1 => (&usr1, "transcribe_with_post_process", "SIGUSR1"),
                SIGUSR2 => (&usr2, "transcribe", "SIGUSR2"),
                _ => continue,
            };
            let Some(received) = press.take() else {
                continue;
            };
            debug!("Received {signal_name}");
            send_transcription_input(&app_handle, received, binding_id, signal_name);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #149: the cancel comes while the active Smart Mode is being read.
    #[test]
    fn cancel_while_a_received_signal_is_resolved_keeps_it_from_recording() {
        let (coordinator, app) = crate::transcription_coordinator::fake::coordinator();
        let received = coordinator.received();
        forward_trigger(
            &coordinator,
            received,
            LEGACY_POST_PROCESS_ID,
            "SIGUSR1",
            || {
                coordinator.cancel();
                Some("clean_up".to_string())
            },
        );
        coordinator.flush();
        assert!(!app.is_recording(), "{:?}", app.log());
    }

    /// #149: the cancel comes after the signal, but before the thread that
    /// reads the signals has woken up.
    #[cfg(unix)]
    #[test]
    fn cancel_before_the_signal_thread_wakes_up_keeps_it_from_recording() {
        let (coordinator, app) = crate::transcription_coordinator::fake::coordinator();
        let press = SignalPress::register(SIGUSR2, &coordinator).unwrap();
        let send = |received| {
            forward_trigger(&coordinator, received, "transcribe", "SIGUSR2", || None);
            coordinator.flush();
        };

        signal_hook::low_level::raise(SIGUSR2).unwrap();
        coordinator.cancel();
        send(press.take().unwrap());
        assert!(!app.is_recording(), "{:?}", app.log());

        signal_hook::low_level::raise(SIGUSR2).unwrap();
        send(press.take().unwrap());
        assert!(app.is_recording(), "{:?}", app.log());
        assert_eq!(press.take(), None);
    }

    /// #143 review: two handlers of one signal overlap, on two threads. The
    /// older one read the count before the cancel, and writes it last.
    #[cfg(unix)]
    #[test]
    fn older_signal_handler_finishing_last_keeps_the_newer_press() {
        let (coordinator, app) = crate::transcription_coordinator::fake::coordinator();
        let press = SignalPress::register(SIGUSR2, &coordinator).unwrap();
        let cancels = coordinator.cancel_count();

        let older = cancels.load(Ordering::SeqCst);
        coordinator.cancel();
        let newer = cancels.load(Ordering::SeqCst);
        SignalPress::note(&press.received, newer);
        SignalPress::note(&press.received, older);

        let received = press.take().unwrap();
        forward_trigger(&coordinator, received, "transcribe", "SIGUSR2", || None);
        coordinator.flush();
        assert!(app.is_recording(), "{:?}", app.log());
        assert_eq!(press.take(), None);
    }

    #[test]
    fn legacy_post_process_routes_to_active_smart_mode() {
        assert_eq!(
            resolve_effective_binding(LEGACY_POST_PROCESS_ID, Some("clean_up")),
            "smart_mode_clean_up"
        );
    }

    #[test]
    fn legacy_post_process_without_active_mode_keeps_legacy_id() {
        assert_eq!(
            resolve_effective_binding(LEGACY_POST_PROCESS_ID, None),
            LEGACY_POST_PROCESS_ID
        );
    }

    #[test]
    fn plain_transcribe_is_never_rewritten() {
        assert_eq!(
            resolve_effective_binding("transcribe", Some("clean_up")),
            "transcribe"
        );
        assert_eq!(resolve_effective_binding("transcribe", None), "transcribe");
    }
}
