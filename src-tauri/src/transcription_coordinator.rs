use crate::actions::ACTION_MAP;
use crate::managers::audio::AudioRecordingManager;
use log::{debug, error, warn};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

const DEBOUNCE: Duration = Duration::from_millis(30);

/// Which cancels an input comes after: taken the moment Dictus receives it
/// ([`received`]), before any settings lookup, and carried to the coordinator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Received(pub(crate) u64);

/// Commands processed sequentially by the coordinator thread.
enum Command {
    Input(Input),
    /// Wakes the thread after a cancel; [`DictationCancel`] holds its state.
    Cancel,
    ProcessingFinished,
    #[cfg(test)]
    Run(Box<dyn FnOnce() + Send>),
}

struct Input {
    received: Received,
    binding_id: String,
    hotkey_string: String,
    is_pressed: bool,
    push_to_talk: bool,
}

/// Pipeline lifecycle, owned exclusively by the coordinator thread.
enum Stage {
    Idle,
    Recording(String), // binding_id
    Processing,
}

/// Which producer currently owns the transcription engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    None,
    /// Live dictation: recording or the async transcribe-paste pipeline.
    Dictation,
    /// An imported-file transcription job.
    File,
}

/// Mutual exclusion between the two producers of transcription work.
///
/// Live dictation and imported-file jobs both end up in
/// `TranscriptionManager::transcribe`, and the surrounding lifecycle UI (tray
/// icon, overlay, history) assumes a single job at a time. This is the single
/// lock both sides check, so neither can start while the other holds the
/// engine. The dictation side is driven from the coordinator thread alongside
/// its `Stage`; the file side is claimed and released by the import command.
pub struct TranscriptionActivity {
    owner: Mutex<Owner>,
}

impl TranscriptionActivity {
    pub fn new() -> Self {
        Self {
            owner: Mutex::new(Owner::None),
        }
    }

    /// Claim the engine for an imported-file job.
    /// Returns `false` when live dictation (or another job) already owns it.
    pub fn try_begin_file(&self) -> bool {
        let mut owner = self.owner.lock().unwrap();
        if *owner == Owner::None {
            *owner = Owner::File;
            true
        } else {
            false
        }
    }

    pub fn end_file(&self) {
        let mut owner = self.owner.lock().unwrap();
        if *owner == Owner::File {
            *owner = Owner::None;
        }
    }

    pub fn is_file_active(&self) -> bool {
        *self.owner.lock().unwrap() == Owner::File
    }

    /// Claim the engine for live dictation. Returns `false` when a file job
    /// holds it, in which case the caller must not start recording.
    fn try_begin_dictation(&self) -> bool {
        let mut owner = self.owner.lock().unwrap();
        if *owner == Owner::None {
            *owner = Owner::Dictation;
            true
        } else {
            false
        }
    }

    fn end_dictation(&self) {
        let mut owner = self.owner.lock().unwrap();
        if *owner == Owner::Dictation {
            *owner = Owner::None;
        }
    }
}

impl Default for TranscriptionActivity {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PipelineStatus {
    Active,
    Committed,
    Cancelled,
}

struct CancelShared {
    /// Counts cancels.
    epoch: u64,
    /// The cancels the coordinator has cleaned up after.
    settled: u64,
    next_id: u64,
    pipelines: Vec<(u64, PipelineStatus)>,
}

/// Cancellation of the live dictation, from the press (#149) until its text is
/// pasted (#27, #137). A cancel applies to every input received before it; the
/// coordinator then stops what runs ([`settle`](Self::settle)). The overlay's cancel button and the tray's Cancel stay
/// available while the audio is transcribed and post-processed; cancelling then
/// discards the result: nothing is pasted or saved, an HTTP post-processing
/// request is dropped, and embedded inference stops early while keeping the
/// pipeline busy until its blocking thread exits.
///
/// Each pipeline takes a [`CancelToken`] when it starts. Cancellation and
/// commit (`CancelToken::try_commit`) serialize on the same mutex so they are
/// mutually exclusive: whoever wins decides whether paste and persistence run.
#[derive(Clone)]
pub struct DictationCancel {
    /// Same value as `epoch`, for a signal handler, which cannot take the lock.
    count: Arc<AtomicU64>,
    epoch_tx: Arc<tokio::sync::watch::Sender<u64>>,
    shared: Arc<Mutex<CancelShared>>,
}

impl DictationCancel {
    pub fn new() -> Self {
        Self {
            count: Arc::new(AtomicU64::new(0)),
            epoch_tx: Arc::new(tokio::sync::watch::Sender::new(0)),
            shared: Arc::new(Mutex::new(CancelShared {
                epoch: 0,
                settled: 0,
                next_id: 0,
                pipelines: Vec::new(),
            })),
        }
    }

    fn lock(&self) -> MutexGuard<'_, CancelShared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn received(&self) -> Received {
        Received(self.count.load(Ordering::SeqCst))
    }

    /// Whether a cancel came that the coordinator has not cleaned up after yet:
    /// what runs now is cancelled.
    pub fn is_pending(&self) -> bool {
        let shared = self.lock();
        shared.epoch != shared.settled
    }

    /// Coordinator only, before it handles a command. Returns whether cancels
    /// came since the last call: all that runs now is older and must stop, and
    /// what starts next is not concerned.
    fn settle(&self) -> bool {
        let mut shared = self.lock();
        let pending = shared.epoch != shared.settled;
        shared.settled = shared.epoch;
        pending
    }

    /// A token for the pipeline of the dictation that just stopped recording,
    /// already cancelled if a cancel is pending. The pipeline counts as in
    /// flight until the token and all its clones are dropped.
    pub fn token(&self) -> CancelToken {
        let mut shared = self.lock();
        let id = shared.next_id;
        shared.next_id += 1;
        let start = shared.settled;
        let status = if shared.epoch == shared.settled {
            PipelineStatus::Active
        } else {
            PipelineStatus::Cancelled
        };
        shared.pipelines.push((id, status));
        let rx = self.epoch_tx.subscribe();
        CancelToken {
            rx,
            start,
            inner: Arc::new(TokenInner {
                id,
                shared: Arc::clone(&self.shared),
            }),
        }
    }

    /// Cancels every active (uncommitted) pipeline started so far.
    /// Returns whether any pipeline was in flight.
    pub fn cancel(&self) -> bool {
        let mut shared = self.lock();
        shared.epoch += 1;
        self.count.store(shared.epoch, Ordering::SeqCst);
        let in_flight = !shared.pipelines.is_empty();
        for (_, status) in &mut shared.pipelines {
            if *status == PipelineStatus::Active {
                *status = PipelineStatus::Cancelled;
            }
        }
        self.epoch_tx.send_replace(shared.epoch);
        in_flight
    }
}

impl Default for DictationCancel {
    fn default() -> Self {
        Self::new()
    }
}

struct TokenInner {
    id: u64,
    shared: Arc<Mutex<CancelShared>>,
}

impl Drop for TokenInner {
    fn drop(&mut self) {
        let mut shared = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        shared.pipelines.retain(|(id, _)| *id != self.id);
    }
}

#[derive(Clone)]
pub struct CancelToken {
    rx: tokio::sync::watch::Receiver<u64>,
    start: u64,
    inner: Arc<TokenInner>,
}

impl CancelToken {
    pub fn is_cancelled(&self) -> bool {
        let shared = self.inner.shared.lock().unwrap_or_else(|e| e.into_inner());
        shared
            .pipelines
            .iter()
            .find(|(id, _)| *id == self.inner.id)
            .is_some_and(|(_, status)| *status == PipelineStatus::Cancelled)
    }

    /// Atomically commits this pipeline if it is still active.
    ///
    /// Returns `true` if commit won (at most once per pipeline); subsequent
    /// [`DictationCancel::cancel`] calls will not flip this token to cancelled.
    /// Returns `false` if cancellation already won or this token already committed.
    pub fn try_commit(&self) -> bool {
        let mut shared = self.inner.shared.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, status)) = shared
            .pipelines
            .iter_mut()
            .find(|(id, _)| *id == self.inner.id)
        {
            if *status == PipelineStatus::Active {
                *status = PipelineStatus::Committed;
                return true;
            }
        }
        false
    }

    /// Runs `work` unless the pipeline is cancelled first, in which case
    /// `work` is dropped (aborting it) and `None` is returned.
    pub async fn run<F: std::future::Future>(&self, work: F) -> Option<F::Output> {
        if self.is_cancelled() {
            return None;
        }
        let mut rx = self.rx.clone();
        let start = self.start;
        tokio::select! {
            biased;
            // A closed channel (app shutting down) disables this branch.
            Ok(_) = rx.wait_for(|e| *e != start) => None,
            out = work => Some(out),
        }
    }

    /// Runs blocking `work` on Tokio's blocking pool, passing a clone of this
    /// token so `work` can check [`is_cancelled`](Self::is_cancelled) and stop
    /// early. Unlike [`run`](Self::run), cancellation never detaches the
    /// blocking task: this future awaits the blocking thread until it returns,
    /// keeping the pipeline busy until the worker has actually exited.
    pub async fn run_blocking<T, F>(&self, work: F) -> Result<Option<T>, tokio::task::JoinError>
    where
        T: Send + 'static,
        F: FnOnce(CancelToken) -> T + Send + 'static,
    {
        if self.is_cancelled() {
            return Ok(None);
        }
        let tok = self.clone();
        let out = tokio::task::spawn_blocking(move || work(tok)).await?;
        if self.is_cancelled() {
            Ok(None)
        } else {
            Ok(Some(out))
        }
    }
}

/// What the coordinator drives: the app, or a fake in tests.
pub(crate) trait Dictation: Send + 'static {
    /// Starts recording. May fail: check [`is_recording`](Self::is_recording).
    fn start(&self, binding_id: &str, hotkey_string: &str);
    /// Ends the recording and starts its pipeline. `false` if it could not.
    fn stop(&self, binding_id: &str, hotkey_string: &str) -> bool;
    fn is_recording(&self) -> bool;
    /// Drops the recording, if any, and brings the UI back to idle.
    fn abort(&self, pipeline_running: bool);
    /// The dictation is over: lets go of what it held.
    fn release(&self);
}

/// Serialises all transcription lifecycle events through a single thread
/// to eliminate race conditions between keyboard shortcuts, signals, cancels,
/// and the async transcribe-paste pipeline.
pub struct TranscriptionCoordinator {
    tx: Sender<Command>,
    cancel: DictationCancel,
    /// Runs once inside [`cancel`](Self::cancel), after it took effect and
    /// before the coordinator is told.
    #[cfg(test)]
    pub(crate) during_cancel: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

pub fn is_transcribe_binding(id: &str) -> bool {
    id == "transcribe" || id == "transcribe_with_post_process" || id.starts_with("smart_mode_")
}

/// Call first when an input reaches Dictus: a cancel that comes while the input
/// is still being resolved then applies to it (#149).
pub fn received(app: &AppHandle) -> Received {
    app.try_state::<TranscriptionCoordinator>()
        .map_or(Received(0), |c| c.received())
}

/// The coordinator thread's state.
struct Worker<D> {
    dictation: D,
    cancel: DictationCancel,
    stage: Stage,
    /// Last press handled, and the cancels it came after.
    last_press: Option<(Instant, Received)>,
}

impl<D: Dictation> Worker<D> {
    fn handle(&mut self, cmd: Command) {
        // First, whatever the command: what runs now is older than the cancel,
        // and a press waiting behind it must find the app idle.
        if self.cancel.settle() {
            self.abort();
        }
        match cmd {
            Command::Input(input) => self.input(input),
            Command::Cancel => {}
            Command::ProcessingFinished => {
                self.stage = Stage::Idle;
                self.dictation.release();
            }
            #[cfg(test)]
            Command::Run(f) => f(),
        }
    }

    fn abort(&mut self) {
        let processing = matches!(self.stage, Stage::Processing);
        self.dictation.abort(processing);
        // While processing, the pipeline stays busy until it reports its end.
        if matches!(self.stage, Stage::Recording(_)) {
            self.stage = Stage::Idle;
            self.dictation.release();
        }
    }

    fn input(&mut self, input: Input) {
        let binding_id = &input.binding_id;
        // Releases too: an old one must not end a newer recording. And before
        // the debounce: a cancelled press must not hide the next one.
        if input.received != self.cancel.received() {
            debug!("Dropped input for '{binding_id}': cancelled before it was handled");
            return;
        }
        if input.is_pressed {
            // Debounce rapid-fire press events (key repeat / double-tap), but
            // not across a cancel. Releases are never debounced (push-to-talk).
            let now = Instant::now();
            if self
                .last_press
                .is_some_and(|(t, r)| r == input.received && now.duration_since(t) < DEBOUNCE)
            {
                debug!("Debounced press for '{binding_id}'");
                return;
            }
            self.last_press = Some((now, input.received));
        }

        let recording = matches!(&self.stage, Stage::Recording(id) if id == binding_id);
        if input.push_to_talk {
            if input.is_pressed && matches!(self.stage, Stage::Idle) {
                self.start(&input);
            } else if !input.is_pressed && recording {
                self.stop(&input);
            }
        } else if input.is_pressed {
            if matches!(self.stage, Stage::Idle) {
                self.start(&input);
            } else if recording {
                self.stop(&input);
            } else {
                debug!("Ignoring press for '{binding_id}': pipeline busy");
            }
        }
    }

    fn start(&mut self, input: &Input) {
        self.dictation
            .start(&input.binding_id, &input.hotkey_string);
        if self.dictation.is_recording() {
            self.stage = Stage::Recording(input.binding_id.clone());
        } else {
            debug!(
                "Start for '{}' did not begin recording; staying idle",
                input.binding_id
            );
            self.dictation.release();
        }
    }

    fn stop(&mut self, input: &Input) {
        if self.dictation.stop(&input.binding_id, &input.hotkey_string) {
            self.stage = Stage::Processing;
        }
    }
}

impl TranscriptionCoordinator {
    pub fn new(app: AppHandle, cancel: DictationCancel) -> Self {
        Self::spawn(app, cancel)
    }

    pub(crate) fn spawn(dictation: impl Dictation, cancel: DictationCancel) -> Self {
        let (tx, rx) = mpsc::channel();
        let mut worker = Worker {
            dictation,
            cancel: cancel.clone(),
            stage: Stage::Idle,
            last_press: None,
        };

        thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                while let Ok(cmd) = rx.recv() {
                    worker.handle(cmd);
                }
                debug!("Transcription coordinator exited");
            }));
            if let Err(e) = result {
                error!("Transcription coordinator panicked: {e:?}");
            }
        });

        Self {
            tx,
            cancel,
            #[cfg(test)]
            during_cancel: Mutex::new(None),
        }
    }

    pub(crate) fn received(&self) -> Received {
        self.cancel.received()
    }

    /// The value [`received`](Self::received) reads, for a signal handler.
    #[cfg(unix)]
    pub(crate) fn cancel_count(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.cancel.count)
    }

    fn send(&self, cmd: Command) {
        if self.tx.send(cmd).is_err() {
            warn!("Transcription coordinator channel closed");
        }
    }

    /// Send a keyboard/signal input event for a transcribe binding, with what
    /// [`received`] returned when it came in.
    /// For signal-based toggles, use `is_pressed: true` and `push_to_talk: false`.
    pub fn send_input(
        &self,
        received: Received,
        binding_id: &str,
        hotkey_string: &str,
        is_pressed: bool,
        push_to_talk: bool,
    ) {
        self.send(Command::Input(Input {
            received,
            binding_id: binding_id.to_string(),
            hotkey_string: hotkey_string.to_string(),
            is_pressed,
            push_to_talk,
        }));
    }

    /// Cancels every input received so far and what came of it: a press still
    /// waiting, a start, a recording, a pipeline that has not pasted yet. Takes
    /// effect at once and never waits; the coordinator thread, which is also
    /// the only one to start a recording, then closes the microphone and the UI.
    pub fn cancel(&self) {
        self.cancel.cancel();
        #[cfg(test)]
        {
            let during_cancel = self.during_cancel.lock().unwrap().take();
            if let Some(f) = during_cancel {
                f();
            }
        }
        self.send(Command::Cancel);
    }

    pub fn notify_processing_finished(&self) {
        self.send(Command::ProcessingFinished);
    }
}

/// Release the dictation claim on the shared engine, if this app has one, and
/// let the feedback output close.
fn release_dictation(app: &AppHandle) {
    if let Some(activity) = app.try_state::<Arc<TranscriptionActivity>>() {
        activity.end_dictation();
    }
    crate::audio_feedback::end_session();
}

fn action_for(binding_id: &str) -> Option<Arc<dyn crate::actions::ShortcutAction>> {
    if let Some(mode_id) = binding_id.strip_prefix("smart_mode_") {
        return Some(Arc::new(crate::actions::SmartModeAction {
            mode_id: mode_id.to_string(),
        }));
    }
    let action = ACTION_MAP.get(binding_id).cloned();
    if action.is_none() {
        warn!("No action in ACTION_MAP for '{binding_id}'");
    }
    action
}

impl Dictation for AppHandle {
    fn start(&self, binding_id: &str, hotkey_string: &str) {
        // An imported-file job owns the engine for its whole run; starting a
        // dictation on top of it would fight over the same model and overlay.
        if let Some(activity) = self.try_state::<Arc<TranscriptionActivity>>() {
            if !activity.try_begin_dictation() {
                warn!("Ignoring start for '{binding_id}': a file transcription is running");
                return;
            }
        }
        if let Some(action) = action_for(binding_id) {
            action.start(self, binding_id, hotkey_string);
        }
    }

    fn stop(&self, binding_id: &str, hotkey_string: &str) -> bool {
        let action = action_for(binding_id);
        if let Some(action) = &action {
            action.stop(self, binding_id, hotkey_string);
        }
        action.is_some()
    }

    fn is_recording(&self) -> bool {
        self.try_state::<Arc<AudioRecordingManager>>()
            .is_some_and(|a| a.is_recording())
    }

    fn abort(&self, pipeline_running: bool) {
        crate::utils::abort_dictation(self, pipeline_running);
    }

    fn release(&self) {
        release_dictation(self);
    }
}

#[cfg(test)]
mod cancel_tests {
    //! #27: cancelling while the dictation is transcribed or post-processed
    //! must keep its text from being pasted.
    use super::DictationCancel;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn cancel_reaches_a_running_pipeline_only() {
        let cancel = DictationCancel::new();
        assert!(!cancel.cancel(), "nothing in flight yet");
        assert!(cancel.settle());

        let token = cancel.token();
        assert!(
            !token.is_cancelled(),
            "an earlier cancel must not reach a later pipeline"
        );
        assert!(cancel.cancel(), "a pipeline was in flight");
        assert!(token.is_cancelled());
        assert!(token.clone().is_cancelled());

        drop(token);
        assert!(!cancel.cancel(), "the pipeline has ended");
        assert!(
            cancel.token().is_cancelled(),
            "a cancel not settled yet reaches a dictation stopping now"
        );
        assert!(cancel.settle());
        assert!(!cancel.token().is_cancelled());
    }

    #[test]
    fn in_flight_lasts_until_every_clone_is_dropped() {
        let cancel = DictationCancel::new();
        let token = cancel.token();
        let for_paste = token.clone();
        drop(token);
        assert!(cancel.cancel(), "the paste closure still holds a clone");
        drop(for_paste);
        assert!(!cancel.cancel());
    }

    #[tokio::test]
    async fn cancel_during_post_processing_drops_the_work() {
        let cancel = Arc::new(DictationCancel::new());
        let token = cancel.token();
        let pasted = Arc::new(AtomicBool::new(false));

        // A post-processing step that takes a while, then "pastes".
        let work = {
            let pasted = pasted.clone();
            async move {
                tokio::time::sleep(Duration::from_millis(300)).await;
                pasted.store(true, Ordering::SeqCst);
                "processed text"
            }
        };
        let canceller = {
            let cancel = cancel.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(50)).await;
                cancel.cancel();
            })
        };

        assert_eq!(token.run(work).await, None);
        canceller.await.unwrap();
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(
            !pasted.load(Ordering::SeqCst),
            "cancelled work must never paste"
        );
    }

    #[tokio::test]
    async fn cancel_before_post_processing_skips_it() {
        let cancel = DictationCancel::new();
        let token = cancel.token();
        cancel.cancel();
        let ran = AtomicBool::new(false);
        assert_eq!(
            token.run(async { ran.store(true, Ordering::SeqCst) }).await,
            None
        );
        assert!(!ran.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn uncancelled_work_completes() {
        let cancel = DictationCancel::new();
        let token = cancel.token();
        assert_eq!(token.run(async { 42 }).await, Some(42));
    }

    // #137 (priority 1): cancelling during embedded LLM inference must keep the
    // pipeline busy until the blocking worker actually exits, so a second
    // inference cannot run alongside an orphan blocking task.
    #[tokio::test]
    async fn cancel_during_blocking_work_waits_for_worker_before_releasing_guard() {
        let cancel = Arc::new(DictationCancel::new());
        let token = cancel.token();
        let worker_started = Arc::new(tokio::sync::Notify::new());
        let worker_running = Arc::new(AtomicBool::new(false));
        let worker_saw_cancel = Arc::new(AtomicBool::new(false));
        let guard_dropped_while_running = Arc::new(AtomicBool::new(false));

        struct BusyGuard {
            worker_running: Arc<AtomicBool>,
            dropped_while_running: Arc<AtomicBool>,
        }
        impl Drop for BusyGuard {
            fn drop(&mut self) {
                if self.worker_running.load(Ordering::SeqCst) {
                    self.dropped_while_running.store(true, Ordering::SeqCst);
                }
            }
        }

        let pipeline = {
            let token = token.clone();
            let worker_started = worker_started.clone();
            let worker_running = worker_running.clone();
            let worker_saw_cancel = worker_saw_cancel.clone();
            let guard_dropped_while_running = guard_dropped_while_running.clone();
            tokio::spawn(async move {
                let _guard = BusyGuard {
                    worker_running: worker_running.clone(),
                    dropped_while_running: guard_dropped_while_running,
                };
                token
                    .run_blocking(move |tok| {
                        worker_running.store(true, Ordering::SeqCst);
                        worker_started.notify_one();
                        // Simulate a token loop that checks cancel between steps,
                        // with one in-flight step taking ~80 ms before exiting.
                        for _ in 0..20 {
                            std::thread::sleep(Duration::from_millis(20));
                            if tok.is_cancelled() {
                                worker_saw_cancel.store(true, Ordering::SeqCst);
                                std::thread::sleep(Duration::from_millis(60));
                                break;
                            }
                        }
                        worker_running.store(false, Ordering::SeqCst);
                        "llm output"
                    })
                    .await
                    .unwrap()
            })
        };

        worker_started.notified().await;
        assert!(cancel.cancel());

        let result = pipeline.await.unwrap();
        assert_eq!(result, None, "cancelled blocking work must return None");
        assert!(
            !guard_dropped_while_running.load(Ordering::SeqCst),
            "pipeline busy guard must stay alive until the blocking worker exits"
        );
        assert!(
            !worker_running.load(Ordering::SeqCst),
            "blocking worker must have exited before pipeline returns"
        );
        assert!(
            worker_saw_cancel.load(Ordering::SeqCst),
            "blocking worker must observe cancellation to stop early"
        );
    }

    #[tokio::test]
    async fn cancel_before_blocking_work_never_spawns_it() {
        let cancel = DictationCancel::new();
        let token = cancel.token();
        cancel.cancel();
        let ran = Arc::new(AtomicBool::new(false));
        let ran_clone = ran.clone();
        let out = token
            .run_blocking(move |_| {
                ran_clone.store(true, Ordering::SeqCst);
                42
            })
            .await
            .unwrap();
        assert_eq!(out, None);
        assert!(!ran.load(Ordering::SeqCst));
    }

    // #137 (priority 2): once a pipeline commits at the single commit point, a
    // later cancel cannot flip it to cancelled; conversely, if cancel won first,
    // try_commit returns false.
    #[test]
    fn commit_point_is_mutually_exclusive_with_cancel() {
        let cancel = DictationCancel::new();

        // Cancel wins before commit.
        let tok_cancelled = cancel.token();
        assert!(cancel.cancel());
        assert!(!tok_cancelled.try_commit());
        assert!(tok_cancelled.is_cancelled());
        drop(tok_cancelled);
        assert!(cancel.settle());

        // Commit wins before cancel.
        let tok_committed = cancel.token();
        assert!(tok_committed.try_commit());
        assert!(
            !tok_committed.try_commit(),
            "commit point must succeed at most once"
        );
        // A cancel arriving after commit must not mark the committed token cancelled,
        // while still cancelling a newer active pipeline.
        let tok_newer = cancel.token();
        assert!(cancel.cancel());
        assert!(
            !tok_committed.is_cancelled(),
            "committed token must stay committed after a later cancel"
        );
        assert!(
            tok_newer.is_cancelled(),
            "newer active token must still be cancelled"
        );
    }
}

#[cfg(test)]
mod coordinator_tests {
    use super::{is_transcribe_binding, TranscriptionActivity};

    #[test]
    fn file_job_and_dictation_cannot_hold_the_engine_together() {
        let activity = TranscriptionActivity::new();

        assert!(activity.try_begin_file(), "idle engine must be claimable");
        assert!(activity.is_file_active());
        assert!(
            !activity.try_begin_dictation(),
            "dictation must not start while a file job owns the engine"
        );

        activity.end_file();
        assert!(!activity.is_file_active());
        assert!(
            activity.try_begin_dictation(),
            "engine must be claimable again once the file job releases it"
        );
        assert!(
            !activity.try_begin_file(),
            "a file job must not start while dictation owns the engine"
        );

        activity.end_dictation();
        assert!(activity.try_begin_file());
    }

    #[test]
    fn releasing_a_claim_you_do_not_hold_is_a_no_op() {
        let activity = TranscriptionActivity::new();

        assert!(activity.try_begin_file());
        // A stray dictation release must not hand the engine away mid-import.
        activity.end_dictation();
        assert!(activity.is_file_active());
        assert!(!activity.try_begin_dictation());
    }

    #[test]
    fn is_transcribe_binding_smart_mode_prefix() {
        assert!(
            is_transcribe_binding("smart_mode_mode_abc"),
            "smart_mode_ prefix must be recognized"
        );
        assert!(
            is_transcribe_binding("smart_mode_"),
            "bare smart_mode_ prefix must be recognized"
        );
        assert!(
            is_transcribe_binding("transcribe"),
            "transcribe must still be recognized"
        );
        assert!(
            is_transcribe_binding("transcribe_with_post_process"),
            "transcribe_with_post_process must still be recognized"
        );
        assert!(
            !is_transcribe_binding("cancel"),
            "cancel must not be a transcribe binding"
        );
        assert!(
            !is_transcribe_binding("test"),
            "test must not be a transcribe binding"
        );
    }
}

/// The coordinator without the app, for tests.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    type Hook = Box<dyn FnOnce() + Send>;

    /// Records what the coordinator asks for.
    #[derive(Clone, Default)]
    pub(crate) struct FakeApp {
        recording: Arc<AtomicBool>,
        log: Arc<Mutex<Vec<&'static str>>>,
        /// Runs once inside the next start, before the microphone is open.
        pub(super) before_open: Arc<Mutex<Option<Hook>>>,
    }

    impl FakeApp {
        pub(crate) fn is_recording(&self) -> bool {
            self.recording.load(Ordering::SeqCst)
        }

        pub(crate) fn log(&self) -> Vec<&'static str> {
            self.log.lock().unwrap().clone()
        }

        fn push(&self, step: &'static str) {
            self.log.lock().unwrap().push(step);
        }
    }

    impl Dictation for FakeApp {
        fn start(&self, _: &str, _: &str) {
            self.push("start");
            let before_open = self.before_open.lock().unwrap().take();
            if let Some(f) = before_open {
                f();
            }
            self.recording.store(true, Ordering::SeqCst);
        }

        fn stop(&self, _: &str, _: &str) -> bool {
            self.push("stop");
            self.recording.store(false, Ordering::SeqCst);
            true
        }

        fn is_recording(&self) -> bool {
            FakeApp::is_recording(self)
        }

        fn abort(&self, _: bool) {
            self.push("abort");
            self.recording.store(false, Ordering::SeqCst);
        }

        fn release(&self) {}
    }

    pub(crate) fn coordinator() -> (Arc<TranscriptionCoordinator>, FakeApp) {
        let app = FakeApp::default();
        let coordinator = TranscriptionCoordinator::spawn(app.clone(), DictationCancel::new());
        (Arc::new(coordinator), app)
    }

    impl TranscriptionCoordinator {
        /// A toggle press received now.
        pub(super) fn press(&self) {
            self.send_input(self.received(), "transcribe", "test", true, false);
        }

        /// Returns once every command sent so far has been handled.
        pub(crate) fn flush(&self) {
            let (tx, rx) = mpsc::channel();
            self.send(Command::Run(Box::new(move || tx.send(()).unwrap())));
            rx.recv().unwrap();
        }

        /// Keeps the coordinator busy until the returned sender is used.
        pub(super) fn hold(&self) -> Sender<()> {
            let (tx, rx) = mpsc::channel::<()>();
            self.send(Command::Run(Box::new(move || rx.recv().unwrap())));
            tx
        }
    }
}

#[cfg(test)]
mod press_cancel_tests {
    //! #149: a cancel applies to every press received before it, and to none
    //! received after it.
    use super::fake::coordinator;
    use std::sync::Arc;

    #[test]
    fn cancel_while_the_press_is_queued_never_opens_the_microphone() {
        let (coordinator, app) = coordinator();
        let gate = coordinator.hold();
        coordinator.press();
        coordinator.cancel();
        gate.send(()).unwrap();
        coordinator.flush();
        assert_eq!(app.log(), ["abort"]);
    }

    #[test]
    fn cancel_before_the_microphone_opens_stops_the_recording() {
        let (coordinator, app) = coordinator();
        let canceller = Arc::clone(&coordinator);
        *app.before_open.lock().unwrap() = Some(Box::new(move || canceller.cancel()));
        coordinator.press();
        coordinator.flush();
        coordinator.flush();
        assert!(!app.is_recording(), "{:?}", app.log());

        coordinator.press();
        coordinator.flush();
        assert!(app.is_recording(), "{:?}", app.log());
    }

    /// The cancel stops right after it took effect; a press comes; the cancel
    /// goes on. Nothing was running.
    #[test]
    fn cancel_resumed_after_a_newer_press_leaves_its_recording_alone() {
        let (coordinator, app) = coordinator();
        let presser = Arc::clone(&coordinator);
        *coordinator.during_cancel.lock().unwrap() = Some(Box::new(move || {
            presser.press();
            presser.flush();
        }));
        coordinator.cancel();
        coordinator.flush();
        assert!(app.is_recording(), "{:?}", app.log());
        assert_eq!(app.log().last(), Some(&"start"));
    }

    /// The same, with a recording for the cancel to stop: the press that comes
    /// meanwhile starts a new one, it does not end the cancelled one.
    #[test]
    fn press_during_the_cancel_of_a_recording_starts_a_new_one() {
        let (coordinator, app) = coordinator();
        coordinator.press();
        coordinator.flush();
        let presser = Arc::clone(&coordinator);
        *coordinator.during_cancel.lock().unwrap() = Some(Box::new(move || {
            presser.press();
            presser.flush();
        }));
        coordinator.cancel();
        coordinator.flush();
        assert_eq!(app.log(), ["start", "abort", "start"]);
        assert!(app.is_recording());
    }

    /// #143 review: a push-to-talk release resolved slowly reaches the
    /// coordinator after a cancel and a new start of the same shortcut.
    #[test]
    fn release_from_before_a_cancel_does_not_stop_the_next_recording() {
        let (coordinator, app) = coordinator();
        let hold_to_talk = |received, is_pressed| {
            coordinator.send_input(received, "transcribe", "test", is_pressed, true);
        };
        hold_to_talk(coordinator.received(), true);
        let old_release = coordinator.received();
        coordinator.cancel();
        hold_to_talk(coordinator.received(), true);
        hold_to_talk(old_release, false);
        coordinator.flush();
        assert!(app.is_recording(), "{:?}", app.log());

        hold_to_talk(coordinator.received(), false);
        coordinator.flush();
        assert_eq!(app.log().last(), Some(&"stop"));
    }

    /// Press, cancel, press, all waiting while the coordinator is busy: the
    /// first press must not make the second look like a key repeat.
    #[test]
    fn cancelled_press_does_not_debounce_the_next_one() {
        let (coordinator, app) = coordinator();
        let gate = coordinator.hold();
        coordinator.press();
        coordinator.cancel();
        coordinator.press();
        gate.send(()).unwrap();
        coordinator.flush();
        assert!(app.is_recording(), "{:?}", app.log());
    }

    #[test]
    fn cancel_while_idle_does_not_block_the_next_press() {
        let (coordinator, app) = coordinator();
        coordinator.cancel();
        coordinator.flush();
        coordinator.press();
        coordinator.flush();
        assert!(app.is_recording(), "{:?}", app.log());
    }
}
