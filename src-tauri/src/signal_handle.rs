use crate::settings::get_settings;
use crate::transcription_coordinator::{received, Received};
use crate::TranscriptionCoordinator;
#[cfg(unix)]
use log::debug;
use log::warn;
use tauri::{AppHandle, Manager};

/// Legacy combined transcribe + post-process trigger id, predating Smart Modes.
const LEGACY_POST_PROCESS_ID: &str = "transcribe_with_post_process";

#[cfg(unix)]
use signal_hook::consts::{SIGUSR1, SIGUSR2};
#[cfg(unix)]
use signal_hook::iterator::Signals;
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
    let _ = received;
    let received = coordinator.received();
    coordinator.send_input(received, &effective_id, source, true, false);
}

#[cfg(unix)]
pub fn setup_signal_handler(app_handle: AppHandle, mut signals: Signals) {
    debug!("Signal handlers registered (SIGUSR1, SIGUSR2)");
    thread::spawn(move || {
        for sig in signals.forever() {
            let received = received(&app_handle);
            let (binding_id, signal_name) = match sig {
                SIGUSR1 => ("transcribe_with_post_process", "SIGUSR1"),
                SIGUSR2 => ("transcribe", "SIGUSR2"),
                _ => continue,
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
