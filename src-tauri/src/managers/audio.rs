use crate::audio_toolkit::{
    list_input_devices, vad::SmoothedVad, AudioRecorder, CapturedAudio, InputMask, SileroVad,
    StopError,
};
use crate::helpers::clamshell;
use crate::settings::{get_settings, AppSettings};
use crate::utils;
use log::{debug, error, info, warn};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::Manager;

const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// How long the end sound waits for a slow unmute, to be heard.
pub(crate) const UNMUTE_MAX_WAIT: Duration = Duration::from_secs(1);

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MuteSessionConfig {
    pub session_id: u64,
    pub mute_enabled: bool,
    pub wait_for_sound: bool,
}

#[derive(Clone)]
pub struct AudioRecordingManager {
    lifecycle: Arc<RecordingLifecycle>,
    system_mute: SystemMute,
    mode: Arc<Mutex<MicrophoneMode>>,
    app_handle: tauri::AppHandle,

    recorder: Arc<Mutex<Option<AudioRecorder>>>,
    is_open: Arc<Mutex<bool>>,
    is_recording: Arc<Mutex<bool>>,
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
            lifecycle: Arc::new(RecordingLifecycle::new()),
            system_mute: SystemMute::new(apply_system_mute),
            mode: Arc::new(Mutex::new(mode.clone())),
            app_handle: app.clone(),

            recorder: Arc::new(Mutex::new(None)),
            is_open: Arc::new(Mutex::new(false)),
            is_recording: Arc::new(Mutex::new(false)),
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
        let gen = self.lifecycle.next_close_generation();
        let app = self.app_handle.clone();
        std::thread::spawn(move || {
            std::thread::sleep(STREAM_IDLE_TIMEOUT);
            let rm = app.state::<Arc<AudioRecordingManager>>();
            rm.lifecycle.lazy_close_if_current(gen, || {
                info!(
                    "Closing idle microphone stream after {:?}",
                    STREAM_IDLE_TIMEOUT
                );
                rm.stop_microphone_stream();
            });
        });
    }

    /* ---------- microphone life-cycle -------------------------------------- */

    /// Marks the start sound finished for `session_id`; applies mute only if
    /// `session_id` is still active and its microphone stream is already open.
    pub fn finish_start_sound_for_mute(&self, session_id: u64) {
        self.lifecycle
            .finish_start_sound(session_id, |m| self.system_mute.set(m));
    }

    /// Discards microphone input for `duration` from now: the app is playing a
    /// sound the microphone could pick up.
    pub fn silence_input_for(&self, duration: Duration) {
        self.input_mask.silence_until(Instant::now() + duration);
    }

    /// Ends any active mute session and removes mute if it was applied.
    pub fn remove_mute(&self) {
        self.lifecycle.remove_mute(|m| self.system_mute.set(m));
    }

    pub(crate) fn system_mute(&self) -> &SystemMute {
        &self.system_mute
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

        self.lifecycle
            .clear_mute_for_stream_close(|m| self.system_mute.set(m));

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
                if !self.lifecycle.is_recording() {
                    self.lifecycle.invalidate_lazy_close();
                    self.stop_microphone_stream();
                }
            }
            (MicrophoneMode::OnDemand, MicrophoneMode::AlwaysOn) => {
                self.lifecycle.invalidate_lazy_close();
                self.start_microphone_stream()?;
            }
            _ => {}
        }

        *self.mode.lock().unwrap() = new_mode;
        Ok(())
    }

    /* ---------- recording --------------------------------------------------- */

    pub fn try_start_recording(
        &self,
        binding_id: &str,
        mute: MuteSessionConfig,
    ) -> Result<(), String> {
        let on_mute = |m| self.system_mute.set(m);
        self.lifecycle.try_start(binding_id, mute, on_mute, || {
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
                    debug!("Recording started for binding {binding_id}");
                    return Ok(());
                }
            }
            Err("Recorder not available".to_string())
        })
    }

    pub fn update_selected_device(&self) -> Result<(), anyhow::Error> {
        // If currently open, restart the microphone stream to use the new device
        if *self.is_open.lock().unwrap() {
            self.lifecycle.invalidate_lazy_close();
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
        if !self.lifecycle.take_recording(binding_id) {
            return None;
        }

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

    pub fn is_recording(&self) -> bool {
        self.lifecycle.is_recording()
    }

    /// Cancel any ongoing recording without returning audio samples
    pub fn cancel_recording(&self) {
        let on_mute = |m| self.system_mute.set(m);
        let withdraw = || self.system_mute.withdraw();
        self.lifecycle.cancel(on_mute, withdraw, || {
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
        });
    }
}

struct MuteTarget {
    /// What the dictations ask for now.
    requested: bool,
    /// What the last finished command left.
    applied: bool,
    /// The command running now.
    running: Option<bool>,
    /// The app is exiting: nothing stays muted, whatever is asked for.
    closed: bool,
}

impl MuteTarget {
    fn wanted(&self) -> bool {
        self.requested && !self.closed
    }
}

/// Brings the system audio to the last state asked for, on its own thread: the
/// commands can be slow or hang, and neither the coordinator nor a lock may wait
/// for them (a cancel has to close the microphone).
///
/// It keeps a state, not a queue: a mute whose dictation ended before its turn
/// never runs, and one that did run, even late, is undone. [`MuteState`] already
/// ties each request to its dictation.
#[derive(Clone)]
pub(crate) struct SystemMute {
    shared: Arc<(Mutex<MuteTarget>, Condvar)>,
}

impl SystemMute {
    pub(crate) fn new(run: impl Fn(bool) + Send + 'static) -> Self {
        let target = MuteTarget {
            requested: false,
            applied: false,
            running: None,
            closed: false,
        };
        let mute = Self {
            shared: Arc::new((Mutex::new(target), Condvar::new())),
        };
        let worker = mute.clone();
        std::thread::spawn(move || loop {
            let next = {
                let mut target = worker
                    .shared
                    .1
                    .wait_while(worker.lock(), |t| t.wanted() == t.applied)
                    .unwrap_or_else(|e| e.into_inner());
                let next = target.wanted();
                target.running = Some(next);
                next
            };
            run(next);
            worker.update(|t| {
                t.applied = next;
                t.running = None;
            });
        });
        mute
    }

    fn lock(&self) -> MutexGuard<'_, MuteTarget> {
        self.shared.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn update(&self, change: impl FnOnce(&mut MuteTarget)) {
        change(&mut self.lock());
        self.shared.1.notify_all();
    }

    pub(crate) fn set(&self, mute: bool) {
        self.update(|t| t.requested = mute && !t.closed);
    }

    /// Drops a mute asked for but not started. One that is running or applied
    /// stays until [`set`](Self::set) undoes it.
    pub(crate) fn withdraw(&self) {
        self.update(|_| {});
    }

    /// Before an exit: unmutes, and starts no new mute.
    pub(crate) fn close(&self) {
        self.update(|t| {
            t.closed = true;
            t.requested = false;
        });
    }

    /// The exit did not happen: a dictation still recording is muted again.
    pub(crate) fn reopen(&self) {
        self.update(|t| t.closed = false);
    }

    /// Waits until the system audio is not muted, at most `max`.
    pub(crate) fn wait_unmuted(&self, max: Duration) -> bool {
        let muted = |t: &mut MuteTarget| t.running.is_some() || t.applied;
        let (mut target, _) = self
            .shared
            .1
            .wait_timeout_while(self.lock(), max, muted)
            .unwrap_or_else(|e| e.into_inner());
        !muted(&mut target)
    }
}

fn apply_system_mute(should_mute: bool) {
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

/// Serializes recording state transitions, lazy-close invalidation, and mute
/// session lifetime under a strict lock order (`state` -> `mute`).
pub(crate) struct RecordingLifecycle {
    state: Mutex<RecordingState>,
    close_generation: AtomicU64,
    mute: Mutex<MuteState>,
}

impl RecordingLifecycle {
    pub(crate) fn new() -> Self {
        Self {
            state: Mutex::new(RecordingState::Idle),
            close_generation: AtomicU64::new(0),
            mute: Mutex::new(MuteState::default()),
        }
    }

    fn apply_mute(
        &self,
        on_mute: impl FnOnce(bool),
        transition: impl FnOnce(&mut MuteState) -> Option<bool>,
    ) {
        let mut mute = self.mute.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(should_mute) = transition(&mut mute) {
            on_mute(should_mute);
        }
    }

    pub(crate) fn next_close_generation(&self) -> u64 {
        self.close_generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub(crate) fn invalidate_lazy_close(&self) {
        self.close_generation.fetch_add(1, Ordering::SeqCst);
    }

    pub(crate) fn lazy_close_if_current(&self, gen: u64, close_stream: impl FnOnce()) {
        // Hold state lock across the check AND close to serialize against
        // try_start, preventing a race where the stream or a newly registered
        // mute session is cleared under an active recording.
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if self.close_generation.load(Ordering::SeqCst) == gen
            && matches!(*state, RecordingState::Idle)
        {
            close_stream();
        }
    }

    pub(crate) fn try_start(
        &self,
        binding_id: &str,
        mute_cfg: MuteSessionConfig,
        on_mute: impl Fn(bool),
        open_and_start: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !matches!(*state, RecordingState::Idle) {
            return Err("Already recording".to_string());
        }

        // Invalidate any pending lazy close and register the mute session under
        // the same state lock before opening the stream, so an expiring lazy
        // close timer can never wipe the new session.
        self.close_generation.fetch_add(1, Ordering::SeqCst);
        self.apply_mute(&on_mute, |m| {
            m.begin_session(
                mute_cfg.session_id,
                mute_cfg.mute_enabled,
                mute_cfg.wait_for_sound,
            )
        });

        match open_and_start() {
            Ok(()) => {
                *state = RecordingState::Recording {
                    binding_id: binding_id.to_string(),
                };
                self.apply_mute(&on_mute, |m| m.mark_stream_ready(mute_cfg.session_id));
                Ok(())
            }
            Err(e) => {
                self.apply_mute(&on_mute, MuteState::clear);
                Err(e)
            }
        }
    }

    pub(crate) fn take_recording(&self, binding_id: &str) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match *state {
            RecordingState::Recording {
                binding_id: ref active,
            } if active == binding_id => {
                *state = RecordingState::Idle;
                true
            }
            _ => false,
        }
    }

    pub(crate) fn is_recording(&self) -> bool {
        matches!(
            *self.state.lock().unwrap_or_else(|e| e.into_inner()),
            RecordingState::Recording { .. }
        )
    }

    /// Disarms any active/pending mute session *before* publishing Idle or
    /// running `stop_recorder`, so a sleeping start-sound worker waking up
    /// during recorder shutdown can never apply mute after cancellation;
    /// `withdraw_mute` drops the one it asked for if it has not started. System
    /// audio comes back only *after* `stop_recorder`, so the microphone never
    /// captures it.
    pub(crate) fn cancel(
        &self,
        on_mute: impl Fn(bool),
        withdraw_mute: impl FnOnce(),
        stop_recorder: impl FnOnce(),
    ) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.apply_mute(&on_mute, |m| {
            m.disarm();
            withdraw_mute();
            None
        });

        if matches!(*state, RecordingState::Recording { .. }) {
            *state = RecordingState::Idle;
            drop(state);
            stop_recorder();
        }
        self.apply_mute(&on_mute, MuteState::unmute_if_inactive);
    }

    pub(crate) fn finish_start_sound(&self, session_id: u64, on_mute: impl FnOnce(bool)) {
        self.apply_mute(on_mute, |m| m.mark_sound_done(session_id));
    }

    pub(crate) fn remove_mute(&self, on_mute: impl FnOnce(bool)) {
        self.apply_mute(on_mute, MuteState::clear);
    }

    pub(crate) fn clear_mute_for_stream_close(&self, on_mute: impl FnOnce(bool)) {
        self.apply_mute(on_mute, MuteState::clear_for_stream_close);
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
    /// Highest session ID already stopped/cancelled; late sound-done signals
    /// for `id <= cleared_through` are ignored.
    cleared_through: u64,
    /// A feedback worker for a newer session (`id > cleared_through`) finished
    /// its start sound before `try_start` acquired the recorder state lock.
    pending_sound_done: Option<u64>,
}

impl MuteState {
    pub(crate) fn begin_session(
        &mut self,
        id: u64,
        mute_enabled: bool,
        wait_for_sound: bool,
    ) -> Option<bool> {
        let already_done = !wait_for_sound || self.pending_sound_done == Some(id);
        if self.pending_sound_done == Some(id) {
            self.pending_sound_done = None;
        }
        self.active = Some(MuteSession {
            id,
            mute_enabled,
            stream_ready: false,
            sound_done: already_done,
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
        if let Some(session) = self.active.as_mut() {
            if session.id != id {
                return None;
            }
            session.sound_done = true;
            if session.mute_enabled && session.stream_ready && !self.muted {
                self.muted = true;
                return Some(true);
            }
            return None;
        }
        // Session not registered yet (e.g. `try_start` is waiting for an idle
        // lazy-close to finish): remember completion for a strictly newer session.
        if id > self.cleared_through {
            self.pending_sound_done = Some(self.pending_sound_done.map_or(id, |p| p.max(id)));
        }
        None
    }

    pub(crate) fn clear(&mut self) -> Option<bool> {
        self.disarm();
        self.unmute_if_inactive()
    }

    /// Ends the session, so nothing mutes for it any more, but leaves the system
    /// audio as it is: [`unmute_if_inactive`](Self::unmute_if_inactive) follows.
    fn disarm(&mut self) {
        if let Some(session) = self.active.take() {
            self.cleared_through = self.cleared_through.max(session.id);
        }
        if let Some(id) = self.pending_sound_done.take() {
            self.cleared_through = self.cleared_through.max(id);
        }
    }

    /// Unmutes, unless a newer session has begun: it already did.
    fn unmute_if_inactive(&mut self) -> Option<bool> {
        if self.active.is_none() && self.muted {
            self.muted = false;
            Some(false)
        } else {
            None
        }
    }

    /// Clears any active session and unmutes when an idle stream closes, while
    /// preserving a `pending_sound_done` signal from a brand-new dictation
    /// whose `try_start` is waiting on the recorder state lock.
    pub(crate) fn clear_for_stream_close(&mut self) -> Option<bool> {
        if let Some(session) = self.active.take() {
            self.cleared_through = self.cleared_through.max(session.id);
        }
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

    // #143 review (finding 2): a previous dictation's lazy-close timer racing
    // with the next recording's start must not wipe the new mute session,
    // regardless of which side acquires the recorder state lock first.
    #[test]
    fn lazy_close_racing_with_start_cannot_clear_new_mute_session() {
        use super::{MuteSessionConfig, RecordingLifecycle};
        use std::sync::{Arc, Mutex};

        // Case A: lazy-close acquires the state lock first (closing the idle
        // previous stream), even after the new session's feedback thread already
        // finished its start cue; try_start runs next and must still mute.
        let lifecycle = Arc::new(RecordingLifecycle::new());
        let mute_calls = Arc::new(Mutex::new(Vec::<bool>::new()));
        let record_mute = {
            let mute_calls = Arc::clone(&mute_calls);
            move |m: bool| mute_calls.lock().unwrap().push(m)
        };

        let stale_gen = lifecycle.next_close_generation();
        // New session's feedback thread finishes before try_start gets the lock.
        lifecycle.finish_start_sound(2, &record_mute);
        // Previous lazy-close timer runs while recorder is still idle.
        lifecycle.lazy_close_if_current(stale_gen, || {
            lifecycle.clear_mute_for_stream_close(&record_mute);
        });
        // try_start now acquires the state lock, invalidates lazy close,
        // registers session 2, opens the stream, and applies mute.
        lifecycle
            .try_start(
                "transcribe",
                MuteSessionConfig {
                    session_id: 2,
                    mute_enabled: true,
                    wait_for_sound: true,
                },
                &record_mute,
                || Ok(()),
            )
            .unwrap();
        assert_eq!(*mute_calls.lock().unwrap(), vec![true]);

        // Case B: try_start acquires the state lock first, advancing
        // close_generation; the stale lazy-close timer arriving afterwards must
        // not close the stream or clear session 3's mute.
        let lifecycle = Arc::new(RecordingLifecycle::new());
        let mute_calls = Arc::new(Mutex::new(Vec::<bool>::new()));
        let record_mute = {
            let mute_calls = Arc::clone(&mute_calls);
            move |m: bool| mute_calls.lock().unwrap().push(m)
        };

        let stale_gen = lifecycle.next_close_generation();
        lifecycle
            .try_start(
                "transcribe",
                MuteSessionConfig {
                    session_id: 3,
                    mute_enabled: true,
                    wait_for_sound: true,
                },
                &record_mute,
                || Ok(()),
            )
            .unwrap();
        let mut closed_stream = false;
        lifecycle.lazy_close_if_current(stale_gen, || {
            closed_stream = true;
            lifecycle.clear_mute_for_stream_close(&record_mute);
        });
        assert!(!closed_stream, "stale lazy-close must be ignored");
        lifecycle.finish_start_sound(3, &record_mute);
        assert_eq!(*mute_calls.lock().unwrap(), vec![true]);
    }

    // #143 review (finding 3): cancel must disarm the mute session before
    // publishing Idle or waiting on stop_recorder, so a cue finishing while
    // recorder shutdown is blocked can never mute system audio.
    #[test]
    fn cancel_clears_mute_before_idle_and_blocks_waking_cue_during_recorder_shutdown() {
        use super::{MuteSessionConfig, RecordingLifecycle};
        use std::sync::{mpsc, Arc, Mutex};

        let lifecycle = Arc::new(RecordingLifecycle::new());
        let mute_calls = Arc::new(Mutex::new(Vec::<bool>::new()));

        lifecycle
            .try_start(
                "transcribe",
                MuteSessionConfig {
                    session_id: 1,
                    mute_enabled: true,
                    wait_for_sound: true,
                },
                |m| mute_calls.lock().unwrap().push(m),
                || Ok(()),
            )
            .unwrap();
        assert!(mute_calls.lock().unwrap().is_empty());

        let (entered_stop_tx, entered_stop_rx) = mpsc::channel();
        let (release_stop_tx, release_stop_rx) = mpsc::channel();

        let cancel_thread = {
            let lifecycle = Arc::clone(&lifecycle);
            let mute_calls = Arc::clone(&mute_calls);
            std::thread::spawn(move || {
                lifecycle.cancel(
                    |m| mute_calls.lock().unwrap().push(m),
                    || {},
                    || {
                        entered_stop_tx.send(()).unwrap();
                        release_stop_rx.recv().unwrap();
                    },
                );
            })
        };

        // Wait until cancel has published Idle and is blocked inside stop_recorder.
        entered_stop_rx.recv().unwrap();
        assert!(!lifecycle.is_recording());

        // Start cue finishes sleeping while stop_recorder is still blocked.
        lifecycle.finish_start_sound(1, |m| mute_calls.lock().unwrap().push(m));

        // Let stop_recorder finish and join.
        release_stop_tx.send(()).unwrap();
        cancel_thread.join().unwrap();

        assert!(
            mute_calls.lock().unwrap().is_empty(),
            "waking cue during recorder shutdown must never apply mute"
        );
    }

    // #143 review: system audio comes back once the microphone no longer
    // captures, so what was muted never ends up in the recording.
    #[test]
    fn cancel_stops_the_capture_before_unmuting() {
        use super::{MuteSessionConfig, RecordingLifecycle};
        use std::sync::Mutex;

        let lifecycle = RecordingLifecycle::new();
        let steps = Mutex::new(Vec::new());
        let on_mute = |m| {
            steps
                .lock()
                .unwrap()
                .push(if m { "mute" } else { "unmute" })
        };
        let mute = MuteSessionConfig {
            session_id: 1,
            mute_enabled: true,
            wait_for_sound: false,
        };
        lifecycle
            .try_start("transcribe", mute, on_mute, || Ok(()))
            .unwrap();
        lifecycle.cancel(
            on_mute,
            || {},
            || {
                assert!(!lifecycle.is_recording());
                // A start sound waking up now must not mute again.
                lifecycle.finish_start_sound(1, on_mute);
                steps.lock().unwrap().push("capture stopped");
            },
        );
        assert_eq!(
            *steps.lock().unwrap(),
            ["mute", "capture stopped", "unmute"]
        );
    }

    // #143 review: the system mute command hangs, either in the start itself or
    // in the thread that waited for the start sound. The cancel comes from the
    // coordinator and must still stop the capture.
    fn cancel_behind_a_stuck_mute_command(wait_for_sound: bool) {
        use super::{MuteSessionConfig, RecordingLifecycle, SystemMute};
        use std::sync::{mpsc, Arc, Mutex};
        use std::time::Duration;

        let (entered_tx, entered) = mpsc::channel();
        let (unblock, blocked) = mpsc::channel::<()>();
        let blocked = Mutex::new(blocked);
        let (done_tx, done) = mpsc::channel();
        let (entered_tx, done_tx) = (Mutex::new(entered_tx), Mutex::new(done_tx));
        let queue = SystemMute::new(move |m| {
            if m {
                entered_tx.lock().unwrap().send(()).unwrap();
                blocked.lock().unwrap().recv().unwrap();
            }
            done_tx.lock().unwrap().send(m).unwrap();
        });
        let lifecycle = Arc::new(RecordingLifecycle::new());
        let mute = MuteSessionConfig {
            session_id: 1,
            mute_enabled: true,
            wait_for_sound,
        };
        let (started_tx, started) = mpsc::channel();
        let (go_on, resume) = mpsc::channel::<()>();
        let (stopped_tx, stopped) = mpsc::channel();
        let coordinator = {
            let (lifecycle, queue) = (Arc::clone(&lifecycle), queue.clone());
            std::thread::spawn(move || {
                lifecycle
                    .try_start("transcribe", mute, |m| queue.set(m), || Ok(()))
                    .unwrap();
                started_tx.send(()).unwrap();
                resume.recv().unwrap();
                lifecycle.cancel(
                    |m| queue.set(m),
                    || queue.withdraw(),
                    || stopped_tx.send(()).unwrap(),
                );
            })
        };
        let sound = wait_for_sound.then(|| {
            started.recv().unwrap();
            let (lifecycle, queue) = (Arc::clone(&lifecycle), queue.clone());
            std::thread::spawn(move || {
                lifecycle.finish_start_sound(1, |m| queue.set(m));
            })
        });
        entered.recv().unwrap();
        go_on.send(()).unwrap();
        // The timeout only bounds the failure.
        let capture_stopped = stopped.recv_timeout(Duration::from_secs(5)).is_ok();
        unblock.send(()).unwrap();
        coordinator.join().unwrap();
        if let Some(sound) = sound {
            sound.join().unwrap();
        }
        assert!(capture_stopped, "still capturing behind the mute command");
        // Once it answers, the sound does not stay off.
        assert_eq!([done.recv().unwrap(), done.recv().unwrap()], [true, false]);
    }

    #[test]
    fn cancel_stops_the_capture_while_the_mute_of_the_start_is_stuck() {
        cancel_behind_a_stuck_mute_command(false);
    }

    #[test]
    fn cancel_stops_the_capture_while_the_mute_after_the_start_sound_is_stuck() {
        cancel_behind_a_stuck_mute_command(true);
    }

    /// A backend that logs each command, then waits for `go_on` to be used.
    fn held_backend() -> (
        super::SystemMute,
        std::sync::mpsc::Receiver<bool>,
        std::sync::mpsc::Sender<()>,
    ) {
        let (began_tx, began) = std::sync::mpsc::channel();
        let (go_on, held) = std::sync::mpsc::channel::<()>();
        let mute = super::SystemMute::new(move |m| {
            let _ = began_tx.send(m);
            let _ = held.recv();
        });
        (mute, began, go_on)
    }

    fn session(session_id: u64) -> super::MuteSessionConfig {
        super::MuteSessionConfig {
            session_id,
            mute_enabled: true,
            wait_for_sound: true,
        }
    }

    // #143 review: B asks for its mute while the unmute of A is stuck, then B is
    // cancelled and C starts. B's mute must not run during C.
    #[test]
    fn mute_of_an_ended_dictation_never_runs_in_the_next_one() {
        let (mute, began, go_on) = held_backend();
        let set = |m| mute.set(m);
        let lifecycle = super::RecordingLifecycle::new();
        let start = |id| {
            lifecycle
                .try_start("transcribe", session(id), set, || Ok(()))
                .unwrap()
        };
        start(1);
        lifecycle.finish_start_sound(1, set);
        assert!(began.recv().unwrap());
        go_on.send(()).unwrap();
        lifecycle.cancel(set, || mute.withdraw(), || {});
        assert!(!began.recv().unwrap(), "the unmute of A, now stuck");

        start(2);
        lifecycle.finish_start_sound(2, set);
        lifecycle.cancel(set, || mute.withdraw(), || {});
        start(3);
        drop(go_on);
        assert!(mute.wait_unmuted(std::time::Duration::from_secs(5)));
        assert_eq!(began.try_iter().collect::<Vec<_>>(), [] as [bool; 0]);

        lifecycle.finish_start_sound(3, set);
        assert!(began.recv().unwrap(), "C still mutes");
    }

    // The same, but the mute of B is already running: it is undone.
    #[test]
    fn mute_running_when_its_dictation_ends_is_undone() {
        let (mute, began, go_on) = held_backend();
        let set = |m| mute.set(m);
        let lifecycle = super::RecordingLifecycle::new();
        lifecycle
            .try_start("transcribe", session(2), set, || Ok(()))
            .unwrap();
        lifecycle.finish_start_sound(2, set);
        assert!(began.recv().unwrap(), "the mute of B, now stuck");
        lifecycle.cancel(set, || mute.withdraw(), || {});
        lifecycle
            .try_start("transcribe", session(3), set, || Ok(()))
            .unwrap();
        assert!(!mute.wait_unmuted(std::time::Duration::ZERO));
        drop(go_on);
        assert!(mute.wait_unmuted(std::time::Duration::from_secs(5)));
        assert_eq!(began.try_iter().collect::<Vec<_>>(), [false]);
    }

    /// Waits until no command is running or due.
    fn settle(mute: &super::SystemMute) {
        drop(
            mute.shared
                .1
                .wait_while(mute.lock(), |t| {
                    t.running.is_some() || t.wanted() != t.applied
                })
                .unwrap(),
        );
    }

    // #143 review: B asks for its mute while the unmute of A is stuck, then B is
    // cancelled. The unmute ends while the capture of B is still stopping.
    #[test]
    fn mute_not_started_yet_is_withdrawn_by_the_cancel() {
        let (mute, began, go_on) = held_backend();
        let set = |m| mute.set(m);
        let withdraw = || mute.withdraw();
        let lifecycle = super::RecordingLifecycle::new();
        let start = |id| {
            lifecycle
                .try_start("transcribe", session(id), set, || Ok(()))
                .unwrap();
            lifecycle.finish_start_sound(id, set);
        };
        start(1);
        assert!(began.recv().unwrap());
        go_on.send(()).unwrap();
        lifecycle.cancel(set, withdraw, || {});
        assert!(!began.recv().unwrap(), "the unmute of A, now stuck");

        start(2);
        lifecycle.cancel(set, withdraw, || {
            drop(go_on);
            settle(&mute);
            assert_eq!(began.try_iter().collect::<Vec<_>>(), [] as [bool; 0]);
        });
        settle(&mute);
        assert_eq!(began.try_iter().collect::<Vec<_>>(), [] as [bool; 0]);
    }

    // The same, but its mute is running or applied: it stays until the capture
    // has stopped.
    #[test]
    fn mute_already_started_is_undone_only_once_the_capture_stopped() {
        for applied in [false, true] {
            let (mute, began, go_on) = held_backend();
            let set = |m| mute.set(m);
            let lifecycle = super::RecordingLifecycle::new();
            lifecycle
                .try_start("transcribe", session(1), set, || Ok(()))
                .unwrap();
            lifecycle.finish_start_sound(1, set);
            assert!(began.recv().unwrap());
            if applied {
                go_on.send(()).unwrap();
                settle(&mute);
            }
            lifecycle.cancel(
                set,
                || mute.withdraw(),
                || {
                    drop(go_on);
                    settle(&mute);
                    assert_eq!(began.try_iter().collect::<Vec<_>>(), [] as [bool; 0]);
                },
            );
            settle(&mute);
            assert_eq!(began.try_iter().collect::<Vec<_>>(), [false]);
        }
    }

    // #143 review: an update that does not install while a dictation is muted.
    // It is muted again, unless it ended meanwhile.
    fn commands_after_an_aborted_exit(ended_meanwhile: bool) -> Vec<bool> {
        let (mute, began, go_on) = held_backend();
        drop(go_on);
        let set = |m| mute.set(m);
        let lifecycle = super::RecordingLifecycle::new();
        lifecycle
            .try_start("transcribe", session(1), set, || Ok(()))
            .unwrap();
        lifecycle.finish_start_sound(1, set);
        settle(&mute);
        mute.close();
        settle(&mute);
        assert_eq!(began.try_iter().collect::<Vec<_>>(), [true, false]);
        if ended_meanwhile {
            lifecycle.cancel(set, || mute.withdraw(), || {});
        }
        mute.reopen();
        settle(&mute);
        began.try_iter().collect()
    }

    #[test]
    fn aborted_exit_mutes_again_a_dictation_still_recording() {
        assert_eq!(commands_after_an_aborted_exit(false), [true]);
    }

    #[test]
    fn aborted_exit_mutes_nothing_once_the_dictation_ended() {
        assert_eq!(commands_after_an_aborted_exit(true), [] as [bool; 0]);
    }
}
