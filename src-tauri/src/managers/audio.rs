use crate::audio_toolkit::{
    list_input_devices, vad::SmoothedVad, AudioRecorder, CapturedAudio, InputMask, SileroVad,
    StopError,
};
use crate::helpers::clamshell;
use crate::settings::{get_settings, AppSettings};
use crate::utils;
use log::{debug, error, info, warn};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::Manager;

const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

fn set_mute(mute: bool) {
    // Expected behavior:
    // - Windows: works on most systems using standard audio drivers.
    // - Linux: works on many systems (PipeWire, PulseAudio, ALSA),
    //   but some distros may lack the tools used.
    // - macOS: works on most standard setups via AppleScript.
    // If unsupported, fails silently.

    #[cfg(target_os = "windows")]
    {
        unsafe {
            use windows::Win32::{
                Media::Audio::{
                    eMultimedia, eRender, Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator,
                    MMDeviceEnumerator,
                },
                System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED},
            };

            macro_rules! unwrap_or_return {
                ($expr:expr) => {
                    match $expr {
                        Ok(val) => val,
                        Err(_) => return,
                    }
                };
            }

            // Initialize the COM library for this thread.
            // If already initialized (e.g., by another library like Tauri), this does nothing.
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);

            let all_devices: IMMDeviceEnumerator =
                unwrap_or_return!(CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL));
            let default_device =
                unwrap_or_return!(all_devices.GetDefaultAudioEndpoint(eRender, eMultimedia));
            let volume_interface = unwrap_or_return!(
                default_device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
            );

            let _ = volume_interface.SetMute(mute, std::ptr::null());
        }
    }

    #[cfg(target_os = "linux")]
    {
        use std::process::Command;

        let mute_val = if mute { "1" } else { "0" };
        let amixer_state = if mute { "mute" } else { "unmute" };

        // Try multiple backends to increase compatibility
        // 1. PipeWire (wpctl)
        if Command::new("wpctl")
            .args(["set-mute", "@DEFAULT_AUDIO_SINK@", mute_val])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            return;
        }

        // 2. PulseAudio (pactl)
        if Command::new("pactl")
            .args(["set-sink-mute", "@DEFAULT_SINK@", mute_val])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            return;
        }

        // 3. ALSA (amixer)
        let _ = Command::new("amixer")
            .args(["set", "Master", amixer_state])
            .output();
    }

    #[cfg(target_os = "macos")]
    {
        use std::process::Command;
        let script = format!(
            "set volume output muted {}",
            if mute { "true" } else { "false" }
        );
        let _ = Command::new("osascript").args(["-e", &script]).output();
    }
}

const WHISPER_SAMPLE_RATE: usize = 16000;

/* ──────────────────────────────────────────────────────────────── */

#[derive(Clone, Debug)]
pub enum RecordingState {
    Idle,
    Recording { binding_id: String },
}

#[derive(Clone, Debug)]
pub enum MicrophoneMode {
    AlwaysOn,
    OnDemand,
}

/* ──────────────────────────────────────────────────────────────── */

fn create_audio_recorder(
    vad_path: &str,
    app_handle: &tauri::AppHandle,
    input_mask: InputMask,
) -> Result<AudioRecorder, anyhow::Error> {
    let silero = SileroVad::new(vad_path, 0.3)
        .map_err(|e| anyhow::anyhow!("Failed to create SileroVad: {}", e))?;
    let smoothed_vad = SmoothedVad::new(Box::new(silero), 15, 15, 2);

    // Recorder with VAD plus a spectrum-level callback that forwards updates to
    // the frontend.
    let recorder = AudioRecorder::new()
        .map_err(|e| anyhow::anyhow!("Failed to create AudioRecorder: {}", e))?
        .with_vad(Box::new(smoothed_vad))
        .with_input_mask(input_mask)
        .with_level_callback({
            let app_handle = app_handle.clone();
            move |levels| {
                utils::emit_levels(&app_handle, &levels);
            }
        });

    Ok(recorder)
}

/* ──────────────────────────────────────────────────────────────── */

#[derive(Clone)]
pub struct AudioRecordingManager {
    state: Arc<Mutex<RecordingState>>,
    mode: Arc<Mutex<MicrophoneMode>>,
    app_handle: tauri::AppHandle,

    recorder: Arc<Mutex<Option<AudioRecorder>>>,
    is_open: Arc<Mutex<bool>>,
    is_recording: Arc<Mutex<bool>>,
    mute: Arc<Mutex<MuteState>>,
    close_generation: Arc<AtomicU64>,
    input_mask: InputMask,
}

impl AudioRecordingManager {
    /* ---------- construction ------------------------------------------------ */

    pub fn new(app: &tauri::AppHandle) -> Result<Self, anyhow::Error> {
        let settings = get_settings(app);
        let mode = if settings.always_on_microphone {
            MicrophoneMode::AlwaysOn
        } else {
            MicrophoneMode::OnDemand
        };

        let manager = Self {
            state: Arc::new(Mutex::new(RecordingState::Idle)),
            mode: Arc::new(Mutex::new(mode.clone())),
            app_handle: app.clone(),

            recorder: Arc::new(Mutex::new(None)),
            is_open: Arc::new(Mutex::new(false)),
            is_recording: Arc::new(Mutex::new(false)),
            mute: Arc::new(Mutex::new(MuteState::default())),
            close_generation: Arc::new(AtomicU64::new(0)),
            input_mask: InputMask::default(),
        };

        // Always-on?  Open immediately.
        if matches!(mode, MicrophoneMode::AlwaysOn) {
            manager.start_microphone_stream()?;
        }

        Ok(manager)
    }

    /* ---------- helper methods --------------------------------------------- */

    fn get_effective_microphone_device(&self, settings: &AppSettings) -> Option<cpal::Device> {
        // Check if we're in clamshell mode and have a clamshell microphone configured
        let use_clamshell_mic = if let Ok(is_clamshell) = clamshell::is_clamshell() {
            is_clamshell && settings.clamshell_microphone.is_some()
        } else {
            false
        };

        let device_name = if use_clamshell_mic {
            settings.clamshell_microphone.as_ref().unwrap()
        } else {
            settings.selected_microphone.as_ref()?
        };

        // Find the device by name
        match list_input_devices() {
            Ok(devices) => devices
                .into_iter()
                .find(|d| d.name == *device_name)
                .map(|d| d.device),
            Err(e) => {
                debug!("Failed to list devices, using default: {}", e);
                None
            }
        }
    }

    fn schedule_lazy_close(&self) {
        let gen = self.close_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let app = self.app_handle.clone();
        std::thread::spawn(move || {
            std::thread::sleep(STREAM_IDLE_TIMEOUT);
            let rm = app.state::<Arc<AudioRecordingManager>>();
            // Hold state lock across the check AND close to serialize against
            // try_start_recording, preventing a race where the stream is closed
            // under an active recording.
            let state = rm.state.lock().unwrap();
            if rm.close_generation.load(Ordering::SeqCst) == gen
                && matches!(*state, RecordingState::Idle)
            {
                // stop_microphone_stream does not acquire the state lock,
                // so holding it here is safe (no deadlock).
                info!(
                    "Closing idle microphone stream after {:?}",
                    STREAM_IDLE_TIMEOUT
                );
                rm.stop_microphone_stream();
            }
        });
    }

    /* ---------- microphone life-cycle -------------------------------------- */

    fn apply_mute_transition(&self, transition: impl FnOnce(&mut MuteState) -> Option<bool>) {
        let mut mute = self.mute.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(should_mute) = transition(&mut mute) {
            set_mute(should_mute);
            debug!(
                "{}",
                if should_mute {
                    "Mute applied"
                } else {
                    "Mute removed"
                }
            );
        }
    }

    /// Registers a recording session for mute coordination before the stream
    /// opens and before the start-feedback thread is spawned.
    pub fn begin_mute_session(&self, session_id: u64, mute_enabled: bool, wait_for_sound: bool) {
        self.apply_mute_transition(|m| m.begin_session(session_id, mute_enabled, wait_for_sound));
    }

    /// Marks the microphone stream open for `session_id`; applies mute if the
    /// start sound has already finished (or audio feedback is disabled).
    pub fn mark_stream_ready_for_mute(&self, session_id: u64) {
        self.apply_mute_transition(|m| m.mark_stream_ready(session_id));
    }

    /// Marks the start sound finished for `session_id`; applies mute only if
    /// `session_id` is still active and its microphone stream is already open.
    pub fn finish_start_sound_for_mute(&self, session_id: u64) {
        self.apply_mute_transition(|m| m.mark_sound_done(session_id));
    }

    /// Discards microphone input for `duration` from now: the app is playing a
    /// sound the microphone could pick up.
    pub fn silence_input_for(&self, duration: Duration) {
        self.input_mask.silence_until(Instant::now() + duration);
    }

    /// Ends any active mute session and removes mute if it was applied.
    pub fn remove_mute(&self) {
        self.apply_mute_transition(MuteState::clear);
    }

    pub fn preload_vad(&self) -> Result<(), anyhow::Error> {
        let mut recorder_opt = self.recorder.lock().unwrap();
        if recorder_opt.is_none() {
            let vad_path = self
                .app_handle
                .path()
                .resolve(
                    "resources/models/silero_vad_v4.onnx",
                    tauri::path::BaseDirectory::Resource,
                )
                .map_err(|e| anyhow::anyhow!("Failed to resolve VAD path: {}", e))?;
            *recorder_opt = Some(create_audio_recorder(
                vad_path.to_str().unwrap(),
                &self.app_handle,
                self.input_mask.clone(),
            )?);
        }
        Ok(())
    }

    pub fn start_microphone_stream(&self) -> Result<(), anyhow::Error> {
        let mut open_flag = self.is_open.lock().unwrap();
        if *open_flag {
            debug!("Microphone stream already active");
            return Ok(());
        }

        let start_time = Instant::now();

        // Don't mute immediately — `MuteState` coordinates muting once both the
        // stream is open and any start sound has finished.

        // Get the selected device from settings, considering clamshell mode
        let settings = get_settings(&self.app_handle);
        let selected_device = self.get_effective_microphone_device(&settings);

        // Pre-flight check: if no device was selected/configured AND no devices
        // exist at all, fail early with a clear error instead of letting cpal
        // produce a cryptic backend-specific message.
        if selected_device.is_none() {
            let has_any_device = list_input_devices()
                .map(|devices| !devices.is_empty())
                .unwrap_or(false);
            if !has_any_device {
                return Err(anyhow::anyhow!("No input device found"));
            }
        }

        // Ensure VAD is loaded if it wasn't for whatever reason
        self.preload_vad()?;

        let mut recorder_opt = self.recorder.lock().unwrap();
        if let Some(rec) = recorder_opt.as_mut() {
            rec.open(selected_device)
                .map_err(|e| anyhow::anyhow!("Failed to open recorder: {}", e))?;
        }

        *open_flag = true;
        // This timing covers through cpal's stream.play() returning — i.e. the
        // point cpal surfaces as "stream running." It does NOT guarantee the
        // host audio device is producing samples yet; the first input callback
        // fires asynchronously one buffer period later (hardware dependent,
        // typically ~10–200ms on macOS, longer on Bluetooth/USB).
        info!(
            "Microphone stream initialized in {:?}",
            start_time.elapsed()
        );
        Ok(())
    }

    pub fn stop_microphone_stream(&self) {
        let mut open_flag = self.is_open.lock().unwrap();
        if !*open_flag {
            return;
        }

        self.remove_mute();

        if let Some(rec) = self.recorder.lock().unwrap().as_mut() {
            // If still recording, stop first.
            if *self.is_recording.lock().unwrap() {
                let _ = rec.stop();
                *self.is_recording.lock().unwrap() = false;
            }
            let _ = rec.close();
        }

        *open_flag = false;
        debug!("Microphone stream stopped");
    }

    /* ---------- mode switching --------------------------------------------- */

    pub fn update_mode(&self, new_mode: MicrophoneMode) -> Result<(), anyhow::Error> {
        let cur_mode = self.mode.lock().unwrap().clone();

        match (cur_mode, &new_mode) {
            (MicrophoneMode::AlwaysOn, MicrophoneMode::OnDemand) => {
                if matches!(*self.state.lock().unwrap(), RecordingState::Idle) {
                    self.close_generation.fetch_add(1, Ordering::SeqCst);
                    self.stop_microphone_stream();
                }
            }
            (MicrophoneMode::OnDemand, MicrophoneMode::AlwaysOn) => {
                self.close_generation.fetch_add(1, Ordering::SeqCst);
                self.start_microphone_stream()?;
            }
            _ => {}
        }

        *self.mode.lock().unwrap() = new_mode;
        Ok(())
    }

    /* ---------- recording --------------------------------------------------- */

    pub fn try_start_recording(&self, binding_id: &str) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();

        if let RecordingState::Idle = *state {
            if matches!(*self.mode.lock().unwrap(), MicrophoneMode::OnDemand) {
                // Cancel any pending lazy close
                self.close_generation.fetch_add(1, Ordering::SeqCst);
            }
            // Ensure the microphone is open: always the case in on-demand mode,
            // and in always-on mode after a stalled stream was discarded. A
            // no-op when the stream is already open.
            if let Err(e) = self.start_microphone_stream() {
                let msg = format!("{e}");
                error!("Failed to open microphone stream: {msg}");
                return Err(msg);
            }

            if let Some(rec) = self.recorder.lock().unwrap().as_ref() {
                if rec.start().is_ok() {
                    *self.is_recording.lock().unwrap() = true;
                    *state = RecordingState::Recording {
                        binding_id: binding_id.to_string(),
                    };
                    debug!("Recording started for binding {binding_id}");
                    return Ok(());
                }
            }
            Err("Recorder not available".to_string())
        } else {
            Err("Already recording".to_string())
        }
    }

    pub fn update_selected_device(&self) -> Result<(), anyhow::Error> {
        // If currently open, restart the microphone stream to use the new device
        if *self.is_open.lock().unwrap() {
            self.close_generation.fetch_add(1, Ordering::SeqCst);
            self.stop_microphone_stream();
            self.start_microphone_stream()?;
        }
        Ok(())
    }

    /// Stops the recorder and returns its samples. On a stall (#27) the
    /// recorder is dropped and the stream marked closed, so the next recording
    /// opens a fresh one instead of reusing the dead stream.
    fn stop_recorder(&self) -> Result<CapturedAudio, StopError> {
        let mut recorder_opt = self.recorder.lock().unwrap();
        let Some(rec) = recorder_opt.as_ref() else {
            error!("Recorder not available");
            return Ok(CapturedAudio::default());
        };
        let result = rec.stop();
        if let Err(e) = result {
            warn!("Recorder stop failed ({e}); discarding the audio stream");
            if let Some(mut stuck) = recorder_opt.take() {
                let _ = stuck.close();
            }
            drop(recorder_opt);
            *self.is_open.lock().unwrap() = false;
        }
        result
    }

    /// Stops the recording for `binding_id`. `None` when that binding was not
    /// recording; `Some(Err)` when the audio stream stalled and nothing could
    /// be retrieved. Bounded: never waits on a dead stream (#27).
    pub fn stop_recording(&self, binding_id: &str) -> Option<Result<CapturedAudio, StopError>> {
        let mut state = self.state.lock().unwrap();

        match *state {
            RecordingState::Recording {
                binding_id: ref active,
            } if active == binding_id => {
                *state = RecordingState::Idle;
                drop(state);

                // Optionally keep recording for a bit longer to capture trailing audio
                let settings = get_settings(&self.app_handle);
                if settings.extra_recording_buffer_ms > 0 {
                    debug!(
                        "Extra recording buffer: sleeping {}ms before stopping",
                        settings.extra_recording_buffer_ms
                    );
                    std::thread::sleep(Duration::from_millis(settings.extra_recording_buffer_ms));
                }

                let result = self.stop_recorder();

                *self.is_recording.lock().unwrap() = false;

                // In on-demand mode, close the mic (lazily if the setting is enabled)
                if matches!(*self.mode.lock().unwrap(), MicrophoneMode::OnDemand) {
                    if get_settings(&self.app_handle).lazy_stream_close {
                        self.schedule_lazy_close();
                    } else {
                        self.stop_microphone_stream();
                    }
                }

                let CapturedAudio { samples, stats } = match result {
                    Ok(captured) => captured,
                    Err(e) => return Some(Err(e)),
                };

                // Pad if very short
                let s_len = samples.len();
                // debug!("Got {} samples", s_len);
                let samples = if s_len < WHISPER_SAMPLE_RATE && s_len > 0 {
                    let mut padded = samples;
                    padded.resize(WHISPER_SAMPLE_RATE * 5 / 4, 0.0);
                    padded
                } else {
                    samples
                };
                Some(Ok(CapturedAudio { samples, stats }))
            }
            _ => None,
        }
    }
    pub fn is_recording(&self) -> bool {
        matches!(
            *self.state.lock().unwrap(),
            RecordingState::Recording { .. }
        )
    }

    /// Cancel any ongoing recording without returning audio samples
    pub fn cancel_recording(&self) {
        let mut state = self.state.lock().unwrap();

        if let RecordingState::Recording { .. } = *state {
            *state = RecordingState::Idle;
            drop(state);

            let _ = self.stop_recorder(); // Discard the samples

            *self.is_recording.lock().unwrap() = false;

            // In on-demand mode, close the mic (lazily if the setting is enabled)
            if matches!(*self.mode.lock().unwrap(), MicrophoneMode::OnDemand) {
                if get_settings(&self.app_handle).lazy_stream_close {
                    self.schedule_lazy_close();
                } else {
                    self.stop_microphone_stream();
                }
            }
        }

        // Always disarm any pending/active mute on cancel, including in
        // always-on mode and lazy-stream-close mode where the stream stays open.
        self.remove_mute();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MuteSession {
    id: u64,
    mute_enabled: bool,
    stream_ready: bool,
    sound_done: bool,
}

/// Coordinates system-output muting across the microphone stream, the
/// start-feedback worker thread, and stop/cancel cleanup.
///
/// Mute takes effect only once both the microphone stream is open and the start
/// sound has finished (whichever finishes last), and only while that same
/// session is still active. Stop or cancel clears the active session under the
/// same lock so a late feedback thread can never re-mute after dictation ends.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct MuteState {
    active: Option<MuteSession>,
    muted: bool,
}

impl MuteState {
    pub(crate) fn begin_session(
        &mut self,
        id: u64,
        mute_enabled: bool,
        wait_for_sound: bool,
    ) -> Option<bool> {
        self.active = Some(MuteSession {
            id,
            mute_enabled,
            stream_ready: false,
            sound_done: !wait_for_sound,
        });
        if self.muted {
            self.muted = false;
            Some(false)
        } else {
            None
        }
    }

    pub(crate) fn mark_stream_ready(&mut self, id: u64) -> Option<bool> {
        let session = self.active.as_mut().filter(|s| s.id == id)?;
        session.stream_ready = true;
        if session.mute_enabled && session.sound_done && !self.muted {
            self.muted = true;
            Some(true)
        } else {
            None
        }
    }

    pub(crate) fn mark_sound_done(&mut self, id: u64) -> Option<bool> {
        let session = self.active.as_mut().filter(|s| s.id == id)?;
        session.sound_done = true;
        if session.mute_enabled && session.stream_ready && !self.muted {
            self.muted = true;
            Some(true)
        } else {
            None
        }
    }

    pub(crate) fn clear(&mut self) -> Option<bool> {
        self.active = None;
        if self.muted {
            self.muted = false;
            Some(false)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod mute_tests {
    use super::MuteState;

    // #137 (finding 1): in on-demand mode the start sound can finish before the
    // microphone stream opens; mute must apply once both have finished.
    #[test]
    fn mute_applies_only_after_both_stream_and_sound_regardless_of_order() {
        // Stream opens first, then start sound ends.
        let mut s = MuteState::default();
        assert_eq!(s.begin_session(1, true, true), None);
        assert_eq!(s.mark_stream_ready(1), None);
        assert_eq!(s.mark_sound_done(1), Some(true));
        assert_eq!(s.clear(), Some(false));

        // Start sound ends first, then stream opens.
        let mut s = MuteState::default();
        assert_eq!(s.begin_session(2, true, true), None);
        assert_eq!(s.mark_sound_done(2), None);
        assert_eq!(s.mark_stream_ready(2), Some(true));
        assert_eq!(s.clear(), Some(false));
    }

    #[test]
    fn mute_applies_immediately_when_audio_feedback_is_disabled() {
        let mut s = MuteState::default();
        assert_eq!(s.begin_session(1, true, false), None);
        assert_eq!(s.mark_stream_ready(1), Some(true));
        assert_eq!(s.clear(), Some(false));
    }

    #[test]
    fn mute_stays_off_when_setting_is_disabled() {
        let mut s = MuteState::default();
        assert_eq!(s.begin_session(1, false, true), None);
        assert_eq!(s.mark_stream_ready(1), None);
        assert_eq!(s.mark_sound_done(1), None);
        assert_eq!(s.clear(), None);
    }

    // #137 (findings 3 & 4): a short recording that stops or cancels while the
    // feedback thread sleeps must never be muted afterwards.
    #[test]
    fn stop_or_cancel_during_start_sound_prevents_late_mute() {
        let mut s = MuteState::default();
        assert_eq!(s.begin_session(1, true, true), None);
        assert_eq!(s.mark_stream_ready(1), None);
        // Stop/cancel happens before the start sound finishes sleeping.
        assert_eq!(s.clear(), None);
        // Feedback thread wakes up later: must NOT mute.
        assert_eq!(s.mark_sound_done(1), None);
        assert_eq!(s.clear(), None);
    }

    // #137 (findings 3 & 4): a stale feedback thread from session 1 must not
    // mute session 2 while session 2's own start sound is playing.
    #[test]
    fn late_sound_from_previous_session_cannot_mute_new_session() {
        let mut s = MuteState::default();
        assert_eq!(s.begin_session(1, true, true), None);
        assert_eq!(s.mark_stream_ready(1), None);
        assert_eq!(s.clear(), None);

        assert_eq!(s.begin_session(2, true, true), None);
        assert_eq!(s.mark_stream_ready(2), None);
        // Stale worker for session 1 wakes up during session 2's start sound.
        assert_eq!(s.mark_sound_done(1), None);
        // Session 2's own worker finishes -> now it mutes.
        assert_eq!(s.mark_sound_done(2), Some(true));
        assert_eq!(s.clear(), Some(false));
    }
}
