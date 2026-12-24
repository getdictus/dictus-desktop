use crate::managers::audio::AudioRecordingManager;
use crate::managers::transcription::TranscriptionManager;
use crate::shortcut;
use crate::{DictationCancel, TranscriptionCoordinator};
use log::info;
use std::sync::Arc;
use tauri::{AppHandle, Manager};

// Re-export all utility modules for easy access
// pub use crate::audio_feedback::*;
pub use crate::clipboard::*;
pub use crate::overlay::*;
pub use crate::tray::*;

/// Centralized cancellation function that can be called from anywhere in the app.
/// Handles cancelling both recording and transcription operations and updates UI state.
pub fn cancel_current_operation(app: &AppHandle) {
    info!("Initiating operation cancellation...");

    // First, so that a start requested before this cancel and not recording
    // yet either sees it, or is already recording below (#149).
    if let Some(coordinator) = app.try_state::<TranscriptionCoordinator>() {
        coordinator.cancel_requested_starts();
    }

    abort_current_operation(app);

    info!("Operation cancellation completed - returned to idle state");
}

/// Stops and discards what runs now and brings the app back to idle, without
/// cancelling presses still waiting to start.
pub(crate) fn abort_current_operation(app: &AppHandle) {
    // Disarm any pending start feedback (overlay + start cue) before cancelling
    // the recorder, so the feedback thread cannot show the pill or queue the
    // start cue once cancellation has begun (#137).
    crate::actions::cancel_start_feedback();

    // Unregister the cancel shortcut asynchronously
    shortcut::unregister_cancel_shortcut(app);

    // Cancel any ongoing recording (and clear any active or pending mute)
    let audio_manager = app.state::<Arc<AudioRecordingManager>>();
    let recording_was_active = audio_manager.is_recording();
    audio_manager.cancel_recording();

    // Discard the result of a pipeline already transcribing or post-processing
    // (#27, #137): it will neither paste, persist History, nor touch the
    // overlay again.
    let pipeline_was_running = app
        .try_state::<DictationCancel>()
        .is_some_and(|c| c.cancel());

    // Update tray icon and hide overlay
    change_tray_icon(app, crate::tray::TrayIconState::Idle);
    hide_recording_overlay(app);

    // Unload model if immediate unload is enabled. Not while a pipeline runs:
    // the engine is busy transcribing (the unload would block this thread until
    // it finishes), and the pipeline applies the same setting when it ends.
    if !pipeline_was_running {
        let tm = app.state::<Arc<TranscriptionManager>>();
        tm.maybe_unload_immediately("cancellation");
    }

    // Notify coordinator so it can keep lifecycle state coherent.
    if let Some(coordinator) = app.try_state::<TranscriptionCoordinator>() {
        coordinator.notify_cancel(recording_was_active);
    }
}

/// Check if using the Wayland display server protocol
#[cfg(target_os = "linux")]
pub fn is_wayland() -> bool {
    std::env::var("WAYLAND_DISPLAY").is_ok()
        || std::env::var("XDG_SESSION_TYPE")
            .map(|v| v.to_lowercase() == "wayland")
            .unwrap_or(false)
}

/// Check if running on KDE Plasma desktop environment
#[cfg(target_os = "linux")]
pub fn is_kde_plasma() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP")
        .map(|v| v.to_uppercase().contains("KDE"))
        .unwrap_or(false)
        || std::env::var("KDE_SESSION_VERSION").is_ok()
}

/// Check if running on KDE Plasma with Wayland
#[cfg(target_os = "linux")]
pub fn is_kde_wayland() -> bool {
    is_wayland() && is_kde_plasma()
}
