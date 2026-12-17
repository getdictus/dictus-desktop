use crate::managers::model::{fallback_model, ModelInfo, ModelManager, COHERE_NANO_MODEL_ID};
use crate::managers::nano_trial::{self, SettingsStore, TRIAL_BUSY, TRIAL_NO_MODEL};
use crate::managers::transcription::{LoadingGuard, ModelStateEvent, TranscriptionManager};
use crate::settings::{get_settings, write_settings, AppSettings, ModelUnloadTimeout};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

#[tauri::command]
#[specta::specta]
pub async fn get_available_models(
    model_manager: State<'_, Arc<ModelManager>>,
) -> Result<Vec<ModelInfo>, String> {
    Ok(model_manager.get_available_models())
}

#[tauri::command]
#[specta::specta]
pub async fn get_model_info(
    model_manager: State<'_, Arc<ModelManager>>,
    model_id: String,
) -> Result<Option<ModelInfo>, String> {
    Ok(model_manager.get_model_info(&model_id))
}

#[tauri::command]
#[specta::specta]
pub async fn download_model(
    app_handle: AppHandle,
    model_manager: State<'_, Arc<ModelManager>>,
    model_id: String,
) -> Result<(), String> {
    let result = model_manager
        .download_model(&model_id)
        .await
        .map_err(|e| e.to_string());

    if let Err(ref error) = result {
        let _ = app_handle.emit(
            "model-download-failed",
            serde_json::json!({ "model_id": &model_id, "error": error }),
        );
    }

    result
}

#[tauri::command]
#[specta::specta]
pub async fn delete_model(
    app_handle: AppHandle,
    model_manager: State<'_, Arc<ModelManager>>,
    transcription_manager: State<'_, Arc<TranscriptionManager>>,
    model_id: String,
) -> Result<(), String> {
    // If deleting the active model, unload it and clear the setting
    let settings = get_settings(&app_handle);
    if settings.selected_model == model_id {
        transcription_manager
            .unload_model()
            .map_err(|e| format!("Failed to unload model: {}", e))?;

        let mut settings = get_settings(&app_handle);
        settings.selected_model = String::new();
        write_settings(&app_handle, settings);
    }

    model_manager
        .delete_model(&model_id)
        .map_err(|e| e.to_string())
}

/// Shared logic for switching the active model, used by both the Tauri command
/// and the tray menu handler.
///
/// Validates the model, updates the persisted setting, and loads the model
/// unless the unload timeout is set to "Immediately" (in which case the model
/// will be loaded on-demand during the next transcription).
pub fn switch_active_model(app: &AppHandle, model_id: &str) -> Result<(), String> {
    let transcription_manager = app.state::<Arc<TranscriptionManager>>();

    // Atomically claim the loading slot — prevents concurrent model loads
    // from tray double-clicks or overlapping commands. The guard resets the
    // flag on drop (including early returns, errors, and panics).
    let loading_guard = transcription_manager
        .try_start_loading()
        .ok_or_else(|| "Model load already in progress".to_string())?;

    switch_active_model_with_slot(app, model_id, &loading_guard)
}

/// [`switch_active_model`] for a caller that already holds the loading slot
/// (the Cohere Nano switch, which keeps it until the previous model is back).
fn switch_active_model_with_slot(
    app: &AppHandle,
    model_id: &str,
    _loading_guard: &LoadingGuard,
) -> Result<(), String> {
    let model_manager = app.state::<Arc<ModelManager>>();
    let transcription_manager = app.state::<Arc<TranscriptionManager>>();

    // Check if model exists and is available
    let model_info = model_manager
        .get_model_info(model_id)
        .ok_or_else(|| format!("Model not found: {}", model_id))?;

    if !model_info.is_downloaded {
        return Err(format!("Model not downloaded: {}", model_id));
    }

    let settings = get_settings(app);
    let unload_timeout = settings.model_unload_timeout;
    let old_model = settings.selected_model.clone();

    // Persist the new selection early so the frontend sees the correct model
    // when it reacts to events emitted by load_model.
    let mut settings = settings;
    settings.selected_model = model_id.to_string();
    if model_id == COHERE_NANO_MODEL_ID && old_model != COHERE_NANO_MODEL_ID {
        settings.model_before_cohere_nano = Some(old_model.clone()).filter(|id| !id.is_empty());
    }

    // Reset language to auto if the new model doesn't support the currently selected language.
    // This prevents stale language settings from causing errors (e.g. Canary receiving zh-Hans)
    // and stops downstream processing (e.g. OpenCC) from running on an irrelevant language.
    if settings.selected_language != "auto"
        && !model_info.supported_languages.is_empty()
        && !model_info
            .supported_languages
            .contains(&settings.selected_language)
    {
        log::info!(
            "Resetting language from '{}' to 'auto' (not supported by {})",
            settings.selected_language,
            model_id
        );
        settings.selected_language = "auto".to_string();
    }

    write_settings(app, settings);

    // Skip eager loading if unload is set to "Immediately" — the model
    // will be loaded on-demand during the next transcription.
    if unload_timeout == ModelUnloadTimeout::Immediately {
        // Notify frontend — load_model won't be called so no events
        // would otherwise be emitted.
        let _ = app.emit(
            "model-state-changed",
            ModelStateEvent {
                event_type: "selection_changed".to_string(),
                model_id: Some(model_id.to_string()),
                model_name: Some(model_info.name.clone()),
                error: None,
            },
        );
        log::info!(
            "Model selection changed to {} (not loading — unload set to Immediately).",
            model_id
        );
        return Ok(());
    }

    // Load the model. On failure, revert the persisted selection.
    if let Err(e) = transcription_manager.load_model(model_id) {
        let mut settings = get_settings(app);
        settings.selected_model = old_model;
        write_settings(app, settings);
        return Err(e.to_string());
    }

    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn set_active_model(
    app_handle: AppHandle,
    _model_manager: State<'_, Arc<ModelManager>>,
    _transcription_manager: State<'_, Arc<TranscriptionManager>>,
    model_id: String,
) -> Result<(), String> {
    switch_active_model(&app_handle, &model_id)
}

/// The app's settings store, as the Cohere Nano trial reads and writes it.
struct AppStore<'a>(&'a AppHandle);

impl SettingsStore for AppStore<'_> {
    fn load(&self) -> AppSettings {
        get_settings(self.0)
    }
    fn save(&self, settings: AppSettings) {
        write_settings(self.0, settings);
    }
}

/// The Debug switch for the Cohere Nano trial. The command first takes the
/// model loading slot (waiting up to 30 s), so no model switch or load runs
/// between reading and writing the setting; if the slot stays busy it changes
/// nothing and fails with `trial_busy: …`. Turning the trial off unloads a
/// resident Nano whatever model is selected. If Nano was selected, or nothing is
/// selected while a previous model is recorded, it goes back to the model
/// selected before Nano, still holding the slot; a non-empty selection is never
/// changed. That model stays recorded until the replacement is selected; if none
/// can be, the command fails with `trial_no_model: …` rather than reporting
/// success with no model selected.
#[tauri::command]
#[specta::specta]
pub async fn change_cohere_nano_trial_setting(
    app_handle: AppHandle,
    enabled: bool,
) -> Result<(), String> {
    let model_manager = app_handle.state::<Arc<ModelManager>>();
    let transcription_manager = app_handle.state::<Arc<TranscriptionManager>>();

    let (loading_guard, change) = nano_trial::change_trial(
        transcription_manager.loading_slot(),
        &AppStore(&app_handle),
        enabled,
        Duration::from_secs(30),
    )
    .map_err(|_| {
        log::warn!("Cohere Nano switch: model loading slot still busy after 30 s, nothing changed");
        format!("{TRIAL_BUSY}: a model is still loading, nothing was changed")
    })?;

    // Checked after the setting is written: a Nano download that registers later sees Nano
    // unlisted and stops by itself (download_model re-checks the catalogue).
    if !enabled && model_manager.has_active_download(COHERE_NANO_MODEL_ID) {
        let _ = model_manager.cancel_download(COHERE_NANO_MODEL_ID);
    }

    if !enabled {
        transcription_manager.evict_cohere_nano_after(&change);
    }

    let restored = if change.restore_previous {
        let fallback = fallback_model(
            &model_manager.get_available_models(),
            change.previous.as_deref(),
        );
        log::info!("Cohere Nano trial off, back to model {:?}", fallback);
        match fallback {
            Some(model_id) => switch_active_model_with_slot(&app_handle, &model_id, &loading_guard),
            None => Err("no downloaded model to go back to".to_string()),
        }
    } else {
        Ok(())
    };

    let _ = app_handle.emit(
        "model-state-changed",
        ModelStateEvent {
            event_type: "catalogue_changed".to_string(),
            model_id: None,
            model_name: None,
            error: None,
        },
    );

    let result = match restored {
        Ok(()) => {
            if change.restore_previous {
                let mut settings = get_settings(&app_handle);
                settings.model_before_cohere_nano = None;
                write_settings(&app_handle, settings);
            }
            Ok(())
        }
        Err(e) => {
            log::warn!(
                "Cohere Nano trial off, but no model could be selected: {}",
                e
            );
            Err(format!(
                "{TRIAL_NO_MODEL}: the Cohere Nano trial is off, but no model could be selected: {e}"
            ))
        }
    };
    drop(loading_guard);
    result
}

#[tauri::command]
#[specta::specta]
pub async fn get_current_model(app_handle: AppHandle) -> Result<String, String> {
    let settings = get_settings(&app_handle);
    Ok(settings.selected_model)
}

#[tauri::command]
#[specta::specta]
pub async fn get_transcription_model_status(
    transcription_manager: State<'_, Arc<TranscriptionManager>>,
) -> Result<Option<String>, String> {
    Ok(transcription_manager.get_current_model())
}

#[tauri::command]
#[specta::specta]
pub async fn is_model_loading(
    transcription_manager: State<'_, Arc<TranscriptionManager>>,
) -> Result<bool, String> {
    // Check if transcription manager has a loaded model
    let current_model = transcription_manager.get_current_model();
    Ok(current_model.is_none())
}

#[tauri::command]
#[specta::specta]
pub async fn has_any_models_available(
    model_manager: State<'_, Arc<ModelManager>>,
) -> Result<bool, String> {
    let models = model_manager.get_available_models();
    Ok(models.iter().any(|m| m.is_downloaded))
}

#[tauri::command]
#[specta::specta]
pub async fn has_any_models_or_downloads(
    model_manager: State<'_, Arc<ModelManager>>,
) -> Result<bool, String> {
    let models = model_manager.get_available_models();
    // Return true if any models are downloaded OR if any downloads are in progress
    Ok(models.iter().any(|m| m.is_downloaded))
}

#[tauri::command]
#[specta::specta]
pub async fn cancel_download(
    model_manager: State<'_, Arc<ModelManager>>,
    model_id: String,
) -> Result<(), String> {
    model_manager
        .cancel_download(&model_id)
        .map_err(|e| e.to_string())
}
