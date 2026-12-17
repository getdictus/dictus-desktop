//! Rules of the Cohere Nano trial that do not need a loaded engine, kept apart so
//! they are unit-tested in CI (which swaps `transcription.rs` for a mock).

use crate::managers::model::COHERE_NANO_MODEL_ID;
use crate::settings::AppSettings;
use anyhow::Result;

/// Whether an engine may become (or stay) the resident one. Only Cohere Nano
/// depends on the trial switch; every other engine is always allowed.
pub fn engine_allowed(is_cohere_nano: bool, settings: &AppSettings) -> bool {
    !is_cohere_nano || settings.cohere_nano_trial
}

/// Put an engine in the shared slot at the end of a load or a transcription.
/// A Cohere Nano engine whose trial was turned off meanwhile is dropped instead,
/// and whatever the slot holds (a fallback loaded in between) stays. Returns
/// whether the engine was installed.
pub fn commit_engine<E>(slot: &mut Option<E>, engine: E, allowed: bool) -> bool {
    if !allowed {
        return false;
    }
    *slot = Some(engine);
    true
}

/// The text of a Nano run. A run that stopped at the engine's output limit is an
/// error rather than a shorter text: the caller then keeps the recording without
/// text (live dictation), or keeps the existing text (History re-transcription).
pub fn nano_output(text: String, truncated: bool) -> Result<String> {
    if truncated {
        return Err(anyhow::anyhow!(
            "Cohere Nano stopped before the end of the recording (output limit reached), so the text would be incomplete. The recording is kept: re-transcribe it from History, with Nano or another model."
        ));
    }
    Ok(text)
}

/// Settings change for turning the trial off. The model used before Nano stays
/// recorded until the replacement is loaded, so a failed restore or a restart in
/// between can still go back to it. Returns whether Nano was the selected model.
pub fn turn_trial_off(settings: &mut AppSettings) -> bool {
    settings.cohere_nano_trial = false;
    let nano_was_active = settings.selected_model == COHERE_NANO_MODEL_ID;
    if nano_was_active {
        settings.selected_model = String::new();
    }
    nano_was_active
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::get_default_settings;

    #[test]
    fn a_nano_engine_is_not_put_back_once_the_trial_is_off() {
        let mut settings = get_default_settings();
        settings.cohere_nano_trial = false;

        // A load or transcription that started with Nano ends after the switch-off,
        // once the fallback is already resident.
        let mut slot = Some("parakeet");
        let installed = commit_engine(&mut slot, "nano", engine_allowed(true, &settings));
        assert!(!installed);
        assert_eq!(slot, Some("parakeet"), "the fallback stays resident");

        let mut empty = None;
        commit_engine(&mut empty, "nano", engine_allowed(true, &settings));
        assert_eq!(empty, None, "Nano is not installed in an empty slot either");

        // Other engines keep their behaviour, whatever the switch.
        let mut slot = Some("old");
        assert!(commit_engine(
            &mut slot,
            "whisper",
            engine_allowed(false, &settings)
        ));
        assert_eq!(slot, Some("whisper"));

        // With the trial on, Nano is installed as before.
        settings.cohere_nano_trial = true;
        let mut slot = None;
        assert!(commit_engine(
            &mut slot,
            "nano",
            engine_allowed(true, &settings)
        ));
        assert_eq!(slot, Some("nano"));
    }

    #[test]
    fn a_truncated_nano_transcript_is_an_error() {
        let err = nano_output("partial text".to_string(), true).unwrap_err();
        assert!(err.to_string().contains("output limit"));
        assert_eq!(
            nano_output("full text".to_string(), false).unwrap(),
            "full text"
        );
    }

    #[test]
    fn turning_the_trial_off_keeps_the_model_used_before_nano() {
        let mut settings = get_default_settings();
        settings.cohere_nano_trial = true;
        settings.selected_model = COHERE_NANO_MODEL_ID.to_string();
        settings.model_before_cohere_nano = Some("parakeet-tdt-0.6b-v3".to_string());

        assert!(turn_trial_off(&mut settings));
        assert!(!settings.cohere_nano_trial);
        assert_eq!(settings.selected_model, "");
        assert_eq!(
            settings.model_before_cohere_nano.as_deref(),
            Some("parakeet-tdt-0.6b-v3"),
            "kept until the replacement is loaded"
        );

        let mut other = get_default_settings();
        other.cohere_nano_trial = true;
        other.selected_model = "turbo".to_string();
        assert!(!turn_trial_off(&mut other));
        assert_eq!(other.selected_model, "turbo");
    }
}
