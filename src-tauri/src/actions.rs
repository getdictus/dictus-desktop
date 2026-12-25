#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use crate::apple_intelligence;
use crate::audio_feedback::{self, play_feedback_sound, SoundType};
use crate::audio_toolkit::{
    is_microphone_access_denied, is_no_input_device_error, CapturedAudio, EmptyCapture,
};
use crate::exit::{PendingSave, PendingSaves, PENDING_SAVES};
use crate::managers::audio::{AudioRecordingManager, MuteSessionConfig, UNMUTE_MAX_WAIT};
use crate::managers::history::HistoryManager;
use crate::managers::transcription::TranscriptionManager;
use crate::settings::{get_settings, AppSettings, APPLE_INTELLIGENCE_PROVIDER_ID};
use crate::shortcut;
use crate::transcription_coordinator::CancelToken;
use crate::tray::{change_tray_icon, TrayIconState};
use crate::utils::{
    self, flash_error_overlay, show_processing_overlay, show_recording_overlay,
    show_transcribing_overlay, OverlayError,
};
use crate::{DictationCancel, TranscriptionCoordinator};
use ferrous_opencc::{config::BuiltinConfig, OpenCC};
use log::{debug, error, warn};
use once_cell::sync::Lazy;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::Manager;
use tauri::{AppHandle, Emitter};

#[derive(Clone, serde::Serialize)]
struct RecordingErrorEvent {
    error_type: String,
    detail: Option<String>,
}

/// Drop guard that notifies the [`TranscriptionCoordinator`] when the
/// transcription pipeline finishes — whether it completes normally or panics.
struct FinishGuard(AppHandle);
impl Drop for FinishGuard {
    fn drop(&mut self) {
        if let Some(c) = self.0.try_state::<TranscriptionCoordinator>() {
            c.notify_processing_finished();
        }
    }
}

/// Monotonic nonce so every staged temporary WAV file gets a unique name,
/// even when multiple dictations finish within the same second.
static NEXT_WAV_NONCE: AtomicU64 = AtomicU64::new(0);

/// A WAV staged in a uniquely owned temporary file inside `recordings_dir`.
///
/// The temporary file is removed automatically on `Drop` if it is never
/// published — including when writing or verification fails partway through,
/// when cancellation wins, or when a task panics. Only [`publish`] moves it
/// under a unique final `dictus-<ts>[-<n>].wav` name after the commit point.
struct StagedWav {
    dir: std::path::PathBuf,
    temp_path: Option<std::path::PathBuf>,
    timestamp_secs: i64,
    verified: bool,
}

impl StagedWav {
    fn empty(dir: std::path::PathBuf, timestamp_secs: i64) -> Self {
        Self {
            dir,
            temp_path: None,
            timestamp_secs,
            verified: false,
        }
    }

    fn stage(dir: &std::path::Path, timestamp_secs: i64, samples: &[f32]) -> Self {
        let sample_count = samples.len();
        Self::stage_with(dir, timestamp_secs, |path| {
            crate::audio_toolkit::save_wav_file(path, samples)
                .map_err(|e| format!("Failed to save WAV file: {e}"))?;
            crate::audio_toolkit::verify_wav_file(path, sample_count)
                .map_err(|e| format!("WAV verification failed: {e}"))
        })
    }

    fn stage_with(
        dir: &std::path::Path,
        timestamp_secs: i64,
        write_and_verify: impl FnOnce(&std::path::Path) -> Result<(), String>,
    ) -> Self {
        let pid = std::process::id();
        let temp_path = loop {
            let nonce = NEXT_WAV_NONCE.fetch_add(1, Ordering::Relaxed);
            let candidate = dir.join(format!(".dictus-tmp-{timestamp_secs}-{pid}-{nonce}.wav"));
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(_) => break candidate,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    error!("Failed to allocate staged WAV file: {}", e);
                    return Self::empty(dir.to_path_buf(), timestamp_secs);
                }
            }
        };

        // Construct the RAII guard *before* writing so partial writes or panics
        // always clean up the temporary file on drop.
        let mut staged = Self {
            dir: dir.to_path_buf(),
            temp_path: Some(temp_path),
            timestamp_secs,
            verified: false,
        };

        let result = write_and_verify(staged.temp_path.as_deref().unwrap());
        match result {
            Ok(()) => {
                staged.verified = true;
            }
            Err(e) => {
                error!("{}", e);
                staged.cleanup_temp();
            }
        }
        staged
    }

    fn cleanup_temp(&mut self) {
        if let Some(path) = self.temp_path.take() {
            if let Err(e) = std::fs::remove_file(&path) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    warn!("Failed to delete temporary recording: {}", e);
                }
            }
        }
    }

    /// Publishes the verified temporary WAV under a unique final filename in
    /// `recordings_dir`. Never truncates or overwrites an existing recording.
    fn publish(self) -> Option<String> {
        self.publish_with(|temp, target| std::fs::hard_link(temp, target))
    }

    /// Publishes the WAV and gives its name to `insert`, which adds the History
    /// row that owns it. `Err` from `insert` means that there is no row: the WAV
    /// is deleted, since nothing else ever would.
    fn publish_and_insert<T>(self, insert: impl FnOnce(String) -> anyhow::Result<T>) {
        let dir = self.dir.clone();
        if let Some(file_name) = self.publish() {
            let path = dir.join(&file_name);
            if let Err(err) = insert(file_name) {
                error!("Failed to save history entry: {}", err);
                if let Err(e) = std::fs::remove_file(&path) {
                    error!("Failed to delete the recording without an entry: {}", e);
                }
            }
        }
    }

    fn publish_with(
        mut self,
        hard_link: impl Fn(&std::path::Path, &std::path::Path) -> std::io::Result<()>,
    ) -> Option<String> {
        if !self.verified {
            self.cleanup_temp();
            return None;
        }
        let temp_path = self.temp_path.take()?;
        let mut suffix: u64 = 0;
        loop {
            let file_name = if suffix == 0 {
                format!("dictus-{}.wav", self.timestamp_secs)
            } else {
                format!("dictus-{}-{}.wav", self.timestamp_secs, suffix)
            };
            let final_path = self.dir.join(&file_name);
            // `hard_link` atomically refuses to overwrite an existing file on
            // macOS, Linux, and Windows.
            match hard_link(&temp_path, &final_path) {
                Ok(()) => {
                    if let Err(e) = std::fs::remove_file(&temp_path) {
                        if e.kind() != std::io::ErrorKind::NotFound {
                            warn!("Failed to remove staged WAV link: {}", e);
                        }
                    }
                    return Some(file_name);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    suffix += 1;
                    continue;
                }
                Err(_) => {
                    // Fallback for filesystems without hard links (e.g. FAT/FUSE).
                    // Creating the file reserves the name: it fails if the file
                    // exists, so the rename only ever replaces our own empty file.
                    let reserved = std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&final_path);
                    match reserved {
                        Ok(_) => {}
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                            suffix += 1;
                            continue;
                        }
                        Err(e) => {
                            error!("Failed to publish staged WAV file: {}", e);
                            self.temp_path = Some(temp_path);
                            return None;
                        }
                    }
                    match std::fs::rename(&temp_path, &final_path) {
                        Ok(()) => return Some(file_name),
                        Err(e) => {
                            error!("Failed to publish staged WAV file: {}", e);
                            let _ = std::fs::remove_file(&final_path);
                            self.temp_path = Some(temp_path);
                            return None;
                        }
                    }
                }
            }
        }
    }

    fn discard(mut self) {
        self.cleanup_temp();
    }
}

impl Drop for StagedWav {
    fn drop(&mut self) {
        self.cleanup_temp();
    }
}

/// Shows the processing overlay unless cancelled, and immediately re-hides if
/// cancellation raced with the show — ensuring cancel wins in either order
/// without holding a lock across UI/main-thread calls (#137).
fn transition_to_processing_overlay(
    is_cancelled: impl Fn() -> bool,
    show: impl FnOnce(),
    hide: impl FnOnce(),
) {
    if is_cancelled() {
        return;
    }
    show();
    if is_cancelled() {
        hide();
    }
}

/// Whether the End feedback cue should play for a paste report (#137, #143).
/// Only an actual insertion plays the cue (`PasteMethod::None`, including
/// clipboard-only, and insertion errors stay silent); follow-up errors after a
/// successful insertion still count as inserted.
fn should_queue_end_sound(paste_result: &Result<utils::PasteReport, String>) -> bool {
    matches!(
        paste_result,
        Ok(utils::PasteReport {
            outcome: utils::PasteOutcome::Inserted,
            ..
        })
    )
}

enum EndSound {
    None,
    Queued,
    /// Plays from this thread once the system audio is back. Only tests join it.
    #[cfg_attr(not(test), allow(dead_code))]
    Waiting(std::thread::JoinHandle<()>),
}

/// Pastes, then plays the end sound if text was inserted. If the system audio is
/// still muted, only the sound waits, on its own thread. Either way it is dropped
/// once a new dictation has started. `play` returns whether a sound was queued.
fn paste_then_end_sound(
    paste: impl FnOnce() -> Result<utils::PasteReport, String>,
    wait_unmuted: impl Fn(Duration) -> bool + Send + 'static,
    is_current: impl Fn() -> bool + Send + 'static,
    play: impl FnOnce() -> bool + Send + 'static,
) -> EndSound {
    if !should_queue_end_sound(&paste()) {
        return EndSound::None;
    }
    if wait_unmuted(Duration::ZERO) {
        return if is_current() && play() {
            EndSound::Queued
        } else {
            EndSound::None
        };
    }
    EndSound::Waiting(std::thread::spawn(move || {
        let unmuted = wait_unmuted(UNMUTE_MAX_WAIT);
        if !unmuted || !is_current() || !play() {
            debug!("End sound dropped (system audio back: {unmuted})");
        }
    }))
}

/// Whether the user must be told that the text went nowhere: the paste failed,
/// or nothing was to be pasted and the clipboard copy failed (#143 review).
fn should_report_paste_error(paste_result: &Result<utils::PasteReport, String>) -> bool {
    matches!(
        paste_result,
        Err(_)
            | Ok(utils::PasteReport {
                outcome: utils::PasteOutcome::Skipped,
                follow_up_error: Some(_),
            })
    )
}

/// Single commit point helper: hands `payload` exclusively to `on_commit` if
/// `token.try_commit()` wins, or to `on_discard` if cancellation already won.
fn commit_or_discard_with<T>(
    token: &CancelToken,
    payload: T,
    on_commit: impl FnOnce(T),
    on_discard: impl FnOnce(T),
) -> bool {
    if token.try_commit() {
        on_commit(payload);
        true
    } else {
        on_discard(payload);
        false
    }
}

/// [`commit_or_discard_with`], unless the app is exiting: then nothing may commit
/// any more, `payload` goes to `on_discard`, and `on_refused` brings the UI back
/// to idle, which a cancel would have done.
fn commit_unless_exiting<'a, T>(
    saves: &'a PendingSaves,
    token: &CancelToken,
    payload: T,
    on_commit: impl FnOnce(T, PendingSave<'a>),
    on_discard: impl FnOnce(T),
    on_refused: impl FnOnce(),
) -> bool {
    let Some(saving) = saves.begin() else {
        on_discard(payload);
        on_refused();
        return false;
    };
    commit_or_discard_with(token, payload, |p| on_commit(p, saving), on_discard)
}

/// Brings the UI back to idle after a commit refused because the app is exiting:
/// it may go on running if an update does not install. On its own thread, since
/// the tray icon waits for the main thread, which the exit keeps busy.
fn reset_ui_after_refusal(app: &AppHandle, session: u64) {
    debug!("Dictation discarded: the app is exiting");
    let app = app.clone();
    std::thread::spawn(move || {
        if RECORDING_SESSION.load(Ordering::SeqCst) == session {
            utils::hide_recording_overlay(&app);
            change_tray_icon(&app, TrayIconState::Idle);
        }
    });
}

/// Dispatches `payload` to the paste executor (`dispatch`). If `dispatch`
/// rejects the job (for example, the Linux paste thread failed to start or
/// `run_on_main_thread` failed), recovers `payload` from the shared slot and
/// calls `on_dispatch_failed` so the caller applies the same commit/discard
/// decision instead of losing History or leaking the staged WAV.
fn dispatch_paste_or_recover<P, E>(
    payload: P,
    dispatch: impl FnOnce(Box<dyn FnOnce() + Send>) -> Result<(), E>,
    run_job: impl FnOnce(P) + Send + 'static,
    on_dispatch_failed: impl FnOnce(P, E),
) where
    P: Send + 'static,
{
    let slot = Arc::new(Mutex::new(Some(payload)));
    let job_slot = Arc::clone(&slot);
    let job: Box<dyn FnOnce() + Send> = Box::new(move || {
        if let Some(payload) = job_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
            run_job(payload);
        }
    });
    if let Err(err) = dispatch(job) {
        if let Some(payload) = slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
            on_dispatch_failed(payload, err);
        }
    }
}

/// History entry and staged WAV awaiting the single cancel / commit decision.
/// Published and persisted only if commit wins; otherwise the temporary WAV is
/// removed and nothing is written to History (#137, #143).
struct PendingHistory {
    hm: Arc<HistoryManager>,
    staged_wav: StagedWav,
    transcription: String,
    post_process: bool,
    post_processed_text: Option<String>,
    post_process_prompt: Option<String>,
    sample_count: usize,
}

impl PendingHistory {
    /// `_saving` tells a clean exit to wait for this save.
    fn save(self, _saving: PendingSave<'_>) {
        self.staged_wav.publish_and_insert(|file_name| {
            self.hm.save_entry(
                file_name,
                self.transcription,
                self.post_process,
                self.post_processed_text,
                self.post_process_prompt,
                Some(crate::file_transcription::duration_ms_for_samples(
                    self.sample_count,
                )),
            )
        });
    }

    fn discard(self) {
        self.staged_wav.discard();
    }
}

/// Counts recording starts. A paste that finishes after a newer recording
/// started leaves the overlay and tray icon to that recording.
static RECORDING_SESSION: AtomicU64 = AtomicU64::new(0);

/// Runs pastes one at a time and in order, off the main thread. The next
/// recording's start waits on the main thread (the tray icon update), so a
/// paste typed there kept the microphone closed until it ended (#95).
#[cfg(target_os = "linux")]
fn queue_paste(job: Box<dyn FnOnce() + Send>) -> Result<(), &'static str> {
    type Job = Box<dyn FnOnce() + Send>;
    static QUEUE: std::sync::OnceLock<std::sync::mpsc::Sender<Job>> = std::sync::OnceLock::new();
    let queue = QUEUE.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        let spawned = std::thread::Builder::new()
            .name("paste".into())
            .spawn(move || {
                for job in rx {
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).is_err() {
                        error!("Paste job panicked");
                    }
                }
            });
        if let Err(e) = spawned {
            error!("Failed to start the paste thread: {e}");
        }
        tx
    });
    queue.send(job).map_err(|_| "paste thread is not running")
}

// Shortcut Action Trait
pub trait ShortcutAction: Send + Sync {
    fn start(&self, app: &AppHandle, binding_id: &str, shortcut_str: &str);
    fn stop(&self, app: &AppHandle, binding_id: &str, shortcut_str: &str);
}

// Transcribe Action
/// How long after the start sound's last sample the microphone input is still
/// discarded: the output device's latency, longest on Bluetooth.
const START_SOUND_OUTPUT_LATENCY: Duration = Duration::from_millis(150);

/// How long the recording pill waits at the press for the feedback output to
/// open, so the pill and the start sound come together. Opening took about
/// 200 ms on a Mac; past this wait the pill shows without the start sound
/// rather than look like the press did nothing.
const START_FEEDBACK_MAX_WAIT: Duration = Duration::from_millis(300);

/// The press whose recording pill (and start sound) is still to be shown. The
/// pill waits for the feedback output, so a stop, a cancel or a failed start
/// can come first: it clears this, and the late show is dropped instead of
/// replacing their overlay. Shows and clears run under the lock.
static PENDING_START: Mutex<Option<u64>> = Mutex::new(None);
static NEXT_START: AtomicU64 = AtomicU64::new(0);

fn pending_start() -> MutexGuard<'static, Option<u64>> {
    PENDING_START.lock().unwrap_or_else(|e| e.into_inner())
}

fn begin_start_feedback() -> u64 {
    let id = NEXT_START.fetch_add(1, Ordering::SeqCst);
    *pending_start() = Some(id);
    id
}

/// Runs `show` if press `id` is still pending.
fn show_start_feedback<T>(id: u64, show: impl FnOnce() -> T) -> Option<T> {
    let mut pending = pending_start();
    if *pending != Some(id) {
        return None;
    }
    *pending = None;
    Some(show())
}

/// Drops a recording pill not shown yet. Call before showing another overlay
/// state or hiding it.
pub(crate) fn cancel_start_feedback() {
    *pending_start() = None;
}

struct TranscribeAction {
    post_process: bool,
}

// Smart Mode Action
pub(crate) struct SmartModeAction {
    pub mode_id: String,
}

/// Field name for structured output JSON schema
const TRANSCRIPTION_FIELD: &str = "transcription";

/// Strip invisible Unicode characters that some LLMs may insert
fn strip_invisible_chars(s: &str) -> String {
    s.replace(['\u{200B}', '\u{200C}', '\u{200D}', '\u{FEFF}'], "")
}

/// Build a system prompt from the user's prompt template.
/// Removes `${output}` placeholder since the transcription is sent as the user message.
///
/// Also appends an explicit output-language directive derived from the input
/// text. Small LLMs tend to answer in the language of the (English) instructions
/// and ignore a "preserve the language" hint; naming the detected language
/// explicitly is far more reliable. The directive defers to prompts that
/// explicitly request translation / a specific language (e.g. a custom mode).
fn build_system_prompt(prompt_template: &str, transcription: &str) -> String {
    let base = prompt_template.replace("${output}", "").trim().to_string();
    match language_directive(transcription) {
        // Directive goes FIRST, as a top-level instruction. Appending it after
        // the base lands it next to the trailing "Text:"/"Transcript:" label, so
        // the model treats it as content and echoes it into the output.
        Some(directive) => format!("{}\n\n{}", directive, base),
        None => base,
    }
}

/// An explicit output-language directive derived from the input text, or `None`
/// when the language can't be detected reliably. Defers to prompts that
/// explicitly request translation / a specific language.
fn language_directive(transcription: &str) -> Option<String> {
    detect_language_name(transcription).map(|lang| {
        format!(
            "Write your entire response in {} (the language of the text being processed), unless the task explicitly asks you to translate or to use another language. Do not mention, repeat, or include this instruction in your output.",
            lang
        )
    })
}

/// Human-readable English name of the input text's detected language (e.g.
/// "French"), or `None` when the text is too short to detect reliably.
fn detect_language_name(text: &str) -> Option<String> {
    if text.trim().chars().count() < 8 {
        return None;
    }
    whatlang::detect(text).map(|info| info.lang().eng_name().to_string())
}

/// Run the inference pipeline with an explicit prompt string.
///
/// This is the shared engine behind both the active-selection path
/// (`post_process_transcription`) and the smart-mode override path
/// (`process_transcription_output` with `mode_id_override`).
/// It receives a resolved `prompt` (already looked up by the caller) and
/// executes it against the configured provider / embedded engine.
///
/// When `cancel` is provided:
/// - Embedded LLM loading and inference are awaited to completion (never
///   detached via `select!`), while `run_inference` checks `cancel` between
///   tokens and exits early, keeping the pipeline busy until the blocking
///   thread exits (#137).
/// - Cloud HTTP requests are wrapped in `cancel.run(...)` so they abort
///   immediately on cancel.
async fn post_process_with_prompt(
    app: &AppHandle,
    settings: &AppSettings,
    transcription: &str,
    prompt: &str,
    cancel: Option<&CancelToken>,
) -> Option<String> {
    if cancel.is_some_and(CancelToken::is_cancelled) {
        return None;
    }

    if prompt.trim().is_empty() {
        debug!("post_process_with_prompt: prompt is empty, skipping");
        return None;
    }

    // Handle the embedded (local LLM) provider before the HTTP provider lookup.
    // "embedded" is not in post_process_providers and has no base_url, model, or api key.
    if settings.post_process_provider_id == "embedded" {
        use std::sync::Arc;
        let llm_manager = app.state::<Arc<crate::managers::llm::LlmManager>>();

        // Load the active model on demand if not already loaded. Awaited directly
        // so its blocking load cannot be orphaned on cancel.
        if !llm_manager.is_model_loaded() {
            if let Some(active_id) = &settings.active_llm_model_id {
                if let Err(e) = llm_manager.load_model(active_id).await {
                    log::error!("Embedded LLM failed to load model '{}': {}", active_id, e);
                    return None;
                }
            } else {
                debug!("Embedded provider selected but no active LLM model is set");
                return None;
            }
        }

        if cancel.is_some_and(CancelToken::is_cancelled) {
            return None;
        }

        let system_prompt = build_system_prompt(prompt, transcription);
        let full_prompt = format!("{}\n\n{}", system_prompt, transcription);
        return match llm_manager.run_inference(full_prompt, cancel).await {
            Ok(Some(result)) => {
                let result = strip_invisible_chars(&result);
                if result.trim().is_empty() {
                    None
                } else {
                    debug!(
                        "Embedded LLM post-processing succeeded. Output length: {} chars",
                        result.len()
                    );
                    Some(result)
                }
            }
            Ok(None) => None,
            Err(e) => {
                log::error!("Embedded LLM inference failed: {}", e);
                None
            }
        };
    }

    let provider = match settings.active_post_process_provider().cloned() {
        Some(provider) => provider,
        None => {
            debug!("Post-processing enabled but no provider is selected");
            return None;
        }
    };

    let model = settings
        .post_process_models
        .get(&provider.id)
        .cloned()
        .unwrap_or_default();

    if model.trim().is_empty() {
        debug!(
            "Post-processing skipped because provider '{}' has no model configured",
            provider.id
        );
        return None;
    }

    debug!(
        "Starting LLM post-processing with provider '{}' (model: {})",
        provider.id, model
    );

    let api_key = settings
        .post_process_api_keys
        .get(&provider.id)
        .cloned()
        .unwrap_or_default();

    // Disable reasoning for providers where post-processing rarely benefits from it.
    // - custom: top-level reasoning_effort (works for local OpenAI-compat servers)
    // - openrouter: nested reasoning object; exclude:true also keeps reasoning text
    //   out of the response so it can't pollute structured-output JSON parsing
    let (reasoning_effort, reasoning) = match provider.id.as_str() {
        "custom" => (Some("none".to_string()), None),
        "openrouter" => (
            None,
            Some(crate::llm_client::ReasoningConfig {
                effort: Some("none".to_string()),
                exclude: Some(true),
            }),
        ),
        _ => (None, None),
    };

    if provider.supports_structured_output {
        debug!("Using structured outputs for provider '{}'", provider.id);

        let system_prompt = build_system_prompt(prompt, transcription);
        let user_content = transcription.to_string();

        // Handle Apple Intelligence separately since it uses native Swift APIs
        if provider.id == APPLE_INTELLIGENCE_PROVIDER_ID {
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            {
                if !apple_intelligence::check_apple_intelligence_availability() {
                    debug!(
                        "Apple Intelligence selected but not currently available on this device"
                    );
                    return None;
                }

                // Apple Intelligence "model" is a provider label ("Apple Intelligence"),
                // not a word cap. Never truncate smart-mode output by word count.
                // (debug: engine-persist-apple-truncation.md)
                let token_limit: i32 = 0;
                return match apple_intelligence::process_text_with_system_prompt(
                    &system_prompt,
                    &user_content,
                    token_limit,
                ) {
                    Ok(result) => {
                        if result.trim().is_empty() {
                            debug!("Apple Intelligence returned an empty response");
                            None
                        } else {
                            let result = strip_invisible_chars(&result);
                            debug!(
                                "Apple Intelligence post-processing succeeded. Output length: {} chars",
                                result.len()
                            );
                            Some(result)
                        }
                    }
                    Err(err) => {
                        error!("Apple Intelligence post-processing failed: {}", err);
                        None
                    }
                };
            }

            #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
            {
                debug!("Apple Intelligence provider selected on unsupported platform");
                return None;
            }
        }

        // Define JSON schema for transcription output
        let json_schema = serde_json::json!({
            "type": "object",
            "properties": {
                (TRANSCRIPTION_FIELD): {
                    "type": "string",
                    "description": "The cleaned and processed transcription text"
                }
            },
            "required": [TRANSCRIPTION_FIELD],
            "additionalProperties": false
        });

        let structured_fut = crate::llm_client::send_chat_completion_with_schema(
            crate::llm_client::ChatCompletionParams {
                provider: provider.clone(),
                api_key: api_key.clone(),
                model: model.clone(),
                user_content,
                system_prompt: Some(system_prompt),
                json_schema: Some(json_schema),
                reasoning_effort: reasoning_effort.clone(),
                reasoning: reasoning.clone(),
            },
        );
        let structured_result = match cancel {
            Some(c) => match c.run(structured_fut).await {
                Some(res) => res,
                None => return None,
            },
            None => structured_fut.await,
        };
        match structured_result {
            Ok(Some(content)) => {
                // Parse the JSON response to extract the transcription field
                match serde_json::from_str::<serde_json::Value>(&content) {
                    Ok(json) => {
                        if let Some(transcription_value) =
                            json.get(TRANSCRIPTION_FIELD).and_then(|t| t.as_str())
                        {
                            let result = strip_invisible_chars(transcription_value);
                            debug!(
                                "Structured output post-processing succeeded for provider '{}'. Output length: {} chars",
                                provider.id,
                                result.len()
                            );
                            return Some(result);
                        } else {
                            error!("Structured output response missing 'transcription' field");
                            return Some(strip_invisible_chars(&content));
                        }
                    }
                    Err(e) => {
                        error!(
                            "Failed to parse structured output JSON: {}. Returning raw content.",
                            e
                        );
                        return Some(strip_invisible_chars(&content));
                    }
                }
            }
            Ok(None) => {
                error!("LLM API response has no content");
                return None;
            }
            Err(e) => {
                warn!(
                    "Structured output failed for provider '{}': {}. Falling back to legacy mode.",
                    provider.id, e
                );
                // Fall through to legacy mode below
            }
        }
    }

    // Legacy mode: Replace ${output} variable in the prompt with the actual text
    let mut processed_prompt = prompt.replace("${output}", transcription);
    if let Some(directive) = language_directive(transcription) {
        processed_prompt = format!("{}\n\n{}", directive, processed_prompt);
    }
    debug!("Processed prompt length: {} chars", processed_prompt.len());

    if cancel.is_some_and(CancelToken::is_cancelled) {
        return None;
    }

    let legacy_fut = crate::llm_client::send_chat_completion(
        &provider,
        api_key,
        &model,
        processed_prompt,
        reasoning_effort,
        reasoning,
    );
    let legacy_result = match cancel {
        Some(c) => match c.run(legacy_fut).await {
            Some(res) => res,
            None => return None,
        },
        None => legacy_fut.await,
    };
    match legacy_result {
        Ok(Some(content)) => {
            let content = strip_invisible_chars(&content);
            debug!(
                "LLM post-processing succeeded for provider '{}'. Output length: {} chars",
                provider.id,
                content.len()
            );
            Some(content)
        }
        Ok(None) => {
            error!("LLM API response has no content");
            None
        }
        Err(e) => {
            error!(
                "LLM post-processing failed for provider '{}': {}. Falling back to original transcription.",
                provider.id,
                e
            );
            None
        }
    }
}

/// Resolve the active selected prompt from settings, then run inference.
/// This is the existing post-processing path for the standard shortcut.
async fn post_process_transcription(
    app: &AppHandle,
    settings: &AppSettings,
    transcription: &str,
    cancel: Option<&CancelToken>,
) -> Option<String> {
    // Handle the embedded provider prompt resolution separately (same lookup as HTTP path below).
    if settings.post_process_provider_id == "embedded" {
        let selected_prompt_id = match &settings.post_process_selected_prompt_id {
            Some(id) => id.clone(),
            None => {
                debug!("Embedded post-processing skipped: no prompt selected");
                return None;
            }
        };
        let prompt = match settings
            .post_process_prompts
            .iter()
            .find(|p| p.id == selected_prompt_id)
        {
            Some(p) => p.prompt.clone(),
            None => {
                debug!(
                    "Embedded post-processing skipped: prompt '{}' not found",
                    selected_prompt_id
                );
                return None;
            }
        };
        return post_process_with_prompt(app, settings, transcription, &prompt, cancel).await;
    }

    let selected_prompt_id = match &settings.post_process_selected_prompt_id {
        Some(id) => id.clone(),
        None => {
            debug!("Post-processing skipped because no prompt is selected");
            return None;
        }
    };

    let prompt = match settings
        .post_process_prompts
        .iter()
        .find(|prompt| prompt.id == selected_prompt_id)
    {
        Some(prompt) => prompt.prompt.clone(),
        None => {
            debug!(
                "Post-processing skipped because prompt '{}' was not found",
                selected_prompt_id
            );
            return None;
        }
    };

    post_process_with_prompt(app, settings, transcription, &prompt, cancel).await
}

async fn maybe_convert_chinese_variant(
    settings: &AppSettings,
    transcription: &str,
) -> Option<String> {
    // Check if language is set to Simplified or Traditional Chinese
    let is_simplified = settings.selected_language == "zh-Hans";
    let is_traditional = settings.selected_language == "zh-Hant";

    if !is_simplified && !is_traditional {
        debug!("selected_language is not Simplified or Traditional Chinese; skipping translation");
        return None;
    }

    debug!(
        "Starting Chinese translation using OpenCC for language: {}",
        settings.selected_language
    );

    // Use OpenCC to convert based on selected language
    let config = if is_simplified {
        // Convert Traditional Chinese to Simplified Chinese
        BuiltinConfig::Tw2sp
    } else {
        // Convert Simplified Chinese to Traditional Chinese
        BuiltinConfig::S2tw
    };

    match OpenCC::from_config(config) {
        Ok(converter) => {
            let converted = converter.convert(transcription);
            debug!(
                "OpenCC translation completed. Input length: {}, Output length: {}",
                transcription.len(),
                converted.len()
            );
            Some(converted)
        }
        Err(e) => {
            error!("Failed to initialize OpenCC converter: {}. Falling back to original transcription.", e);
            None
        }
    }
}

pub(crate) struct ProcessedTranscription {
    pub final_text: String,
    pub post_processed_text: Option<String>,
    pub post_process_prompt: Option<String>,
    /// True when post-processing was requested but produced no output (no usable
    /// provider / model — e.g. no LLM configured). Applies to both Rewrite and
    /// Translation smart modes and the standard active-prompt path. The caller
    /// still pastes the original transcription (so the user doesn't lose what
    /// they said) and surfaces a hint in the overlay.
    pub post_process_failed: bool,
}

pub(crate) async fn process_transcription_output(
    app: &AppHandle,
    transcription: &str,
    post_process: bool,
    mode_id_override: Option<&str>,
) -> ProcessedTranscription {
    process_transcription_output_cancellable(
        app,
        transcription,
        post_process,
        mode_id_override,
        None,
    )
    .await
    .expect("uncancellable post-processing always returns Some")
}

async fn process_transcription_output_cancellable(
    app: &AppHandle,
    transcription: &str,
    post_process: bool,
    mode_id_override: Option<&str>,
    cancel: Option<&CancelToken>,
) -> Option<ProcessedTranscription> {
    let settings = get_settings(app);
    let mut final_text = transcription.to_string();
    let mut post_processed_text: Option<String> = None;
    let mut post_process_prompt: Option<String> = None;
    let mut post_process_failed = false;

    if let Some(converted_text) = maybe_convert_chinese_variant(&settings, transcription).await {
        final_text = converted_text;
    }

    if cancel.is_some_and(CancelToken::is_cancelled) {
        return None;
    }

    // Nothing was said, or only hesitations: a model given an empty text would make one up.
    if post_process && !final_text.trim().is_empty() {
        if let Some(mode_id) = mode_id_override {
            // Smart mode path: branch on kind.
            match resolve_mode_prompt(&settings, mode_id) {
                Some((_mode, prompt)) => {
                    // Rewrite kind: run inference with the mode's explicit prompt.
                    match post_process_with_prompt(app, &settings, &final_text, &prompt, cancel)
                        .await
                    {
                        Some(processed_text) => {
                            post_processed_text = Some(processed_text.clone());
                            final_text = processed_text;
                            post_process_prompt = Some(prompt);
                        }
                        None => {
                            if cancel.is_some_and(CancelToken::is_cancelled) {
                                return None;
                            }
                            // No usable provider / model (e.g. no LLM configured).
                            // Keep the original transcription and flag the failure so
                            // the caller shows a hint pill.
                            log::warn!(
                                "Rewrite mode '{}' produced no output (no usable provider?)",
                                mode_id
                            );
                            post_process_failed = true;
                            let _ = app.emit("post-process-error", ());
                        }
                    }
                }
                None => {
                    // Translation kind: route through the active post-processing
                    // provider (Apple Intelligence, cloud, or embedded LLM) via a
                    // generated "translate to X" prompt.
                    let mode = settings.smart_modes.iter().find(|m| m.id == mode_id);
                    if let Some(mode) = mode {
                        if mode.kind == crate::settings::SmartModeKind::Translation {
                            match run_translation(app, &settings, &final_text, mode, cancel).await {
                                Some(translated) => {
                                    post_processed_text = Some(translated.clone());
                                    final_text = translated;
                                }
                                None => {
                                    if cancel.is_some_and(CancelToken::is_cancelled) {
                                        return None;
                                    }
                                    // No usable provider / model: keep the original
                                    // transcription and flag the failure so the caller
                                    // surfaces a hint pill (+ in-app toast) rather than
                                    // silently pasting untranslated text.
                                    log::warn!(
                                        "Translation mode '{}' produced no output (no usable provider?)",
                                        mode.id
                                    );
                                    post_process_failed = true;
                                    let _ = app.emit("post-process-error", ());
                                }
                            }
                        }
                    }
                    // else: unknown mode id — leave text unchanged (no-op).
                }
            }
        } else {
            // Standard path: use active selected prompt (existing behavior).
            // Note: a `None` here can also mean "no prompt selected", not just
            // "no usable model", so we don't flag it as a post-process failure
            // (that hint is reserved for smart modes, which always carry a prompt).
            if let Some(processed_text) =
                post_process_transcription(app, &settings, &final_text, cancel).await
            {
                post_processed_text = Some(processed_text.clone());
                final_text = processed_text;

                if let Some(prompt_id) = &settings.post_process_selected_prompt_id {
                    if let Some(prompt) = settings
                        .post_process_prompts
                        .iter()
                        .find(|prompt| &prompt.id == prompt_id)
                    {
                        post_process_prompt = Some(prompt.prompt.clone());
                    }
                }
            } else if cancel.is_some_and(CancelToken::is_cancelled) {
                return None;
            }
        }
    } else if final_text != transcription {
        post_processed_text = Some(final_text.clone());
    }

    if cancel.is_some_and(CancelToken::is_cancelled) {
        return None;
    }

    Some(ProcessedTranscription {
        final_text,
        post_processed_text,
        post_process_prompt,
        post_process_failed,
    })
}

impl ShortcutAction for TranscribeAction {
    fn start(&self, app: &AppHandle, binding_id: &str, _shortcut_str: &str) {
        let start_time = Instant::now();
        debug!("TranscribeAction::start called for binding: {}", binding_id);
        let session = RECORDING_SESSION.fetch_add(1, Ordering::SeqCst) + 1;

        // Load model in the background
        let tm = app.state::<Arc<TranscriptionManager>>();
        let rm = app.state::<Arc<AudioRecordingManager>>();

        // Load ASR model and VAD model in parallel
        tm.initiate_model_load();
        let rm_clone = Arc::clone(&rm);
        std::thread::spawn(move || {
            if let Err(e) = rm_clone.preload_vad() {
                debug!("VAD pre-load failed: {}", e);
            }
        });

        let binding_id = binding_id.to_string();
        change_tray_icon(app, TrayIconState::Recording);

        // The pill and the start sound come together: once the feedback output
        // is open (opened at this press, closed again after the dictation), on
        // their own thread, so the microphone opens at the same time. Whatever
        // the microphone hears until the sound has finished is discarded
        // (`silence_input_for`, installed before the cue is queued to the
        // mixer), so the sound never reaches the transcription.
        let settings = get_settings(app);
        let mute_cfg = MuteSessionConfig {
            session_id: session,
            mute_enabled: settings.mute_while_recording,
            wait_for_sound: settings.audio_feedback,
        };
        let start_id = begin_start_feedback();
        if settings.audio_feedback {
            let app_clone = app.clone();
            let rm_clone = Arc::clone(&rm);
            let cancel = app.state::<DictationCancel>().inner().clone();
            std::thread::spawn(move || {
                let ready = audio_feedback::begin_session(&app_clone, START_FEEDBACK_MAX_WAIT);
                let output_ready = start_time.elapsed();
                // The coordinator clears the pill of a cancelled start, but only
                // once the microphone has opened: do not show it meanwhile.
                if cancel.is_pending() {
                    debug!("Start feedback dropped: cancelled");
                    return;
                }
                let shown = show_start_feedback(start_id, || {
                    show_recording_overlay(&app_clone);
                    let overlay_shown = start_time.elapsed();
                    let sound = ready
                        .then(|| {
                            audio_feedback::play_feedback_sound_with(
                                &app_clone,
                                SoundType::Start,
                                |duration| {
                                    rm_clone
                                        .silence_input_for(duration + START_SOUND_OUTPUT_LATENCY);
                                },
                            )
                        })
                        .flatten();
                    (overlay_shown, sound.map(|d| (d, start_time.elapsed())))
                });
                let ms = |d: Duration| d.as_secs_f64() * 1000.0;
                match shown {
                    Some((overlay, Some((duration, queued)))) => {
                        debug!(
                            "Start feedback after press: overlay shown {:.1} ms, sound queued {:.1} ms, output ready {:.1} ms",
                            ms(overlay),
                            ms(queued),
                            ms(output_ready)
                        );
                        std::thread::sleep(duration);
                    }
                    Some((overlay, None)) => debug!(
                        "Start feedback after press: overlay shown {:.1} ms, no start sound (output ready: {}, {:.1} ms)",
                        ms(overlay),
                        ready,
                        ms(output_ready)
                    ),
                    None => debug!("Start feedback dropped: the dictation ended first"),
                }
                if shown.is_some() {
                    rm_clone.finish_start_sound_for_mute(session);
                }
            });
        } else {
            show_start_feedback(start_id, || show_recording_overlay(app));
        }

        let mut recording_error: Option<String> = None;
        let recording_start_time = Instant::now();
        match rm.try_start_recording(&binding_id, mute_cfg) {
            Ok(()) => {
                debug!("Recording started in {:?}", recording_start_time.elapsed());
            }
            Err(e) => {
                debug!("Failed to start recording: {}", e);
                recording_error = Some(e);
            }
        }

        if recording_error.is_none() {
            // Dynamically register the cancel shortcut in a separate task to avoid deadlock
            shortcut::register_cancel_shortcut(app);
        } else {
            // Starting failed (for example due to blocked microphone permissions).
            // Revert UI state and disarm any pending mute so we don't stay stuck.
            rm.remove_mute();
            cancel_start_feedback();
            utils::hide_recording_overlay(app);
            change_tray_icon(app, TrayIconState::Idle);
            if let Some(err) = recording_error {
                let error_type = if is_microphone_access_denied(&err) {
                    "microphone_permission_denied"
                } else if is_no_input_device_error(&err) {
                    "no_input_device"
                } else {
                    "unknown"
                };
                let _ = app.emit(
                    "recording-error",
                    RecordingErrorEvent {
                        error_type: error_type.to_string(),
                        detail: Some(err),
                    },
                );
            }
        }

        debug!(
            "TranscribeAction::start completed in {:?}",
            start_time.elapsed()
        );
    }

    fn stop(&self, app: &AppHandle, binding_id: &str, _shortcut_str: &str) {
        let stop_time = Instant::now();
        debug!("TranscribeAction::stop called for binding: {}", binding_id);
        spawn_transcription_task(app, binding_id.to_string(), self.post_process, None);
        debug!(
            "TranscribeAction::stop completed in {:?}",
            stop_time.elapsed()
        );
    }
}

/// What a recording that kept no samples tells the user: the `recording-error`
/// type for the main window, and the overlay pill, which stays visible when the
/// main window is closed. `None` for an accidental tap.
fn empty_recording_notice(cause: EmptyCapture) -> Option<(&'static str, OverlayError)> {
    match cause {
        EmptyCapture::Silence => Some(("no_audio_captured", OverlayError::NoAudioCaptured)),
        EmptyCapture::NoSpeech => Some(("no_speech_detected", OverlayError::NoSpeechDetected)),
        EmptyCapture::NoBuffers | EmptyCapture::TooShort => None,
    }
}

/// What a dictation tells the user when the engine hears no words in the audio
/// the VAD kept. On a real microphone, a click, the start sound or room noise
/// can pass the VAD, so the capture is not empty, yet nothing is pasted. The
/// user is told the same as for a capture the VAD emptied; a text the
/// post-processing step dropped stays silent, as does an accidental tap.
fn empty_transcription_notice(
    transcription: &str,
    cause: EmptyCapture,
) -> Option<(&'static str, OverlayError)> {
    if transcription.trim().is_empty() {
        empty_recording_notice(cause)
    } else {
        None
    }
}

/// Shared async transcription pipeline spawned by both `TranscribeAction::stop`
/// and `SmartModeAction::stop`.
///
/// - `post_process`: whether to run post-processing at all.
/// - `mode_id_override`: `Some(id)` for smart modes (routes through the mode's
///   prompt), `None` for the standard active-selection path.
fn spawn_transcription_task(
    app: &AppHandle,
    binding_id: String,
    post_process: bool,
    mode_id_override: Option<String>,
) {
    // Unregister the cancel shortcut when transcription stops
    shortcut::unregister_cancel_shortcut(app);

    let ah = app.clone();
    let rm = Arc::clone(&app.state::<Arc<AudioRecordingManager>>());
    let tm = Arc::clone(&app.state::<Arc<TranscriptionManager>>());
    let hm = Arc::clone(&app.state::<Arc<HistoryManager>>());

    change_tray_icon(app, TrayIconState::Transcribing);
    cancel_start_feedback();
    show_transcribing_overlay(app);

    rm.remove_mute();

    // Taken before the task starts, so a cancel that lands at any point after
    // this stop reaches it.
    let session = RECORDING_SESSION.load(Ordering::SeqCst);
    let cancel = app.state::<DictationCancel>().token();

    tauri::async_runtime::spawn(async move {
        let _guard = FinishGuard(ah.clone());
        debug!(
            "Starting async transcription task for binding: {}",
            binding_id
        );

        let stop_recording_time = Instant::now();
        let stopped = rm.stop_recording(&binding_id);

        if cancel.is_cancelled() {
            // Cancelled while the recorder was stopping: the overlay and tray
            // are already idle; drop the audio without transcribing it.
            debug!("Dictation cancelled before transcription; discarding the audio");
            tm.maybe_unload_immediately("cancellation");
            return;
        }

        if let Some(Err(e)) = &stopped {
            if !cancel.try_commit() {
                debug!("Dictation cancelled before reporting stalled recording");
                tm.maybe_unload_immediately("cancellation");
                return;
            }
            // The stream stalled (#27). The recorder has been discarded and the
            // next recording opens a fresh stream.
            warn!(
                "Recording could not be retrieved after {:?}: {e}",
                stop_recording_time.elapsed()
            );
            let _ = ah.emit(
                "recording-error",
                RecordingErrorEvent {
                    error_type: "microphone_stalled".to_string(),
                    detail: None,
                },
            );
            flash_error_overlay(&ah, OverlayError::MicrophoneStalled);
            change_tray_icon(&ah, TrayIconState::Idle);
            tm.maybe_unload_immediately("stalled recording");
            return;
        }

        if let Some(Ok(CapturedAudio { samples, stats })) = stopped {
            debug!(
                "Recording stopped and samples retrieved in {:?}, sample count: {}, {}",
                stop_recording_time.elapsed(),
                samples.len(),
                stats
            );

            if samples.is_empty() {
                if !cancel.try_commit() {
                    debug!("Dictation cancelled before reporting empty capture");
                    return;
                }
                let cause = stats.empty_cause();
                match empty_recording_notice(cause) {
                    Some((error_type, overlay_error)) => {
                        warn!("Recording produced no audio samples ({cause:?}: {stats}); skipping persistence");
                        let _ = ah.emit(
                            "recording-error",
                            RecordingErrorEvent {
                                error_type: error_type.to_string(),
                                detail: None,
                            },
                        );
                        flash_error_overlay(&ah, overlay_error);
                    }
                    None => {
                        debug!(
                            "Recording produced no audio samples ({cause:?}); skipping persistence"
                        );
                        utils::hide_recording_overlay(&ah);
                    }
                }
                change_tray_icon(&ah, TrayIconState::Idle);
            } else {
                // Stage WAV into a uniquely owned temporary file concurrently
                // with transcription; it is published under a unique final name
                // only after the commit decision, and removed on drop otherwise.
                let sample_count = samples.len();
                let timestamp_secs = chrono::Utc::now().timestamp();
                let recordings_dir = hm.recordings_dir().to_path_buf();
                let recordings_dir_for_stage = recordings_dir.clone();
                let samples_for_wav = samples.clone();
                let wav_handle = tauri::async_runtime::spawn_blocking(move || {
                    StagedWav::stage(&recordings_dir_for_stage, timestamp_secs, &samples_for_wav)
                });

                // Transcribe concurrently with WAV staging
                let transcription_time = Instant::now();
                let transcription_result = tm.transcribe(samples);

                // Await WAV staging (temp file is cleaned up automatically if
                // staging failed or panicked).
                let staged_wav = match wav_handle.await {
                    Ok(staged) => staged,
                    Err(e) => {
                        error!("WAV save task panicked: {}", e);
                        StagedWav::empty(recordings_dir, timestamp_secs)
                    }
                };

                if cancel.is_cancelled() {
                    debug!("Dictation cancelled during transcription; discarding the result");
                    staged_wav.discard();
                    return;
                }

                match transcription_result {
                    Ok(transcription) => {
                        debug!(
                            "Transcription completed in {:?} ({} chars)",
                            transcription_time.elapsed(),
                            transcription.chars().count()
                        );
                        let empty_notice =
                            empty_transcription_notice(&transcription, stats.empty_cause());

                        if post_process {
                            transition_to_processing_overlay(
                                || cancel.is_cancelled(),
                                || show_processing_overlay(&ah),
                                || {
                                    if RECORDING_SESSION.load(Ordering::SeqCst) == session {
                                        utils::hide_recording_overlay(&ah);
                                    }
                                },
                            );
                        }
                        let mode_id_ref = mode_id_override.as_deref();
                        // Embedded inference awaits its blocking task to exit so
                        // FinishGuard stays alive; HTTP requests abort via cancel.run.
                        let processed = process_transcription_output_cancellable(
                            &ah,
                            &transcription,
                            post_process,
                            mode_id_ref,
                            Some(&cancel),
                        )
                        .await;
                        let Some(processed) = processed.filter(|_| !cancel.is_cancelled()) else {
                            debug!(
                                "Dictation cancelled during post-processing; discarding the result"
                            );
                            staged_wav.discard();
                            return;
                        };

                        let pending_history = PendingHistory {
                            hm,
                            staged_wav,
                            transcription,
                            post_process,
                            post_processed_text: processed.post_processed_text,
                            post_process_prompt: processed.post_process_prompt,
                            sample_count,
                        };

                        if processed.final_text.is_empty() {
                            commit_unless_exiting(
                                &PENDING_SAVES,
                                &cancel,
                                pending_history,
                                |history, saving| {
                                    history.save(saving);
                                    match empty_notice {
                                        Some((error_type, overlay_error)) => {
                                            warn!(
                                                "Transcription heard no words ({:?}: {stats}); nothing to paste",
                                                stats.empty_cause()
                                            );
                                            let _ = ah.emit(
                                                "recording-error",
                                                RecordingErrorEvent {
                                                    error_type: error_type.to_string(),
                                                    detail: None,
                                                },
                                            );
                                            flash_error_overlay(&ah, overlay_error);
                                        }
                                        None => utils::hide_recording_overlay(&ah),
                                    }
                                    change_tray_icon(&ah, TrayIconState::Idle);
                                },
                                |history| {
                                    debug!("Dictation cancelled before committing empty result; discarding recording");
                                    history.discard();
                                },
                                || reset_ui_after_refusal(&ah, session),
                            );
                        } else {
                            struct PendingPaste {
                                cancel: CancelToken,
                                history: PendingHistory,
                                final_text: String,
                                post_process_failed: bool,
                            }

                            let ah_for_job = ah.clone();
                            let system_mute = rm.system_mute().clone();
                            let ah_for_fallback = ah.clone();
                            let paste_time = Instant::now();
                            // When post-processing couldn't run (no model), we still
                            // paste the raw transcription so the user keeps their text,
                            // then show a hint pill instead of a silent dismiss.
                            let pending_paste = PendingPaste {
                                cancel: cancel.clone(),
                                history: pending_history,
                                final_text: processed.final_text,
                                post_process_failed: processed.post_process_failed,
                            };

                            #[cfg(target_os = "linux")]
                            let dispatch = |job: Box<dyn FnOnce() + Send>| queue_paste(job);
                            #[cfg(not(target_os = "linux"))]
                            let dispatch = |job: Box<dyn FnOnce() + Send>| {
                                ah.run_on_main_thread(job).map_err(|e| format!("{:?}", e))
                            };

                            dispatch_paste_or_recover(
                                pending_paste,
                                dispatch,
                                move |pending| {
                                    // Single commit point for cancellation, paste, and
                                    // History/WAV persistence (#137): if cancel won
                                    // before this boundary, discard staged WAV and skip
                                    // both History and paste.
                                    let PendingPaste {
                                        cancel,
                                        history,
                                        final_text,
                                        post_process_failed,
                                    } = pending;
                                    commit_unless_exiting(
                                        &PENDING_SAVES,
                                        &cancel,
                                        history,
                                        |history, saving| {
                                            // Persist History off the UI/paste thread once
                                            // commit wins (even if paste itself fails, so
                                            // the user never loses their dictated text).
                                            tauri::async_runtime::spawn_blocking(move || {
                                                history.save(saving);
                                            });

                                            let mut pasted = None;
                                            let paste = || {
                                                let paste_result =
                                                    utils::paste(final_text, ah_for_job.clone());
                                                pasted = match &paste_result {
                                                    Ok(utils::PasteReport {
                                                        outcome: utils::PasteOutcome::Inserted,
                                                        follow_up_error,
                                                    }) => {
                                                        debug!(
                                                            "Text pasted successfully in {:?}",
                                                            paste_time.elapsed()
                                                        );
                                                        if let Some(err) = follow_up_error {
                                                            warn!(
                                                            "Post-paste follow-up action failed after text was inserted: {}",
                                                            err
                                                        );
                                                        }
                                                        Some(Instant::now())
                                                    }
                                                    Ok(utils::PasteReport {
                                                        outcome: utils::PasteOutcome::Skipped,
                                                        follow_up_error,
                                                    }) => {
                                                        debug!(
                                                        "Paste skipped (PasteMethod::None) in {:?}",
                                                        paste_time.elapsed()
                                                    );
                                                        if let Some(err) = follow_up_error {
                                                            warn!(
                                                            "Post-paste clipboard action failed: {}",
                                                            err
                                                        );
                                                        }
                                                        None
                                                    }
                                                    Err(e) => {
                                                        error!(
                                                            "Failed to paste transcription: {}",
                                                            e
                                                        );
                                                        None
                                                    }
                                                };
                                                if should_report_paste_error(&paste_result) {
                                                    let _ = ah_for_job.emit("paste-error", ());
                                                }
                                                paste_result
                                            };
                                            // The end sound and the overlay's exit go together,
                                            // unless the system audio is still muted: then only
                                            // the sound waits.
                                            let ah_for_sound = ah_for_job.clone();
                                            let end_sound = paste_then_end_sound(
                                                paste,
                                                move |max| system_mute.wait_unmuted(max),
                                                move || {
                                                    RECORDING_SESSION.load(Ordering::SeqCst)
                                                        == session
                                                },
                                                move || {
                                                    play_feedback_sound(
                                                        &ah_for_sound,
                                                        SoundType::End,
                                                    )
                                                    .is_some()
                                                },
                                            );
                                            let sound_queued = match end_sound {
                                                EndSound::Queued => pasted.map(|at| at.elapsed()),
                                                EndSound::Waiting(_) | EndSound::None => None,
                                            };
                                            if RECORDING_SESSION.load(Ordering::SeqCst) != session {
                                                return;
                                            }
                                            if post_process_failed {
                                                flash_error_overlay(
                                                    &ah_for_job,
                                                    OverlayError::PostProcessUnavailable,
                                                );
                                            } else {
                                                utils::hide_recording_overlay(&ah_for_job);
                                            }
                                            if let (Some(at), Some(queued)) = (pasted, sound_queued)
                                            {
                                                debug!(
                                                    "End feedback after paste: sound queued {:.1} ms, overlay hidden {:.1} ms",
                                                    queued.as_secs_f64() * 1000.0,
                                                    at.elapsed().as_secs_f64() * 1000.0
                                                );
                                            }
                                            change_tray_icon(&ah_for_job, TrayIconState::Idle);
                                        },
                                        |history| {
                                            debug!("Dictation cancelled before paste; discarding recording");
                                            history.discard();
                                        },
                                        || reset_ui_after_refusal(&ah_for_job, session),
                                    );
                                },
                                move |pending, err| {
                                    error!(
                                        "Failed to dispatch paste job ({}); applying commit/discard without pasting",
                                        err
                                    );
                                    let PendingPaste {
                                        cancel, history, ..
                                    } = pending;
                                    commit_unless_exiting(
                                        &PENDING_SAVES,
                                        &cancel,
                                        history,
                                        |history, saving| {
                                            history.save(saving);
                                            let _ = ah_for_fallback.emit("paste-error", ());
                                            if RECORDING_SESSION.load(Ordering::SeqCst) == session {
                                                utils::hide_recording_overlay(&ah_for_fallback);
                                                change_tray_icon(
                                                    &ah_for_fallback,
                                                    TrayIconState::Idle,
                                                );
                                            }
                                        },
                                        |history| {
                                            debug!("Dictation cancelled after paste dispatch failure; discarding recording");
                                            history.discard();
                                        },
                                        || reset_ui_after_refusal(&ah_for_fallback, session),
                                    );
                                },
                            );
                        }
                    }
                    Err(err) => {
                        let pending_history = PendingHistory {
                            hm,
                            staged_wav,
                            transcription: String::new(),
                            post_process,
                            post_processed_text: None,
                            post_process_prompt: None,
                            sample_count,
                        };
                        commit_unless_exiting(
                            &PENDING_SAVES,
                            &cancel,
                            pending_history,
                            |history, saving| {
                                error!(
                                    "Transcription failed after {:?} ({} samples): {}",
                                    transcription_time.elapsed(),
                                    sample_count,
                                    err
                                );
                                // The entry keeps the recording with no text: History shows
                                // it as failed, with Re-transcribe (e.g. after a model switch).
                                history.save(saving);
                                let _ = ah.emit("transcription-error", ());
                                flash_error_overlay(&ah, OverlayError::TranscriptionFailed);
                                change_tray_icon(&ah, TrayIconState::Idle);
                            },
                            |history| {
                                debug!("Dictation cancelled after failed transcription; discarding recording");
                                history.discard();
                            },
                            || reset_ui_after_refusal(&ah, session),
                        );
                    }
                }
            }
        } else {
            if !cancel.try_commit() {
                debug!("Dictation cancelled with no samples retrieved");
                return;
            }
            debug!("No samples retrieved from recording stop");
            utils::hide_recording_overlay(&ah);
            change_tray_icon(&ah, TrayIconState::Idle);
        }
    });
}

impl ShortcutAction for SmartModeAction {
    fn start(&self, app: &AppHandle, binding_id: &str, shortcut_str: &str) {
        // Start is identical to TranscribeAction::start — the mode_id only matters
        // during stop (post-processing). Delegate via the static action.
        if let Some(action) = ACTION_MAP.get("transcribe_with_post_process") {
            action.start(app, binding_id, shortcut_str);
        }
    }

    fn stop(&self, app: &AppHandle, binding_id: &str, _shortcut_str: &str) {
        let stop_time = Instant::now();
        debug!("SmartModeAction::stop called for binding: {}", binding_id);
        spawn_transcription_task(
            app,
            binding_id.to_string(),
            true, // smart modes always post-process
            Some(self.mode_id.clone()),
        );
        debug!(
            "SmartModeAction::stop completed in {:?}",
            stop_time.elapsed()
        );
    }
}

// Cancel Action
struct CancelAction;

impl ShortcutAction for CancelAction {
    fn start(&self, app: &AppHandle, _binding_id: &str, _shortcut_str: &str) {
        utils::cancel_current_operation(app);
    }

    fn stop(&self, _app: &AppHandle, _binding_id: &str, _shortcut_str: &str) {
        // Nothing to do on stop for cancel
    }
}

// Test Action
struct TestAction;

impl ShortcutAction for TestAction {
    fn start(&self, app: &AppHandle, binding_id: &str, shortcut_str: &str) {
        log::info!(
            "Shortcut ID '{}': Started - {} (App: {})", // Changed "Pressed" to "Started" for consistency
            binding_id,
            shortcut_str,
            app.package_info().name
        );
    }

    fn stop(&self, app: &AppHandle, binding_id: &str, shortcut_str: &str) {
        log::info!(
            "Shortcut ID '{}': Stopped - {} (App: {})", // Changed "Released" to "Stopped" for consistency
            binding_id,
            shortcut_str,
            app.package_info().name
        );
    }
}

/// Run a Translation Smart Mode through the active post-processing provider.
///
/// Translation is just a post-processing run with a generated "translate to X"
/// instruction, so it routes through whatever provider the user has configured
/// (Apple Intelligence, a cloud API, or the embedded local LLM) — exactly like
/// Rewrite modes. The `build_system_prompt` language directive defers to the
/// explicit "translate" instruction, so the output is in the target language.
///
/// Returns `Some(translated_text)` on success, `None` if there is no usable
/// provider or the provider returns empty output.
async fn run_translation(
    app: &AppHandle,
    settings: &crate::settings::AppSettings,
    text: &str,
    mode: &crate::settings::SmartMode,
    cancel: Option<&CancelToken>,
) -> Option<String> {
    let target = mode.target_language.as_ref()?;
    // The `${output}` placeholder is required: the legacy (non-structured) HTTP
    // path — e.g. Anthropic, Groq — injects the transcription by replacing it.
    // The structured/embedded/Apple paths strip it (via `build_system_prompt`)
    // and send the transcription as a separate user message. Omitting it makes
    // the legacy path send the instruction with no text to translate.
    let prompt = format!(
        "Translate the following text to {}. Output only the translation, no explanation or commentary.\n\n${{output}}",
        target.label
    );
    post_process_with_prompt(app, settings, text, &prompt, cancel).await
}

/// Resolve which SmartMode and prompt text to use for a `mode_id_override`.
///
/// Returns `Some((mode, prompt_text))` for Rewrite modes and `None` for Translation
/// modes (handled in process_transcription_output via run_translation).
pub(crate) fn resolve_mode_prompt<'a>(
    settings: &'a crate::settings::AppSettings,
    mode_id: &str,
) -> Option<(&'a crate::settings::SmartMode, String)> {
    let mode = settings.smart_modes.iter().find(|m| m.id == mode_id)?;
    match mode.kind {
        crate::settings::SmartModeKind::Rewrite => {
            let prompt = mode.prompt.clone();
            Some((mode, prompt))
        }
        crate::settings::SmartModeKind::Translation => None,
    }
}

// Static Action Map
pub static ACTION_MAP: Lazy<HashMap<String, Arc<dyn ShortcutAction>>> = Lazy::new(|| {
    let mut map = HashMap::new();
    map.insert(
        "transcribe".to_string(),
        Arc::new(TranscribeAction {
            post_process: false,
        }) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        "transcribe_with_post_process".to_string(),
        Arc::new(TranscribeAction { post_process: true }) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        "cancel".to_string(),
        Arc::new(CancelAction) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        "test".to_string(),
        Arc::new(TestAction) as Arc<dyn ShortcutAction>,
    );
    map
});

#[cfg(test)]
mod actions_tests {
    use super::*;
    use crate::settings::{AppSettings, SmartMode, SmartModeKind};

    fn make_settings_with_modes(modes: Vec<SmartMode>) -> AppSettings {
        let mut s = crate::settings::get_default_settings();
        s.smart_modes = modes;
        s
    }

    fn rewrite_mode(id: &str, prompt: &str) -> SmartMode {
        SmartMode {
            id: id.to_string(),
            name: format!("Mode {}", id),
            kind: SmartModeKind::Rewrite,
            prompt: prompt.to_string(),
            target_language: None,
        }
    }

    fn translation_mode(id: &str) -> SmartMode {
        SmartMode {
            id: id.to_string(),
            name: format!("Mode {}", id),
            kind: SmartModeKind::Translation,
            prompt: String::new(),
            target_language: None,
        }
    }

    #[test]
    fn mode_routing_rewrite_uses_correct_prompt() {
        let expected_prompt = "Fix grammar and style.";
        let mode = rewrite_mode("mode_x", expected_prompt);
        let settings = make_settings_with_modes(vec![mode]);

        let result = resolve_mode_prompt(&settings, "mode_x");
        assert!(result.is_some(), "Rewrite mode should resolve successfully");
        let (found_mode, prompt_text) = result.unwrap();
        assert_eq!(found_mode.id, "mode_x");
        assert_eq!(
            prompt_text, expected_prompt,
            "Should return the mode's own prompt, not the active selection"
        );
    }

    #[test]
    fn mode_routing_translation_returns_none() {
        let mode = translation_mode("translate_fr");
        let settings = make_settings_with_modes(vec![mode]);

        let result = resolve_mode_prompt(&settings, "translate_fr");
        assert!(
            result.is_none(),
            "Translation mode should return None from resolve_mode_prompt (handled in process_transcription_output)"
        );
    }

    #[test]
    fn mode_routing_unknown_id_returns_none() {
        let settings = make_settings_with_modes(vec![]);
        let result = resolve_mode_prompt(&settings, "nonexistent");
        assert!(result.is_none(), "Unknown mode id should return None");
    }

    #[test]
    fn translation_prompt_contains_target_language_and_output_placeholder() {
        // Pure-logic check of the translation instruction built in `run_translation`.
        // The `${output}` placeholder is required so the legacy (non-structured)
        // HTTP path can inject the transcription; the structured/embedded paths
        // strip it and send the text as a separate message.
        let target_label = "Spanish";
        let prompt = format!(
            "Translate the following text to {}. Output only the translation, no explanation or commentary.\n\n${{output}}",
            target_label
        );
        assert!(
            prompt.contains("Translate the following text to Spanish"),
            "Prompt should contain target language"
        );
        assert!(
            prompt.contains("Output only the translation"),
            "Prompt should contain output instruction"
        );
        assert!(
            prompt.contains("${output}"),
            "Prompt must contain the ${{output}} placeholder for the legacy path"
        );
    }

    #[test]
    fn silent_recording_tells_the_user_no_audio_was_captured() {
        assert_eq!(
            empty_recording_notice(EmptyCapture::Silence),
            Some(("no_audio_captured", OverlayError::NoAudioCaptured))
        );
    }

    #[test]
    fn recording_without_speech_says_so() {
        assert_eq!(
            empty_recording_notice(EmptyCapture::NoSpeech),
            Some(("no_speech_detected", OverlayError::NoSpeechDetected))
        );
    }

    // #112 on macOS: noise or a click passed the VAD, the engine heard no
    // words, and the pill vanished without a message.
    #[test]
    fn transcription_without_words_says_no_speech_was_detected() {
        assert_eq!(
            empty_transcription_notice("", EmptyCapture::NoSpeech),
            Some(("no_speech_detected", OverlayError::NoSpeechDetected))
        );
        assert_eq!(
            empty_transcription_notice("  ", EmptyCapture::NoSpeech),
            Some(("no_speech_detected", OverlayError::NoSpeechDetected))
        );
    }

    #[test]
    fn transcription_without_words_on_a_silent_microphone_says_no_audio() {
        assert_eq!(
            empty_transcription_notice("", EmptyCapture::Silence),
            Some(("no_audio_captured", OverlayError::NoAudioCaptured))
        );
    }

    #[test]
    fn transcription_with_words_or_after_a_tap_stays_silent() {
        assert_eq!(
            empty_transcription_notice("Bonjour", EmptyCapture::NoSpeech),
            None
        );
        assert_eq!(empty_transcription_notice("", EmptyCapture::TooShort), None);
    }

    #[test]
    fn accidental_taps_stay_silent() {
        assert_eq!(empty_recording_notice(EmptyCapture::NoBuffers), None);
        assert_eq!(empty_recording_notice(EmptyCapture::TooShort), None);
    }

    // #137 (finding 6): cancel must win over the Processing overlay transition
    // whether it arrives before or concurrently with showing Processing.
    #[test]
    fn processing_overlay_stays_hidden_when_cancelled_before_or_during_show() {
        use std::cell::RefCell;
        use std::sync::atomic::AtomicBool;

        // Already cancelled before show: neither show nor hide runs.
        let events = RefCell::new(Vec::new());
        transition_to_processing_overlay(
            || true,
            || events.borrow_mut().push("show"),
            || events.borrow_mut().push("hide"),
        );
        assert!(
            events.borrow().is_empty(),
            "must not show Processing after cancel"
        );

        // Cancel lands during show: hide must run right after show.
        let cancelled = AtomicBool::new(false);
        let events = RefCell::new(Vec::new());
        transition_to_processing_overlay(
            || cancelled.load(Ordering::SeqCst),
            || {
                events.borrow_mut().push("show");
                cancelled.store(true, Ordering::SeqCst);
            },
            || events.borrow_mut().push("hide"),
        );
        assert_eq!(*events.borrow(), vec!["show", "hide"]);

        // Not cancelled: show runs and hide does not.
        let events = RefCell::new(Vec::new());
        transition_to_processing_overlay(
            || false,
            || events.borrow_mut().push("show"),
            || events.borrow_mut().push("hide"),
        );
        assert_eq!(*events.borrow(), vec!["show"]);
    }

    // #137 (finding 8) & #143 review (finding 4): only an actual text insertion
    // queues the end sound, including when a follow-up clipboard copy fails.
    #[test]
    fn end_sound_queues_only_when_text_was_actually_inserted() {
        assert!(should_queue_end_sound(&Ok(utils::PasteReport {
            outcome: utils::PasteOutcome::Inserted,
            follow_up_error: None,
        })));
        assert!(should_queue_end_sound(&Ok(utils::PasteReport {
            outcome: utils::PasteOutcome::Inserted,
            follow_up_error: Some("clipboard busy".to_string()),
        })));
        assert!(!should_queue_end_sound(&Ok(utils::PasteReport {
            outcome: utils::PasteOutcome::Skipped,
            follow_up_error: None,
        })));
        assert!(!should_queue_end_sound(&Err("paste failed".to_string())));
    }

    // #143 review: with no paste, the clipboard copy is the only delivery.
    #[test]
    fn failed_delivery_is_reported_without_the_end_sound() {
        let copy_only_failed = Ok(utils::PasteReport {
            outcome: utils::PasteOutcome::Skipped,
            follow_up_error: Some("clipboard busy".to_string()),
        });
        assert!(should_report_paste_error(&copy_only_failed));
        assert!(!should_queue_end_sound(&copy_only_failed));
        assert!(should_report_paste_error(&Err("paste failed".to_string())));

        // The text arrived, or nothing was asked for: no error.
        for (outcome, follow_up_error) in [
            (utils::PasteOutcome::Inserted, Some("clipboard busy")),
            (utils::PasteOutcome::Inserted, None),
            (utils::PasteOutcome::Skipped, None),
        ] {
            assert!(!should_report_paste_error(&Ok(utils::PasteReport {
                outcome,
                follow_up_error: follow_up_error.map(str::to_string),
            })));
        }
    }

    // #143 review: without hard links, two dictations of the same second must
    // still get a file each.
    #[test]
    fn concurrent_publishes_without_hard_links_never_overwrite() {
        let dir = tempfile::TempDir::new().unwrap();
        for round in 0..200 {
            let timestamp = 1_700_000_100 + round;
            let barrier = Arc::new(std::sync::Barrier::new(2));
            let publishers: Vec<_> = [&b"audio-a"[..], &b"audio-b"[..]]
                .into_iter()
                .map(|audio| {
                    let staged = StagedWav::stage_with(dir.path(), timestamp, |p| {
                        std::fs::write(p, audio).map_err(|e| e.to_string())
                    });
                    let barrier = Arc::clone(&barrier);
                    std::thread::spawn(move || {
                        // Both see the first name refused at the same moment.
                        let first = std::cell::Cell::new(true);
                        let name = staged.publish_with(|_, _| {
                            if first.replace(false) {
                                barrier.wait();
                            }
                            Err(std::io::ErrorKind::Unsupported.into())
                        });
                        (name.expect("published"), audio)
                    })
                })
                .collect();
            for publisher in publishers {
                let (name, audio) = publisher.join().unwrap();
                assert_eq!(
                    std::fs::read(dir.path().join(&name)).unwrap(),
                    audio,
                    "{name}, round {round}"
                );
            }
        }
    }

    fn paste_report(outcome: utils::PasteOutcome) -> Result<utils::PasteReport, String> {
        Ok(utils::PasteReport {
            outcome,
            follow_up_error: None,
        })
    }

    /// Pastes with the unmute held; it comes back during the wait of the end
    /// sound, along with a new press if `new_session`. Returns what happened.
    fn paste_while_muted(outcome: utils::PasteOutcome, new_session: bool) -> Vec<&'static str> {
        let steps = Arc::new(Mutex::new(Vec::new()));
        let session = Arc::new(AtomicU64::new(1));
        let log = |step| {
            let steps = Arc::clone(&steps);
            move || steps.lock().unwrap().push(step)
        };
        let (pasted, waited, played) = (log("paste"), log("wait"), log("end sound"));
        let current = Arc::clone(&session);
        let end_sound = paste_then_end_sound(
            || {
                pasted();
                paste_report(outcome)
            },
            move |max| {
                if max.is_zero() {
                    return false;
                }
                waited();
                if new_session {
                    session.fetch_add(1, Ordering::SeqCst);
                }
                true
            },
            move || current.load(Ordering::SeqCst) == 1,
            move || {
                played();
                true
            },
        );
        if let EndSound::Waiting(thread) = end_sound {
            thread.join().unwrap();
        }
        let steps = steps.lock().unwrap().clone();
        steps
    }

    // #143 review: only the end sound waits for a slow unmute.
    #[test]
    fn paste_does_not_wait_for_the_unmute() {
        assert_eq!(
            paste_while_muted(utils::PasteOutcome::Inserted, false),
            ["paste", "wait", "end sound"]
        );
    }

    #[test]
    fn end_sound_is_dropped_when_a_new_dictation_starts_during_its_wait() {
        assert_eq!(
            paste_while_muted(utils::PasteOutcome::Inserted, true),
            ["paste", "wait"]
        );
    }

    #[test]
    fn nothing_pasted_neither_waits_nor_plays() {
        assert_eq!(
            paste_while_muted(utils::PasteOutcome::Skipped, false),
            ["paste"]
        );
    }

    #[test]
    fn end_sound_plays_at_once_when_nothing_is_muted() {
        let end_sound = paste_then_end_sound(
            || paste_report(utils::PasteOutcome::Inserted),
            |_| true,
            || true,
            || true,
        );
        assert!(matches!(end_sound, EndSound::Queued));
    }

    // #143 review: the unmute was quicker than the paste, and so was a new press.
    #[test]
    fn end_sound_is_dropped_when_a_new_dictation_started_during_the_paste() {
        let session = Arc::new(AtomicU64::new(1));
        let current = Arc::clone(&session);
        let end_sound = paste_then_end_sound(
            || {
                session.fetch_add(1, Ordering::SeqCst);
                paste_report(utils::PasteOutcome::Inserted)
            },
            |_| true,
            move || current.load(Ordering::SeqCst) == 1,
            || true,
        );
        assert!(matches!(end_sound, EndSound::None));
    }

    // #143 review: the exit found no save to wait for and is waiting for the
    // unmute when a dictation gets to its commit.
    #[test]
    fn dictation_is_discarded_while_the_app_exits() {
        use crate::exit::drain;
        use crate::managers::audio::SystemMute;
        use crate::managers::history::tests::{save_dictation, setup_conn};
        let (began_tx, began) = std::sync::mpsc::channel();
        let (go_on, held) = std::sync::mpsc::channel::<()>();
        let mute = SystemMute::new(move |m| {
            let _ = began_tx.send(m);
            if !m {
                let _ = held.recv();
            }
        });
        mute.set(true);
        assert!(began.recv().unwrap());
        let saves = PendingSaves::new();
        let dir = tempfile::TempDir::new().unwrap();
        let conn = setup_conn();
        let commit = |timestamp| {
            let staged = StagedWav::stage_with(dir.path(), timestamp, |p| {
                std::fs::write(p, b"RIFFfake").map_err(|e| e.to_string())
            });
            let steps = std::cell::RefCell::new(Vec::new());
            commit_unless_exiting(
                &saves,
                &DictationCancel::new().token(),
                staged,
                |wav, _saving| {
                    steps.borrow_mut().push("paste");
                    wav.publish_and_insert(|name| save_dictation(&conn, name, || Ok(())));
                },
                |wav| wav.discard(),
                || steps.borrow_mut().push("UI idle"),
            );
            let rows: i64 = conn
                .query_row("SELECT COUNT(*) FROM transcription_history", [], |r| {
                    r.get(0)
                })
                .unwrap();
            (steps.into_inner(), rows, saved_wavs(dir.path()).len())
        };

        // Twice: `prepare_for_exit`, then `RunEvent::Exit`.
        for _ in 0..2 {
            assert!(!drain(&mute, &saves, Duration::ZERO), "unmute still held");
        }
        assert_eq!(commit(1_700_000_060), (vec!["UI idle"], 0, 0));
        drop(go_on);
        assert!(drain(&mute, &saves, Duration::from_secs(5)));

        // The update did not install.
        saves.reopen();
        assert_eq!(commit(1_700_000_061), (vec!["paste"], 1, 1));
    }

    fn saved_wavs(dir: &std::path::Path) -> Vec<String> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    // #143 review: no History row, so nothing would ever delete the WAV.
    #[test]
    fn wav_is_removed_when_its_history_row_was_not_inserted() {
        use crate::managers::history::tests::save_dictation;
        let dir = tempfile::TempDir::new().unwrap();
        let staged = StagedWav::stage_with(dir.path(), 1_700_000_050, |p| {
            std::fs::write(p, b"RIFFfake").map_err(|e| e.to_string())
        });
        // No table: the INSERT itself fails.
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        let mut failed = false;
        staged.publish_and_insert(|file_name| {
            assert_eq!(saved_wavs(dir.path()), [file_name.as_str()]);
            let saved = save_dictation(&conn, file_name, || Ok(()));
            failed = saved.is_err();
            saved
        });
        assert!(failed);
        assert!(saved_wavs(dir.path()).is_empty(), "orphan WAV left on disk");
    }

    // #143 review: whatever fails after the insertion, the row keeps its WAV.
    #[test]
    fn wav_is_kept_when_only_the_cleanup_after_its_row_failed() {
        use crate::managers::history::tests::{save_dictation, setup_conn};
        let dir = tempfile::TempDir::new().unwrap();
        let staged = StagedWav::stage_with(dir.path(), 1_700_000_051, |p| {
            std::fs::write(p, b"RIFFfake").map_err(|e| e.to_string())
        });
        let conn = setup_conn();
        staged.publish_and_insert(|file_name| {
            save_dictation(&conn, file_name, || Err(anyhow::anyhow!("cleanup failed")))
        });
        let row: String = conn
            .query_row("SELECT file_name FROM transcription_history", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(saved_wavs(dir.path()), [row]);
    }

    // #137 (priority 2 / finding 7): a single commit point governs paste,
    // History persistence, and staged WAV publishing/cleanup.
    #[test]
    fn cancel_before_commit_point_discards_wav_and_skips_history_and_paste() {
        let dir = tempfile::TempDir::new().unwrap();
        let staged = StagedWav::stage_with(dir.path(), 1_700_000_000, |p| {
            std::fs::write(p, b"RIFFfake").map_err(|e| e.to_string())
        });

        let cancel = DictationCancel::new();
        let token = cancel.token();
        assert!(cancel.cancel());

        let mut pasted = false;
        let mut history_saved = false;
        let committed = commit_or_discard_with(
            &token,
            staged,
            |wav| {
                let _ = wav.publish();
                pasted = true;
                history_saved = true;
            },
            |wav| wav.discard(),
        );

        assert!(!committed);
        assert!(!pasted, "cancelled dictation must never paste");
        assert!(!history_saved, "cancelled dictation must not write History");
        let remaining: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
        assert!(
            remaining.is_empty(),
            "cancelled dictation must leave no temp or final WAV on disk"
        );
    }

    #[test]
    fn commit_before_cancel_persists_history_and_pastes_even_if_cancel_arrives_later() {
        let dir = tempfile::TempDir::new().unwrap();
        let staged = StagedWav::stage_with(dir.path(), 1_700_000_001, |p| {
            std::fs::write(p, b"RIFFfake").map_err(|e| e.to_string())
        });

        let cancel = DictationCancel::new();
        let token = cancel.token();

        let mut pasted = false;
        let mut published_name: Option<String> = None;
        let committed = commit_or_discard_with(
            &token,
            staged,
            |wav| {
                // Even if cancel arrives right after commit, commit already won.
                cancel.cancel();
                published_name = wav.publish();
                pasted = true;
            },
            |wav| wav.discard(),
        );

        assert!(committed);
        assert!(pasted);
        let file_name = published_name.expect("committed dictation must publish its WAV");
        assert_eq!(file_name, "dictus-1700000001.wav");
        assert!(
            dir.path().join(&file_name).exists(),
            "committed dictation must keep its published WAV"
        );
        assert!(
            !token.is_cancelled(),
            "committed token must not flip to cancelled"
        );
    }

    // #143 review (finding 1): a partial write that fails leaves no audio on
    // disk whether cancelled or dropped.
    #[test]
    fn staged_wav_cleans_up_partial_file_after_failed_write_and_cancel() {
        let dir = tempfile::TempDir::new().unwrap();
        let staged = StagedWav::stage_with(dir.path(), 1_700_000_010, |p| {
            // Simulate partial audio written before an I/O or verification error.
            std::fs::write(p, b"RIFFpartial").unwrap();
            Err("simulated write failure".to_string())
        });

        let cancel = DictationCancel::new();
        let token = cancel.token();
        cancel.cancel();
        commit_or_discard_with(
            &token,
            staged,
            |w| {
                let _ = w.publish();
            },
            |w| w.discard(),
        );

        let remaining: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
        assert!(
            remaining.is_empty(),
            "failed partial write must leave no file on disk after cancel"
        );
    }

    // #143 review (finding 1): two dictations finishing in the same second get
    // distinct staged files and distinct published names; cancelling one never
    // touches the other's committed WAV.
    #[test]
    fn two_staged_wavs_with_same_timestamp_do_not_collide_or_overwrite() {
        let dir = tempfile::TempDir::new().unwrap();
        let ts = 1_700_000_020;

        let first = StagedWav::stage_with(dir.path(), ts, |p| {
            std::fs::write(p, b"first-audio").map_err(|e| e.to_string())
        });
        let second_cancelled = StagedWav::stage_with(dir.path(), ts, |p| {
            std::fs::write(p, b"second-cancelled").map_err(|e| e.to_string())
        });
        let third_committed = StagedWav::stage_with(dir.path(), ts, |p| {
            std::fs::write(p, b"third-audio").map_err(|e| e.to_string())
        });

        let first_name = first.publish().expect("first publish must succeed");
        // Cancelling a dictation with the same timestamp must not delete first.
        second_cancelled.discard();
        assert_eq!(
            std::fs::read(dir.path().join(&first_name)).unwrap(),
            b"first-audio"
        );

        let third_name = third_committed
            .publish()
            .expect("second commit in same second must get a unique name");
        assert_ne!(first_name, third_name);
        assert_eq!(
            std::fs::read(dir.path().join(&first_name)).unwrap(),
            b"first-audio"
        );
        assert_eq!(
            std::fs::read(dir.path().join(&third_name)).unwrap(),
            b"third-audio"
        );

        // No temporary staging files may remain.
        let mut names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            vec!["dictus-1700000020-1.wav", "dictus-1700000020.wav"]
        );
    }

    // #143 review (finding 5): if the paste dispatcher rejects the job (Linux
    // worker dead or main-thread dispatch error), the pending payload is
    // recovered and goes through the same commit/discard decision.
    #[test]
    fn rejected_paste_dispatch_still_commits_history_or_discards_on_cancel() {
        let dir = tempfile::TempDir::new().unwrap();

        // Case A: not cancelled -> dispatch failure still commits & saves History
        // without running paste.
        let cancel_a = DictationCancel::new();
        let token_a = cancel_a.token();
        let wav_a = StagedWav::stage_with(dir.path(), 1_700_000_030, |p| {
            std::fs::write(p, b"audio-a").map_err(|e| e.to_string())
        });
        let mut job_ran = false;
        let mut saved_name: Option<String> = None;
        let mut paste_ran = false;
        dispatch_paste_or_recover(
            (token_a, wav_a),
            |_job| Err("paste thread is not running"),
            |_| {
                // Must never run because dispatcher rejected the job.
                unreachable!("rejected job must not run");
            },
            |(token, wav), err| {
                assert_eq!(err, "paste thread is not running");
                job_ran = true;
                commit_or_discard_with(
                    &token,
                    wav,
                    |w| {
                        saved_name = w.publish();
                        // Fallback commits History without pasting.
                        paste_ran = false;
                    },
                    |w| w.discard(),
                );
            },
        );
        assert!(job_ran);
        assert!(!paste_ran);
        let saved_name = saved_name.expect("commit fallback must publish WAV for History");
        assert!(dir.path().join(&saved_name).exists());

        // Case B: cancelled before rejected dispatch -> fallback discards WAV
        // and does not save History.
        let cancel_b = DictationCancel::new();
        let token_b = cancel_b.token();
        assert!(cancel_b.cancel());
        let wav_b = StagedWav::stage_with(dir.path(), 1_700_000_031, |p| {
            std::fs::write(p, b"audio-b").map_err(|e| e.to_string())
        });
        let mut fallback_committed = false;
        dispatch_paste_or_recover(
            (token_b, wav_b),
            |_job| Err("main thread gone"),
            |_| unreachable!("rejected job must not run"),
            |(token, wav), _err| {
                fallback_committed = commit_or_discard_with(
                    &token,
                    wav,
                    |w| {
                        let _ = w.publish();
                    },
                    |w| w.discard(),
                );
            },
        );
        assert!(!fallback_committed);
        // Only Case A's published file should exist in `dir`.
        let entries: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec![saved_name]);
    }
}
