//! Rules of the Cohere Nano trial that do not need a loaded engine, kept apart so
//! they are unit-tested in CI (which swaps `transcription.rs` for a mock).

use crate::managers::loading_slot::{LoadingGuard, LoadingSlot};
use crate::managers::model::COHERE_NANO_MODEL_ID;
use crate::settings::AppSettings;
use anyhow::Result;
use std::sync::Arc;
use std::time::Duration;

/// Start of the command's error when the loading slot stayed busy: nothing changed.
pub const TRIAL_BUSY: &str = "trial_busy";
/// Start of the command's error when the trial is off but no model could be selected.
pub const TRIAL_NO_MODEL: &str = "trial_no_model";

/// Where the trial reads and writes the settings (the app's store; a plain value in tests).
pub trait SettingsStore {
    fn load(&self) -> AppSettings;
    fn save(&self, settings: AppSettings);
}

/// What turning the trial on or off changed in the settings.
#[derive(Debug, Clone, PartialEq)]
pub struct TrialChange {
    pub enabled: bool,
    /// The trial was turned off and the app must go back to the previous model:
    /// Nano was selected, or nothing is selected while a previous model is recorded
    /// (an earlier restore that failed). A non-empty selection is never changed.
    pub restore_previous: bool,
    /// The model used before Nano, to go back to.
    pub previous: Option<String>,
}

/// The loading slot stayed busy: the setting was not changed.
#[derive(Debug, PartialEq)]
pub struct TrialBusy;

/// Turn the trial on or off while holding the loading slot, so that no model
/// switch or load can run between reading and writing the settings. The slot is
/// awaited and taken in one step; the guard is returned so the caller keeps it
/// until it has gone back to the previous model.
pub fn change_trial<S: SettingsStore>(
    slot: &Arc<LoadingSlot>,
    store: &S,
    enabled: bool,
    wait: Duration,
) -> Result<(LoadingGuard, TrialChange), TrialBusy> {
    let guard = slot.take_within(wait).ok_or(TrialBusy)?;
    let mut settings = store.load();
    let restore_previous = if enabled {
        settings.cohere_nano_trial = true;
        false
    } else {
        let nano_was_selected = turn_trial_off(&mut settings);
        nano_was_selected
            || (settings.selected_model.is_empty() && settings.model_before_cohere_nano.is_some())
    };
    let previous = settings.model_before_cohere_nano.clone();
    store.save(settings);
    Ok((
        guard,
        TrialChange {
            enabled,
            restore_previous,
            previous,
        },
    ))
}

/// After the trial is turned off, take Nano out of the engine slot whatever model
/// is selected; any other resident engine stays. Returns the evicted engine.
pub fn evict_after_trial_change<E>(
    change: &TrialChange,
    engine: &mut Option<E>,
    is_nano: impl Fn(&E) -> bool,
) -> Option<E> {
    if change.enabled || !engine.as_ref().is_some_and(&is_nano) {
        return None;
    }
    engine.take()
}

/// Whether an engine may become (or stay) the resident one. Only Cohere Nano
/// depends on the trial switch; every other engine is always allowed.
pub fn engine_allowed(is_cohere_nano: bool, settings: &AppSettings) -> bool {
    !is_cohere_nano || settings.cohere_nano_trial
}

/// Whether the engine of a finished transcription goes back into memory. Only a
/// Cohere Nano engine is checked: it returns only while the trial is on and Nano
/// is still the selected model, so a late Nano run cannot replace the model the
/// app went back to (trial turned off, then on again, during the run). Every other
/// engine always returns, as on main.
pub fn engine_returns_after_run(is_cohere_nano: bool, settings: &AppSettings) -> bool {
    !is_cohere_nano
        || (settings.cohere_nano_trial && settings.selected_model == COHERE_NANO_MODEL_ID)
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

/// Select `model_id` and save it (with `adjust`'s changes that go with it), then
/// run `load`. If `load` fails, the previous selection and the model recorded
/// before Nano are put back, so a failed restore can be tried again.
pub fn select_then_load<S: SettingsStore, E>(
    store: &S,
    model_id: &str,
    adjust: impl FnOnce(&mut AppSettings),
    load: impl FnOnce() -> Result<(), E>,
) -> Result<(), E> {
    let mut settings = store.load();
    let old_model = settings.selected_model.clone();
    let old_record = settings.model_before_cohere_nano.clone();
    select_model(&mut settings, model_id);
    adjust(&mut settings);
    store.save(settings);
    let loaded = load();
    if loaded.is_err() {
        let mut settings = store.load();
        settings.selected_model = old_model;
        settings.model_before_cohere_nano = old_record;
        store.save(settings);
    }
    loaded
}

/// Settings change for selecting `model_id`.
/// Selecting Nano records the model it replaces, to go back to when the trial is
/// turned off; an empty selection (a restore that failed) keeps the model already
/// recorded. Selecting any other model clears the record: a restore that succeeded
/// or a manual choice leaves nothing to go back to.
fn select_model(settings: &mut AppSettings, model_id: &str) {
    let old_model = std::mem::replace(&mut settings.selected_model, model_id.to_string());
    if model_id != COHERE_NANO_MODEL_ID {
        settings.model_before_cohere_nano = None;
    } else if !old_model.is_empty() && old_model != COHERE_NANO_MODEL_ID {
        settings.model_before_cohere_nano = Some(old_model);
    }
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

    struct Store(std::sync::Mutex<AppSettings>);
    impl SettingsStore for Store {
        fn load(&self) -> AppSettings {
            self.0.lock().unwrap().clone()
        }
        fn save(&self, settings: AppSettings) {
            *self.0.lock().unwrap() = settings;
        }
    }

    #[test]
    fn turning_the_trial_off_waits_for_a_nano_selection_in_progress() {
        use std::sync::mpsc;
        use std::thread;

        let mut settings = get_default_settings();
        settings.cohere_nano_trial = true;
        settings.selected_model = "parakeet-tdt-0.6b-v3".to_string();
        let store = Arc::new(Store(std::sync::Mutex::new(settings)));
        let slot = LoadingSlot::new();

        // A switch to Nano holds the slot (as switch_active_model does), passes its
        // catalogue check, pauses, then writes Nano.
        let (validated_tx, validated_rx) = mpsc::channel();
        let switch = {
            let (slot, store) = (slot.clone(), store.clone());
            thread::spawn(move || {
                let _guard = slot.try_take().expect("switch takes the slot");
                assert!(store.load().cohere_nano_trial, "Nano still listed");
                validated_tx.send(()).unwrap();
                thread::sleep(Duration::from_millis(150));
                let mut s = store.load();
                s.selected_model = COHERE_NANO_MODEL_ID.to_string();
                s.model_before_cohere_nano = Some("parakeet-tdt-0.6b-v3".to_string());
                store.save(s);
            })
        };
        validated_rx.recv().unwrap();

        let (_guard, change) =
            change_trial(&slot, &*store, false, Duration::from_secs(5)).expect("slot freed");
        switch.join().unwrap();

        assert!(
            change.restore_previous,
            "the switch-off saw the Nano selection and goes back to the previous model"
        );
        assert_eq!(change.previous.as_deref(), Some("parakeet-tdt-0.6b-v3"));
        let s = store.load();
        assert!(!s.cohere_nano_trial);
        assert_ne!(
            s.selected_model, COHERE_NANO_MODEL_ID,
            "no hidden Nano selection left"
        );
    }

    #[test]
    fn turning_the_trial_off_fails_without_change_while_the_slot_stays_busy() {
        let mut settings = get_default_settings();
        settings.cohere_nano_trial = true;
        let store = Store(std::sync::Mutex::new(settings));
        let slot = LoadingSlot::new();
        let _held = slot.try_take().unwrap();
        assert_eq!(
            change_trial(&slot, &store, false, Duration::from_millis(30)).err(),
            Some(TrialBusy)
        );
        assert!(store.load().cohere_nano_trial, "nothing written");
    }

    #[test]
    fn a_resident_nano_is_evicted_even_when_another_model_is_selected() {
        // Trial off while Parakeet is selected (a switch from Nano that had not
        // replaced the engine yet, or unload set to Immediately): Nano is resident.
        let change = TrialChange {
            enabled: false,
            restore_previous: false,
            previous: None,
        };
        let mut engine = Some("nano");
        assert_eq!(
            evict_after_trial_change(&change, &mut engine, |e| *e == "nano"),
            Some("nano")
        );
        assert_eq!(engine, None);

        // Any other resident engine stays, whatever was selected.
        for restore_previous in [false, true] {
            let change = TrialChange {
                enabled: false,
                restore_previous,
                previous: None,
            };
            let mut engine = Some("parakeet");
            assert_eq!(
                evict_after_trial_change(&change, &mut engine, |e| *e == "nano"),
                None
            );
            assert_eq!(engine, Some("parakeet"));
        }

        // Turning the trial on evicts nothing.
        let change = TrialChange {
            enabled: true,
            restore_previous: false,
            previous: None,
        };
        let mut engine = Some("nano");
        assert_eq!(
            evict_after_trial_change(&change, &mut engine, |e| *e == "nano"),
            None
        );
    }

    #[test]
    fn turning_the_trial_off_retries_a_failed_restore() {
        let store = |selected: &str, previous: Option<&str>| {
            let mut s = get_default_settings();
            s.cohere_nano_trial = true;
            s.selected_model = selected.to_string();
            s.model_before_cohere_nano = previous.map(str::to_string);
            Store(std::sync::Mutex::new(s))
        };
        let off = |store: &Store| {
            change_trial(&LoadingSlot::new(), store, false, Duration::ZERO)
                .unwrap()
                .1
        };

        // An earlier restore failed: nothing selected, the previous model recorded.
        let change = off(&store("", Some("parakeet-tdt-0.6b-v3")));
        assert!(
            change.restore_previous,
            "retry the way back to the previous model"
        );
        assert_eq!(change.previous.as_deref(), Some("parakeet-tdt-0.6b-v3"));

        // Nano selected: back to the previous model, recorded or not.
        assert!(off(&store(COHERE_NANO_MODEL_ID, None)).restore_previous);

        // A non-empty selection is never changed.
        let other = store("parakeet-tdt-0.6b-v3", Some("whisper-small"));
        assert!(!off(&other).restore_previous);
        assert_eq!(other.load().selected_model, "parakeet-tdt-0.6b-v3");

        // Nothing selected and nothing recorded: nothing to go back to.
        assert!(!off(&store("", None)).restore_previous);

        // Turning the trial on never restores anything.
        let on = change_trial(
            &LoadingSlot::new(),
            &store("", Some("parakeet-tdt-0.6b-v3")),
            true,
            Duration::ZERO,
        )
        .unwrap()
        .1;
        assert!(!on.restore_previous);
    }

    #[test]
    fn reselecting_nano_after_a_failed_restore_still_goes_back_to_the_model_before_it() {
        const PARAKEET: &str = "parakeet-tdt-0.6b-v3";
        let mut s = get_default_settings();
        s.cohere_nano_trial = true;
        s.selected_model = PARAKEET.to_string();
        let store = Store(std::sync::Mutex::new(s));
        // The app's selection path, with a model load that succeeds or fails.
        let select = |id: &str, loads: bool| {
            select_then_load(&store, id, |_| {}, || if loads { Ok(()) } else { Err(()) })
        };
        let trial = |enabled: bool| {
            change_trial(&LoadingSlot::new(), &store, enabled, Duration::ZERO)
                .unwrap()
                .1
        };

        select(COHERE_NANO_MODEL_ID, true).unwrap();
        assert_eq!(
            store.load().model_before_cohere_nano.as_deref(),
            Some(PARAKEET)
        );

        // Trial off, then the restore of Parakeet fails to load: rolled back.
        let change = trial(false);
        assert!(change.restore_previous);
        assert!(select(PARAKEET, false).is_err());
        let s = store.load();
        assert_eq!(s.selected_model, "", "the empty selection is back");
        assert_eq!(
            s.model_before_cohere_nano.as_deref(),
            Some(PARAKEET),
            "the model to go back to is back"
        );

        // Trial on again, Nano selected again from the empty selection.
        trial(true);
        select(COHERE_NANO_MODEL_ID, true).unwrap();
        assert_eq!(
            store.load().model_before_cohere_nano.as_deref(),
            Some(PARAKEET),
            "the empty selection does not erase the model to go back to"
        );

        // The next switch-off goes back to Parakeet.
        let change = trial(false);
        assert!(change.restore_previous);
        assert_eq!(change.previous.as_deref(), Some(PARAKEET));

        // The record is cleared once a model other than Nano is selected: the
        // restore that succeeds, or a manual choice.
        select(PARAKEET, true).unwrap();
        assert_eq!(store.load().model_before_cohere_nano, None);
        let mut manual = get_default_settings();
        manual.selected_model = COHERE_NANO_MODEL_ID.to_string();
        manual.model_before_cohere_nano = Some(PARAKEET.to_string());
        select_model(&mut manual, "whisper-small");
        assert_eq!(manual.model_before_cohere_nano, None, "no stale record");

        // A non-empty model replaced by Nano is recorded; Nano over Nano keeps it.
        let mut s = get_default_settings();
        s.selected_model = "whisper-small".to_string();
        s.model_before_cohere_nano = Some(PARAKEET.to_string());
        select_model(&mut s, COHERE_NANO_MODEL_ID);
        assert_eq!(s.model_before_cohere_nano.as_deref(), Some("whisper-small"));
        select_model(&mut s, COHERE_NANO_MODEL_ID);
        assert_eq!(s.model_before_cohere_nano.as_deref(), Some("whisper-small"));
    }

    #[test]
    fn a_finished_nano_run_returns_only_while_nano_is_selected_with_the_trial_on() {
        let settings = |trial: bool, selected: &str| {
            let mut s = get_default_settings();
            s.cohere_nano_trial = trial;
            s.selected_model = selected.to_string();
            s
        };
        assert!(engine_returns_after_run(
            true,
            &settings(true, COHERE_NANO_MODEL_ID)
        ));
        // Trial turned off then on again during the run: the app went back to Parakeet.
        assert!(!engine_returns_after_run(
            true,
            &settings(true, "parakeet-tdt-0.6b-v3")
        ));
        assert!(!engine_returns_after_run(
            true,
            &settings(false, COHERE_NANO_MODEL_ID)
        ));
        // Every other engine returns, as on main, whatever the trial and selection.
        for trial in [false, true] {
            for selected in ["", COHERE_NANO_MODEL_ID, "parakeet-tdt-0.6b-v3"] {
                assert!(engine_returns_after_run(false, &settings(trial, selected)));
            }
        }
    }
}
