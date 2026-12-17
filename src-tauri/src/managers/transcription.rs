use crate::audio_toolkit::constants::WHISPER_SAMPLE_RATE;
use crate::audio_toolkit::{apply_custom_words, filter_transcription_output, long_audio};
use crate::managers::audio::AudioRecordingManager;
pub use crate::managers::loading_slot::LoadingGuard;
use crate::managers::loading_slot::LoadingSlot;
use crate::managers::model::{EngineType, ModelManager, COHERE_NANO_MODEL_ID};
use crate::managers::nano_trial;
use crate::settings::{
    get_settings, AppSettings, ModelUnloadTimeout, OrtAcceleratorSetting, WhisperAcceleratorSetting,
};
use anyhow::Result;
use log::{debug, error, info, warn};
use serde::Serialize;
use specta::Type;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, Emitter, Manager};
use transcribe_rs::{
    onnx::{
        canary::CanaryModel,
        cohere::CohereModel,
        gigaam::GigaAMModel,
        moonshine::{MoonshineModel, MoonshineVariant, StreamingModel},
        parakeet::{ParakeetModel, ParakeetParams, TimestampGranularity},
        sense_voice::{SenseVoiceModel, SenseVoiceParams},
        Quantization,
    },
    whisper_cpp::{WhisperEngine, WhisperInferenceParams},
    SpeechModel, TranscribeOptions,
};

#[derive(Clone, Debug, Serialize)]
pub struct ModelStateEvent {
    pub event_type: String,
    pub model_id: Option<String>,
    pub model_name: Option<String>,
    pub error: Option<String>,
}

enum LoadedEngine {
    Whisper(WhisperEngine),
    Parakeet(ParakeetModel),
    Moonshine(MoonshineModel),
    MoonshineStreaming(StreamingModel),
    SenseVoice(SenseVoiceModel),
    GigaAM(GigaAMModel),
    Canary(CanaryModel),
    Cohere(CohereModel),
    CohereNano(transcribe_cpp::Session),
}

#[derive(Clone)]
pub struct TranscriptionManager {
    engine: Arc<Mutex<Option<LoadedEngine>>>,
    model_manager: Arc<ModelManager>,
    app_handle: AppHandle,
    current_model_id: Arc<Mutex<Option<String>>>,
    last_activity: Arc<AtomicU64>,
    shutdown_signal: Arc<AtomicBool>,
    watcher_handle: Arc<Mutex<Option<thread::JoinHandle<()>>>>,
    loading: Arc<LoadingSlot>,
}

impl TranscriptionManager {
    pub fn new(app_handle: &AppHandle, model_manager: Arc<ModelManager>) -> Result<Self> {
        let manager = Self {
            engine: Arc::new(Mutex::new(None)),
            model_manager,
            app_handle: app_handle.clone(),
            current_model_id: Arc::new(Mutex::new(None)),
            last_activity: Arc::new(AtomicU64::new(Self::now_ms())),
            shutdown_signal: Arc::new(AtomicBool::new(false)),
            watcher_handle: Arc::new(Mutex::new(None)),
            loading: LoadingSlot::new(),
        };

        // Start the idle watcher
        {
            let app_handle_cloned = app_handle.clone();
            let manager_cloned = manager.clone();
            let shutdown_signal = manager.shutdown_signal.clone();
            let handle = thread::spawn(move || {
                debug!("Idle watcher thread started");
                while !shutdown_signal.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_secs(10)); // Check every 10 seconds

                    // Check shutdown signal again after sleep
                    if shutdown_signal.load(Ordering::Relaxed) {
                        break;
                    }

                    let settings = get_settings(&app_handle_cloned);
                    let timeout = settings.model_unload_timeout;

                    // Skip Immediately — that variant is handled by
                    // maybe_unload_immediately() after each transcription.
                    // Treating it as 0s here would unload the model mid-recording.
                    if timeout == ModelUnloadTimeout::Immediately {
                        continue;
                    }

                    // While recording, keep the idle timer fresh so the
                    // model is never unloaded mid-session.
                    let is_recording = app_handle_cloned
                        .try_state::<Arc<AudioRecordingManager>>()
                        .is_some_and(|a| a.is_recording());
                    if is_recording {
                        manager_cloned.touch_activity();
                        continue;
                    }

                    if let Some(limit_seconds) = timeout.to_seconds() {
                        let last = manager_cloned.last_activity.load(Ordering::Relaxed);
                        let now_ms = TranscriptionManager::now_ms();
                        let idle_ms = now_ms.saturating_sub(last);
                        let limit_ms = limit_seconds * 1000;

                        if idle_ms > limit_ms {
                            // idle -> unload
                            if manager_cloned.is_model_loaded() {
                                let unload_start = std::time::Instant::now();
                                info!(
                                    "Model idle for {}s (limit: {}s), unloading",
                                    idle_ms / 1000,
                                    limit_seconds
                                );
                                match manager_cloned.unload_model() {
                                    Ok(()) => {
                                        let unload_duration = unload_start.elapsed();
                                        info!(
                                            "Model unloaded due to inactivity (took {}ms)",
                                            unload_duration.as_millis()
                                        );
                                    }
                                    Err(e) => {
                                        error!("Failed to unload idle model: {}", e);
                                    }
                                }
                            }
                        }
                    }
                }
                debug!("Idle watcher thread shutting down gracefully");
            });
            *manager.watcher_handle.lock().unwrap() = Some(handle);
        }

        Ok(manager)
    }

    /// Lock the engine mutex, recovering from poison if a previous transcription panicked.
    fn lock_engine(&self) -> MutexGuard<'_, Option<LoadedEngine>> {
        self.engine.lock().unwrap_or_else(|poisoned| {
            warn!("Engine mutex was poisoned by a previous panic, recovering");
            poisoned.into_inner()
        })
    }

    pub fn is_model_loaded(&self) -> bool {
        let engine = self.lock_engine();
        engine.is_some()
    }

    /// Atomically check whether a model load is in progress and, if not, mark
    /// one as starting. Returns a [`LoadingGuard`] whose [`Drop`] impl will
    /// clear the flag and wake waiters. Returns `None` if a load is already in
    /// progress.
    pub fn try_start_loading(&self) -> Option<LoadingGuard> {
        self.loading.try_take()
    }

    /// The loading slot itself, for callers that wait for it (the Cohere Nano switch).
    pub fn loading_slot(&self) -> &Arc<LoadingSlot> {
        &self.loading
    }

    /// After the Cohere Nano trial is turned off: take Nano out of memory whatever
    /// model is selected; another resident engine stays. Returns whether Nano was
    /// evicted. The caller holds the loading slot, so no load can put it back.
    pub fn evict_cohere_nano_after(&self, change: &nano_trial::TrialChange) -> bool {
        let evicted = {
            let mut engine = self.lock_engine();
            nano_trial::evict_after_trial_change(change, &mut engine, |e| {
                matches!(e, LoadedEngine::CohereNano(_))
            })
        };
        let Some(evicted) = evicted else {
            return false;
        };
        drop(evicted);
        {
            let mut current = self.current_model_id.lock().unwrap();
            if current.as_deref() == Some(COHERE_NANO_MODEL_ID) {
                *current = None;
            }
        }
        info!("Cohere Nano trial turned off: Nano unloaded from memory");
        let _ = self.app_handle.emit(
            "model-state-changed",
            ModelStateEvent {
                event_type: "unloaded".to_string(),
                model_id: None,
                model_name: None,
                error: None,
            },
        );
        true
    }

    pub fn unload_model(&self) -> Result<()> {
        let unload_start = std::time::Instant::now();
        debug!("Starting to unload model");

        {
            let mut engine = self.lock_engine();
            // Dropping the engine frees all resources
            *engine = None;
        }
        {
            let mut current_model = self.current_model_id.lock().unwrap();
            *current_model = None;
        }

        // Emit unloaded event
        let _ = self.app_handle.emit(
            "model-state-changed",
            ModelStateEvent {
                event_type: "unloaded".to_string(),
                model_id: None,
                model_name: None,
                error: None,
            },
        );

        let unload_duration = unload_start.elapsed();
        debug!(
            "Model unloaded manually (took {}ms)",
            unload_duration.as_millis()
        );
        Ok(())
    }

    fn now_ms() -> u64 {
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
    }

    /// Reset the idle timer to now.
    fn touch_activity(&self) {
        self.last_activity.store(Self::now_ms(), Ordering::Relaxed);
    }

    /// Unloads the model immediately if the setting is enabled and the model is loaded
    pub fn maybe_unload_immediately(&self, context: &str) {
        let settings = get_settings(&self.app_handle);
        if settings.model_unload_timeout == ModelUnloadTimeout::Immediately
            && self.is_model_loaded()
        {
            info!("Immediately unloading model after {}", context);
            if let Err(e) = self.unload_model() {
                warn!("Failed to immediately unload model: {}", e);
            }
        }
    }

    pub fn load_model(&self, model_id: &str) -> Result<()> {
        let load_start = std::time::Instant::now();
        debug!("Starting to load model: {}", model_id);

        // Emit loading started event
        let _ = self.app_handle.emit(
            "model-state-changed",
            ModelStateEvent {
                event_type: "loading_started".to_string(),
                model_id: Some(model_id.to_string()),
                model_name: None,
                error: None,
            },
        );

        let model_info = self
            .model_manager
            .get_model_info(model_id)
            .ok_or_else(|| anyhow::anyhow!("Model not found: {}", model_id))?;

        if !model_info.is_downloaded {
            let error_msg = "Model not downloaded";
            let _ = self.app_handle.emit(
                "model-state-changed",
                ModelStateEvent {
                    event_type: "loading_failed".to_string(),
                    model_id: Some(model_id.to_string()),
                    model_name: Some(model_info.name.clone()),
                    error: Some(error_msg.to_string()),
                },
            );
            return Err(anyhow::anyhow!(error_msg));
        }

        let model_path = self.model_manager.get_model_path(model_id)?;

        // Create appropriate engine based on model type
        let emit_loading_failed = |error_msg: &str| {
            let _ = self.app_handle.emit(
                "model-state-changed",
                ModelStateEvent {
                    event_type: "loading_failed".to_string(),
                    model_id: Some(model_id.to_string()),
                    model_name: Some(model_info.name.clone()),
                    error: Some(error_msg.to_string()),
                },
            );
        };

        let loaded_engine = match model_info.engine_type {
            EngineType::Whisper => {
                let engine = WhisperEngine::load(&model_path).map_err(|e| {
                    let error_msg = format!("Failed to load whisper model {}: {}", model_id, e);
                    emit_loading_failed(&error_msg);
                    anyhow::anyhow!(error_msg)
                })?;
                LoadedEngine::Whisper(engine)
            }
            EngineType::Parakeet => {
                let engine =
                    ParakeetModel::load(&model_path, &Quantization::Int8).map_err(|e| {
                        let error_msg =
                            format!("Failed to load parakeet model {}: {}", model_id, e);
                        emit_loading_failed(&error_msg);
                        anyhow::anyhow!(error_msg)
                    })?;
                LoadedEngine::Parakeet(engine)
            }
            EngineType::Moonshine => {
                let engine = MoonshineModel::load(
                    &model_path,
                    MoonshineVariant::Base,
                    &Quantization::default(),
                )
                .map_err(|e| {
                    let error_msg = format!("Failed to load moonshine model {}: {}", model_id, e);
                    emit_loading_failed(&error_msg);
                    anyhow::anyhow!(error_msg)
                })?;
                LoadedEngine::Moonshine(engine)
            }
            EngineType::MoonshineStreaming => {
                let engine = StreamingModel::load(&model_path, 0, &Quantization::default())
                    .map_err(|e| {
                        let error_msg = format!(
                            "Failed to load moonshine streaming model {}: {}",
                            model_id, e
                        );
                        emit_loading_failed(&error_msg);
                        anyhow::anyhow!(error_msg)
                    })?;
                LoadedEngine::MoonshineStreaming(engine)
            }
            EngineType::SenseVoice => {
                let engine =
                    SenseVoiceModel::load(&model_path, &Quantization::Int8).map_err(|e| {
                        let error_msg =
                            format!("Failed to load SenseVoice model {}: {}", model_id, e);
                        emit_loading_failed(&error_msg);
                        anyhow::anyhow!(error_msg)
                    })?;
                LoadedEngine::SenseVoice(engine)
            }
            EngineType::GigaAM => {
                let engine = GigaAMModel::load(&model_path, &Quantization::Int8).map_err(|e| {
                    let error_msg = format!("Failed to load gigaam model {}: {}", model_id, e);
                    emit_loading_failed(&error_msg);
                    anyhow::anyhow!(error_msg)
                })?;
                LoadedEngine::GigaAM(engine)
            }
            EngineType::Canary => {
                let engine = CanaryModel::load(&model_path, &Quantization::Int8).map_err(|e| {
                    let error_msg = format!("Failed to load canary model {}: {}", model_id, e);
                    emit_loading_failed(&error_msg);
                    anyhow::anyhow!(error_msg)
                })?;
                LoadedEngine::Canary(engine)
            }
            EngineType::Cohere => {
                let engine = CohereModel::load(&model_path, &Quantization::Int8).map_err(|e| {
                    let error_msg = format!("Failed to load cohere model {}: {}", model_id, e);
                    emit_loading_failed(&error_msg);
                    anyhow::anyhow!(error_msg)
                })?;
                LoadedEngine::Cohere(engine)
            }
            EngineType::CohereNano => {
                static NATIVE_LOGS: std::sync::Once = std::sync::Once::new();
                NATIVE_LOGS.call_once(transcribe_cpp::init_logging);
                let session = transcribe_cpp::Model::load(&model_path)
                    .and_then(|model| model.session())
                    .map_err(|e| {
                        let error_msg =
                            format!("Failed to load Cohere Nano model {}: {}", model_id, e);
                        emit_loading_failed(&error_msg);
                        anyhow::anyhow!(error_msg)
                    })?;
                LoadedEngine::CohereNano(session)
            }
        };

        // Update the current engine and model ID. A Nano load that outlived the trial
        // (switched off meanwhile) drops its engine instead; the check runs under the
        // engine lock, which the switch-off takes after writing the setting.
        {
            let is_nano = matches!(loaded_engine, LoadedEngine::CohereNano(_));
            let mut engine = self.lock_engine();
            let allowed =
                !is_nano || nano_trial::engine_allowed(true, &get_settings(&self.app_handle));
            if !nano_trial::commit_engine(&mut *engine, loaded_engine, allowed) {
                drop(engine);
                let error_msg = "The Cohere Nano trial was turned off while Nano was loading";
                emit_loading_failed(error_msg);
                return Err(anyhow::anyhow!(error_msg));
            }
        }
        {
            let mut current_model = self.current_model_id.lock().unwrap();
            *current_model = Some(model_id.to_string());
        }

        // Reset idle timer so the watcher doesn't immediately unload a just-loaded model
        self.touch_activity();

        // Emit loading completed event
        let _ = self.app_handle.emit(
            "model-state-changed",
            ModelStateEvent {
                event_type: "loading_completed".to_string(),
                model_id: Some(model_id.to_string()),
                model_name: Some(model_info.name.clone()),
                error: None,
            },
        );

        let load_duration = load_start.elapsed();
        debug!(
            "Successfully loaded transcription model: {} (took {}ms)",
            model_id,
            load_duration.as_millis()
        );
        Ok(())
    }

    /// Kicks off the model loading in a background thread if it's not already loaded
    pub fn initiate_model_load(&self) {
        // The residency check runs under the slot's lock: the slot is marked busy
        // only when a load starts, so a model switch is not refused meanwhile.
        let Some(loading) = self.loading.try_take_if(|| !self.is_model_loaded()) else {
            return;
        };

        let self_clone = self.clone();
        thread::spawn(move || {
            let settings = get_settings(&self_clone.app_handle);
            if let Err(e) = self_clone.load_model(&settings.selected_model) {
                error!("Failed to load model: {}", e);
            }
            drop(loading);
        });
    }

    pub fn get_current_model(&self) -> Option<String> {
        let current_model = self.current_model_id.lock().unwrap();
        current_model.clone()
    }

    pub fn transcribe(&self, audio: Vec<f32>) -> Result<String> {
        #[cfg(debug_assertions)]
        if std::env::var("HANDY_FORCE_TRANSCRIPTION_FAILURE").is_ok() {
            return Err(anyhow::anyhow!(
                "Simulated transcription failure (HANDY_FORCE_TRANSCRIPTION_FAILURE)"
            ));
        }

        // Update last activity timestamp
        self.touch_activity();

        let st = std::time::Instant::now();

        debug!("Audio vector length: {}", audio.len());

        if audio.is_empty() {
            debug!("Empty audio vector");
            self.maybe_unload_immediately("empty audio");
            return Ok(String::new());
        }

        // Check if model is loaded, if not try to load it
        {
            // If the model is loading, wait for it to complete.
            self.loading.wait_idle();

            let engine_guard = self.lock_engine();
            if engine_guard.is_none() {
                return Err(anyhow::anyhow!("Model is not loaded for transcription."));
            }
        }

        // Get current settings for configuration
        let settings = get_settings(&self.app_handle);

        // Validate selected language against the model's supported languages.
        // If the language isn't supported, fall back to "auto" to prevent errors.
        let validated_language = if settings.selected_language == "auto" {
            "auto".to_string()
        } else {
            let is_supported = self
                .model_manager
                .get_model_info(&settings.selected_model)
                .map(|info| {
                    info.supported_languages.is_empty()
                        || info
                            .supported_languages
                            .contains(&settings.selected_language)
                })
                .unwrap_or(true);

            if is_supported {
                settings.selected_language.clone()
            } else {
                warn!(
                    "Language '{}' not supported by current model, falling back to auto-detect",
                    settings.selected_language
                );
                "auto".to_string()
            }
        };

        // Perform transcription with the appropriate engine.
        // We use catch_unwind to prevent engine panics from poisoning the mutex,
        // which would make the app hang indefinitely on subsequent operations.
        let result = {
            let mut engine_guard = self.lock_engine();

            // Take the engine out so we own it during transcription.
            // If the engine panics, we simply don't put it back (effectively unloading it)
            // instead of poisoning the mutex.
            let mut engine = match engine_guard.take() {
                Some(e) => e,
                None => {
                    return Err(anyhow::anyhow!(
                        "Model failed to load after auto-load attempt. Please check your model settings."
                    ));
                }
            };

            // Release the lock before transcribing — no mutex held during the engine call
            drop(engine_guard);

            let transcribe_result = catch_unwind(AssertUnwindSafe(|| -> Result<String> {
                transcribe_in_windows(&mut engine, &audio, &validated_language, &settings)
            }));

            match transcribe_result {
                Ok(inner_result) => {
                    // Success or normal error — put the engine back, unless it is Nano
                    // and Nano is no longer the selected model with its trial on (the
                    // trial was turned off, maybe on again, during the run): then it is
                    // dropped and whatever was loaded meanwhile stays.
                    let is_nano = matches!(engine, LoadedEngine::CohereNano(_));
                    let mut engine_guard = self.lock_engine();
                    let allowed = nano_trial::engine_returns_after_run(
                        is_nano,
                        &get_settings(&self.app_handle),
                    );
                    if !nano_trial::commit_engine(&mut *engine_guard, engine, allowed) {
                        drop(engine_guard);
                        info!(
                            "Cohere Nano is no longer the selected model or its trial is off: Nano is not kept after this run"
                        );
                        let mut current_model = self
                            .current_model_id
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        if current_model.as_deref() == Some(COHERE_NANO_MODEL_ID) {
                            *current_model = None;
                        }
                    }
                    inner_result?
                }
                Err(panic_payload) => {
                    // Engine panicked — do NOT put it back (it's in an unknown state).
                    // The engine is dropped here, effectively unloading it.
                    let panic_msg = if let Some(s) = panic_payload.downcast_ref::<&str>() {
                        s.to_string()
                    } else if let Some(s) = panic_payload.downcast_ref::<String>() {
                        s.clone()
                    } else {
                        "unknown panic".to_string()
                    };
                    error!(
                        "Transcription engine panicked: {}. Model has been unloaded.",
                        panic_msg
                    );

                    // Clear the model ID so it will be reloaded on next attempt
                    {
                        let mut current_model = self
                            .current_model_id
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        *current_model = None;
                    }

                    let _ = self.app_handle.emit(
                        "model-state-changed",
                        ModelStateEvent {
                            event_type: "unloaded".to_string(),
                            model_id: None,
                            model_name: None,
                            error: Some(format!("Engine panicked: {}", panic_msg)),
                        },
                    );

                    return Err(anyhow::anyhow!(
                        "Transcription engine panicked: {}. The model has been unloaded and will reload on next attempt.",
                        panic_msg
                    ));
                }
            }
        };

        // Apply word correction if custom words are configured.
        // Skip for Whisper models since custom words are already passed as initial_prompt.
        let is_whisper = self
            .model_manager
            .get_model_info(&settings.selected_model)
            .map(|info| matches!(info.engine_type, EngineType::Whisper))
            .unwrap_or(false);

        let corrected_result = if !settings.custom_words.is_empty() && !is_whisper {
            apply_custom_words(
                &result,
                &settings.custom_words,
                settings.word_correction_threshold,
            )
        } else {
            result
        };

        // Filter out filler words and hallucinations
        let filtered_result = filter_transcription_output(
            &corrected_result,
            &settings.app_language,
            &settings.custom_filler_words,
        );

        let et = std::time::Instant::now();
        let translation_note = if settings.translate_to_english {
            " (translated)"
        } else {
            ""
        };
        info!(
            "Transcription completed in {}ms{}",
            (et - st).as_millis(),
            translation_note
        );

        let final_result = crate::spoken_punctuation::apply(
            &filtered_result,
            &validated_language,
            output_is_translated(
                settings.translate_to_english,
                self.model_manager
                    .get_model_info(&settings.selected_model)
                    .map(|info| info.supports_translation),
            ),
        );

        if final_result.is_empty() {
            info!("Transcription result is empty");
        } else {
            info!(
                "Transcription result: {} chars",
                final_result.chars().count()
            );
            crate::debug_user_text!("Transcription result: {}", final_result);
        }

        self.maybe_unload_immediately("transcription");

        Ok(final_result)
    }
}

/// Whether the transcript came out in English because of "Translate to English".
/// The stored flag outlives a switch to a model that cannot translate (Turbo,
/// Parakeet, Cohere...), whose output stays in the spoken language.
fn output_is_translated(translate_setting: bool, model_supports_translation: Option<bool>) -> bool {
    translate_setting && model_supports_translation == Some(true)
}

impl LoadedEngine {
    /// The longest audio one call of this engine gets, or `None` to give it the whole
    /// recording. Measured on the shared test corpus (#82, #85): Parakeet V3 drifts
    /// into English on French past ~7 s windows, Moonshine rejects calls over 64 s and
    /// degrades at 60 s; streaming Moonshine and Canary silently stop decoding part way
    /// through a 73 s English recording (about half of its 248 words). SenseVoice
    /// handles it whole and Whisper windows internally; GigaAM and Cohere were not
    /// measured. Cohere Nano splits audio past 35 s itself, at quiet points.
    fn max_window_secs(&self) -> Option<f32> {
        match self {
            LoadedEngine::Parakeet(_) => Some(6.0),
            LoadedEngine::Moonshine(_)
            | LoadedEngine::MoonshineStreaming(_)
            | LoadedEngine::Canary(_) => Some(20.0),
            _ => None,
        }
    }
}

/// Transcribe `audio`, in pause-aligned windows when it is longer than the engine's
/// limit. A recording that fits in one window takes a single engine call, as before.
fn transcribe_in_windows(
    engine: &mut LoadedEngine,
    audio: &[f32],
    language: &str,
    settings: &AppSettings,
) -> Result<String> {
    let windows = engine
        .max_window_secs()
        .map(|max_secs| long_audio::plan_windows(audio, max_secs))
        .unwrap_or_default();
    if windows.len() <= 1 {
        return Ok(transcribe_once(engine, audio, language, settings)?.text);
    }

    info!(
        "Transcribing {:.1}s of audio in {} windows",
        audio.len() as f32 / WHISPER_SAMPLE_RATE as f32,
        windows.len()
    );
    let mut texts = Vec::with_capacity(windows.len());
    for (i, window) in windows.into_iter().enumerate() {
        let samples = &audio[window];
        if long_audio::is_silent(samples) {
            debug!("Window {} is silent, skipped", i);
            continue;
        }
        texts.push(transcribe_once(engine, samples, language, settings)?.text);
    }
    Ok(long_audio::join_texts(&texts))
}

/// One engine call on `audio`, with the engine's parameters for these settings.
fn transcribe_once(
    engine: &mut LoadedEngine,
    audio: &[f32],
    validated_language: &str,
    settings: &AppSettings,
) -> Result<transcribe_rs::TranscriptionResult> {
    match engine {
        LoadedEngine::Whisper(whisper_engine) => {
            let whisper_language = if validated_language == "auto" {
                None
            } else {
                let normalized =
                    if validated_language == "zh-Hans" || validated_language == "zh-Hant" {
                        "zh".to_string()
                    } else {
                        validated_language.to_string()
                    };
                Some(normalized)
            };

            let params = WhisperInferenceParams {
                language: whisper_language,
                translate: settings.translate_to_english,
                initial_prompt: if settings.custom_words.is_empty() {
                    None
                } else {
                    Some(settings.custom_words.join(", "))
                },
                ..Default::default()
            };

            whisper_engine
                .transcribe_with(audio, &params)
                .map_err(|e| anyhow::anyhow!("Whisper transcription failed: {}", e))
        }
        LoadedEngine::Parakeet(parakeet_engine) => {
            let params = ParakeetParams {
                timestamp_granularity: Some(TimestampGranularity::Segment),
                ..Default::default()
            };
            parakeet_engine
                .transcribe_with(audio, &params)
                .map_err(|e| anyhow::anyhow!("Parakeet transcription failed: {}", e))
        }
        LoadedEngine::Moonshine(moonshine_engine) => moonshine_engine
            .transcribe(audio, &TranscribeOptions::default())
            .map_err(|e| anyhow::anyhow!("Moonshine transcription failed: {}", e)),
        LoadedEngine::MoonshineStreaming(streaming_engine) => streaming_engine
            .transcribe(audio, &TranscribeOptions::default())
            .map_err(|e| anyhow::anyhow!("Moonshine streaming transcription failed: {}", e)),
        LoadedEngine::SenseVoice(sense_voice_engine) => {
            let language = match validated_language {
                "zh" | "zh-Hans" | "zh-Hant" => Some("zh".to_string()),
                "en" => Some("en".to_string()),
                "ja" => Some("ja".to_string()),
                "ko" => Some("ko".to_string()),
                "yue" => Some("yue".to_string()),
                _ => None,
            };
            let params = SenseVoiceParams {
                language,
                use_itn: Some(true),
            };
            sense_voice_engine
                .transcribe_with(audio, &params)
                .map_err(|e| anyhow::anyhow!("SenseVoice transcription failed: {}", e))
        }
        LoadedEngine::GigaAM(gigaam_engine) => gigaam_engine
            .transcribe(audio, &TranscribeOptions::default())
            .map_err(|e| anyhow::anyhow!("GigaAM transcription failed: {}", e)),
        LoadedEngine::Canary(canary_engine) => {
            let lang = if validated_language == "auto" {
                None
            } else {
                Some(validated_language.to_string())
            };
            let options = TranscribeOptions {
                language: lang,
                translate: settings.translate_to_english,
                ..Default::default()
            };
            canary_engine
                .transcribe(audio, &options)
                .map_err(|e| anyhow::anyhow!("Canary transcription failed: {}", e))
        }
        LoadedEngine::Cohere(cohere_engine) => {
            let lang = if validated_language == "auto" {
                None
            } else if validated_language == "zh-Hans" || validated_language == "zh-Hant" {
                Some("zh".to_string())
            } else {
                Some(validated_language.to_string())
            };
            let options = TranscribeOptions {
                language: lang,
                ..Default::default()
            };
            cohere_engine
                .transcribe(audio, &options)
                .map_err(|e| anyhow::anyhow!("Cohere transcription failed: {}", e))
        }
        LoadedEngine::CohereNano(session) => {
            let language = match validated_language {
                "auto" => None,
                "zh-Hans" | "zh-Hant" => Some("zh".to_string()),
                other => Some(other.to_string()),
            };
            let options = transcribe_cpp::RunOptions {
                language,
                ..Default::default()
            };
            let transcript = session
                .run(audio, &options)
                .map_err(|e| anyhow::anyhow!("Cohere Nano transcription failed: {}", e))?;
            let truncated = session.was_truncated();
            if truncated {
                warn!("Cohere Nano truncated its output (decode budget reached)");
            }
            Ok(transcribe_rs::TranscriptionResult {
                text: nano_trial::nano_output(transcript.text, truncated)?,
                segments: None,
            })
        }
    }
}

/// Apply the user's accelerator preferences to the transcribe-rs global atomics.
/// Called on startup and whenever the user changes the setting.
pub fn apply_accelerator_settings(app: &tauri::AppHandle) {
    use transcribe_rs::accel;

    let settings = get_settings(app);

    let whisper_pref = match settings.whisper_accelerator {
        WhisperAcceleratorSetting::Auto => accel::WhisperAccelerator::Auto,
        WhisperAcceleratorSetting::Cpu => accel::WhisperAccelerator::CpuOnly,
        WhisperAcceleratorSetting::Gpu => accel::WhisperAccelerator::Gpu,
    };
    accel::set_whisper_accelerator(whisper_pref);
    accel::set_whisper_gpu_device(settings.whisper_gpu_device);
    info!(
        "Whisper accelerator set to: {}, gpu_device: {}",
        whisper_pref,
        if settings.whisper_gpu_device == accel::GPU_DEVICE_AUTO {
            "auto".to_string()
        } else {
            settings.whisper_gpu_device.to_string()
        }
    );

    let ort_pref = match settings.ort_accelerator {
        OrtAcceleratorSetting::Auto => accel::OrtAccelerator::Auto,
        OrtAcceleratorSetting::Cpu => accel::OrtAccelerator::CpuOnly,
        OrtAcceleratorSetting::Cuda => accel::OrtAccelerator::Cuda,
        OrtAcceleratorSetting::DirectMl => accel::OrtAccelerator::DirectMl,
        OrtAcceleratorSetting::Rocm => accel::OrtAccelerator::Rocm,
    };
    accel::set_ort_accelerator(ort_pref);
    info!("ORT accelerator set to: {}", ort_pref);
}

#[derive(Serialize, Clone, Debug, Type)]
pub struct GpuDeviceOption {
    pub id: i32,
    pub name: String,
    pub total_vram_mb: usize,
}

static GPU_DEVICES: OnceLock<Vec<GpuDeviceOption>> = OnceLock::new();

fn cached_gpu_devices() -> &'static [GpuDeviceOption] {
    use transcribe_rs::whisper_cpp::gpu::list_gpu_devices;

    GPU_DEVICES.get_or_init(|| {
        // ggml's Vulkan backend uses FMA3 instructions internally.
        // On older CPUs without FMA3 (e.g. Sandy Bridge Xeons) this causes
        // a SIGILL crash that cannot be caught. Skip enumeration entirely
        // on those CPUs — GPU-accelerated whisper won't work there anyway.
        #[cfg(target_arch = "x86_64")]
        if !std::arch::is_x86_feature_detected!("fma") {
            warn!("CPU lacks FMA3 support — skipping GPU device enumeration");
            return Vec::new();
        }

        list_gpu_devices()
            .into_iter()
            .map(|d| GpuDeviceOption {
                id: d.id,
                name: d.name,
                total_vram_mb: d.total_vram / (1024 * 1024),
            })
            .collect()
    })
}

#[derive(Serialize, Clone, Debug, Type)]
pub struct AvailableAccelerators {
    pub whisper: Vec<String>,
    pub ort: Vec<String>,
    pub gpu_devices: Vec<GpuDeviceOption>,
}

/// Return which accelerators are compiled into this build.
pub fn get_available_accelerators() -> AvailableAccelerators {
    use transcribe_rs::accel::OrtAccelerator;

    let ort_options: Vec<String> = OrtAccelerator::available()
        .into_iter()
        .map(|a| a.to_string())
        .collect();

    let whisper_options = vec!["auto".to_string(), "cpu".to_string(), "gpu".to_string()];

    AvailableAccelerators {
        whisper: whisper_options,
        ort: ort_options,
        gpu_devices: cached_gpu_devices().to_vec(),
    }
}

impl Drop for TranscriptionManager {
    fn drop(&mut self) {
        // Skip shutdown unless this is the very last clone. TranscriptionManager
        // is cloned by initiate_model_load() and the watcher thread — those
        // clones dropping must not kill the watcher. The watcher thread holds
        // its own clone, so engine's strong_count is always >= 2 while the
        // watcher is alive. When it reaches 1, only this instance remains
        // and we can safely shut down.
        if Arc::strong_count(&self.engine) > 1 {
            return;
        }

        // Signal the watcher thread to shutdown
        self.shutdown_signal.store(true, Ordering::Relaxed);

        // Wait for the thread to finish gracefully
        if let Some(handle) = self.watcher_handle.lock().unwrap().take() {
            if let Err(e) = handle.join() {
                warn!("Failed to join idle watcher thread: {:?}", e);
            } else {
                debug!("Idle watcher thread joined successfully");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::output_is_translated;

    #[test]
    fn only_a_translating_model_turns_the_output_english() {
        assert!(output_is_translated(true, Some(true)));
        assert!(
            !output_is_translated(true, Some(false)),
            "Turbo, Parakeet, Cohere keep the spoken language"
        );
        assert!(!output_is_translated(true, None), "unknown model");
        assert!(!output_is_translated(false, Some(true)), "setting off");
    }
}
