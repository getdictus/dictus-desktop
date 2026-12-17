//! Meeting recording (#119, step 2): two tracks recorded side by side, "Me" from the default
//! microphone and "Others" from what the computer plays on its default output.
//!
//! Experimental and off by default: nothing here runs until the frontend calls
//! [`commands::start_meeting_recording`], which only the Debug settings page does, behind its own
//! switch. Everything stays on the machine, in `<app data>/meetings/<started at>/`.
//!
//! Data flow, one thread each: capture callbacks (one per track, see [`capture`]) send buffers
//! through a channel to that track's [`writer::TrackWriter`], which places them on the shared
//! [`timeline`] and writes 16 kHz mono WAV chunks.

mod capture;
pub mod commands;
mod session;
mod space;
mod timeline;
mod writer;

use serde::Serialize;
use session::Session;
use specta::Type;
use std::fmt;
use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

pub use writer::{CHUNK_SECONDS, OUT_RATE};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum Track {
    /// The default microphone.
    Me,
    /// What the computer plays on its default output.
    Others,
}

impl Track {
    pub const ALL: [Track; 2] = [Track::Me, Track::Others];

    pub fn file_stem(self) -> &'static str {
        match self {
            Track::Me => "me",
            Track::Others => "others",
        }
    }
}

/// Why a meeting recording could not start. The frontend shows each kind in the user's language.
#[derive(Clone, Debug, PartialEq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MeetingError {
    AlreadyRecording,
    LowDiskSpace {
        available_mb: u64,
        required_mb: u64,
    },
    NoDevice {
        track: Track,
    },
    /// Opening the device did not return in time. On macOS this is what an unanswered
    /// Microphone or System Audio Recording prompt looks like.
    OpenTimedOut {
        track: Track,
        seconds: u64,
    },
    OpenFailed {
        track: Track,
        message: String,
    },
    Io {
        message: String,
    },
}

impl fmt::Display for MeetingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyRecording => write!(f, "a meeting is already being recorded"),
            Self::LowDiskSpace {
                available_mb,
                required_mb,
            } => write!(
                f,
                "only {available_mb} MB free, at least {required_mb} MB needed"
            ),
            Self::NoDevice { track } => write!(f, "no default device for {track:?}"),
            Self::OpenTimedOut { track, seconds } => write!(
                f,
                "opening {track:?} did not finish in {seconds} s (unanswered permission prompt?)"
            ),
            Self::OpenFailed { track, message } => write!(f, "cannot open {track:?}: {message}"),
            Self::Io { message } => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for MeetingError {}

/// What one track's threads report, read by [`MeetingRecorder::status`].
#[derive(Default)]
pub struct TrackStats {
    /// Samples written to disk, at [`OUT_RATE`].
    written: AtomicU64,
    /// Samples of silence inserted for audio the device never delivered, at [`OUT_RATE`].
    lost: AtomicU64,
    /// Highest absolute sample since the last status read, as `f32` bits.
    peak: AtomicU32,
    stream_errors: AtomicU64,
    /// The first error that stopped this track from writing.
    failure: Mutex<Option<String>>,
}

impl TrackStats {
    fn fail(&self, message: String) {
        log::error!("meeting: {message}");
        let mut failure = self.failure.lock().unwrap_or_else(|e| e.into_inner());
        failure.get_or_insert(message);
    }

    fn report(&self, device: &str, device_rate: u32) -> TrackReport {
        let ms = |samples: u64| samples * 1000 / OUT_RATE as u64;
        TrackReport {
            device: device.to_owned(),
            device_rate,
            level: f32::from_bits(self.peak.swap(0, Ordering::Relaxed)),
            written_ms: ms(self.written.load(Ordering::Relaxed)),
            lost_ms: ms(self.lost.load(Ordering::Relaxed)),
            stream_errors: self.stream_errors.load(Ordering::Relaxed),
            error: self
                .failure
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Type)]
pub struct TrackReport {
    pub device: String,
    pub device_rate: u32,
    /// Peak level since the previous status, from 0 to 1.
    pub level: f32,
    /// Audio on disk for this track.
    pub written_ms: u64,
    /// Silence inserted where the device delivered no audio, not counting the silence before a
    /// device's first sound. On Windows this includes stretches where nothing played, because
    /// loopback then delivers nothing.
    pub lost_ms: u64,
    pub stream_errors: u64,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Type)]
pub struct MeetingReport {
    pub folder: String,
    /// Wall time since both tracks started.
    pub elapsed_ms: u64,
    pub me: TrackReport,
    pub others: TrackReport,
}

#[derive(Clone, Debug, Serialize, Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum MeetingStatus {
    /// `last` is the recording that finished most recently in this run of the app.
    Idle {
        last: Option<MeetingReport>,
    },
    /// Waiting for both devices to open (and, on macOS, for permission prompts).
    Opening,
    Recording {
        report: MeetingReport,
    },
}

enum Phase {
    Idle {
        last: Option<MeetingReport>,
    },
    /// `cancelled` once `stop` was called while opening: the recording stops as soon as it
    /// starts, so a stop is never lost.
    Opening {
        cancelled: bool,
    },
    Recording(Session),
}

/// The app's single meeting recorder. Cheap to clone; every clone is the same recorder.
#[derive(Clone)]
pub struct MeetingRecorder {
    phase: Arc<Mutex<Phase>>,
}

impl Default for MeetingRecorder {
    fn default() -> Self {
        Self {
            phase: Arc::new(Mutex::new(Phase::Idle { last: None })),
        }
    }
}

impl MeetingRecorder {
    /// Opens both devices and starts writing into a new folder under `meetings_root`. Blocks
    /// until both devices are open, or for at most [`session::OPEN_TIMEOUT`]: call it off the UI
    /// thread.
    pub fn start(&self, meetings_root: &Path) -> Result<MeetingStatus, MeetingError> {
        let last = {
            let mut phase = self.lock();
            match std::mem::replace(&mut *phase, Phase::Opening { cancelled: false }) {
                Phase::Idle { last } => last,
                busy => {
                    *phase = busy;
                    return Err(MeetingError::AlreadyRecording);
                }
            }
        };
        // Not holding the lock: opening can take as long as a permission prompt stays open.
        let started = std::panic::catch_unwind(AssertUnwindSafe(|| Session::start(meetings_root)))
            .unwrap_or_else(|_| {
                Err(MeetingError::Io {
                    message: "starting the recording panicked".into(),
                })
            });
        let mut phase = self.lock();
        let cancelled = matches!(*phase, Phase::Opening { cancelled: true });
        match started {
            Ok(session) if cancelled => {
                drop(phase);
                let report = session.stop();
                let mut phase = self.lock();
                *phase = Phase::Idle { last: Some(report) };
                Ok(Self::status_of(&phase))
            }
            Ok(session) => {
                let report = session.report();
                *phase = Phase::Recording(session);
                Ok(MeetingStatus::Recording { report })
            }
            Err(e) => {
                *phase = Phase::Idle { last };
                Err(e)
            }
        }
    }

    /// Stops the recording, if one is running, and returns the final status. While the devices
    /// are still opening, the recording stops as soon as they are open. Calling it again, or
    /// while idle, changes nothing.
    pub fn stop(&self) -> MeetingStatus {
        let mut phase = self.lock();
        *phase = match std::mem::replace(&mut *phase, Phase::Opening { cancelled: true }) {
            Phase::Recording(session) => Phase::Idle {
                last: Some(session.stop()),
            },
            Phase::Opening { .. } => Phase::Opening { cancelled: true },
            idle => idle,
        };
        Self::status_of(&phase)
    }

    pub fn status(&self) -> MeetingStatus {
        Self::status_of(&self.lock())
    }

    fn status_of(phase: &Phase) -> MeetingStatus {
        match phase {
            Phase::Idle { last } => MeetingStatus::Idle { last: last.clone() },
            Phase::Opening { .. } => MeetingStatus::Opening,
            Phase::Recording(session) => MeetingStatus::Recording {
                report: session.report(),
            },
        }
    }

    fn lock(&self) -> MutexGuard<'_, Phase> {
        self.phase.lock().unwrap_or_else(|e| e.into_inner())
    }
}
