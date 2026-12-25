//! Shared shortcut event handling logic
//!
//! This module contains the common logic for handling shortcut events,
//! used by both the Tauri and HandyKeys implementations.

use log::warn;
use std::sync::Arc;
use tauri::{AppHandle, Manager};

use crate::actions::ACTION_MAP;
use crate::managers::audio::AudioRecordingManager;
use crate::settings::get_settings;
use crate::transcription_coordinator::{is_transcribe_binding, Received};
use crate::TranscriptionCoordinator;

/// Handle a shortcut event from either implementation.
///
/// This function contains the shared logic for:
/// - Looking up the action in ACTION_MAP
/// - Handling the cancel binding (only fires when recording)
/// - Handling push-to-talk mode (start on press, stop on release)
/// - Handling toggle mode (toggle state on press only)
///
/// # Arguments
/// * `app` - The Tauri app handle
/// * `received` - Taken when the event came in, before anything else
/// * `binding_id` - The ID of the binding (e.g., "transcribe", "cancel")
/// * `hotkey_string` - The string representation of the hotkey
/// * `is_pressed` - Whether this is a key press (true) or release (false)
pub fn handle_shortcut_event(
    app: &AppHandle,
    received: Received,
    binding_id: &str,
    hotkey_string: &str,
    is_pressed: bool,
) {
    // Transcribe bindings are handled by the coordinator.
    if is_transcribe_binding(binding_id) {
        if let Some(coordinator) = app.try_state::<TranscriptionCoordinator>() {
            forward_transcribe_event(
                &coordinator,
                received,
                binding_id,
                hotkey_string,
                is_pressed,
                || get_settings(app).push_to_talk,
            );
        } else {
            warn!("TranscriptionCoordinator is not initialized");
        }
        return;
    }

    let Some(action) = ACTION_MAP.get(binding_id) else {
        warn!(
            "No action defined in ACTION_MAP for shortcut ID '{}'. Shortcut: '{}', Pressed: {}",
            binding_id, hotkey_string, is_pressed
        );
        return;
    };

    // Cancel binding: only fires when recording and key is pressed
    if binding_id == "cancel" {
        let audio_manager = app.state::<Arc<AudioRecordingManager>>();
        if audio_manager.is_recording() && is_pressed {
            action.start(app, binding_id, hotkey_string);
        }
        return;
    }

    // Remaining bindings (e.g. "test") use simple start/stop on press/release.
    if is_pressed {
        action.start(app, binding_id, hotkey_string);
    } else {
        action.stop(app, binding_id, hotkey_string);
    }
}

fn forward_transcribe_event(
    coordinator: &TranscriptionCoordinator,
    received: Received,
    binding_id: &str,
    hotkey_string: &str,
    is_pressed: bool,
    read_push_to_talk: impl FnOnce() -> bool,
) {
    let push_to_talk = read_push_to_talk();
    let _ = received;
    let received = coordinator.received();
    coordinator.send_input(
        received,
        binding_id,
        hotkey_string,
        is_pressed,
        push_to_talk,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #149: the cancel comes while the settings are being read.
    #[test]
    fn cancel_while_a_received_key_press_is_resolved_keeps_it_from_recording() {
        for push_to_talk in [false, true] {
            let (coordinator, app) = crate::transcription_coordinator::fake::coordinator();
            let received = coordinator.received();
            forward_transcribe_event(
                &coordinator,
                received,
                "transcribe",
                "ctrl+space",
                true,
                || {
                    coordinator.cancel();
                    push_to_talk
                },
            );
            coordinator.flush();
            assert!(!app.is_recording(), "{:?}", app.log());
        }
    }
}
