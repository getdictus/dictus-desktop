//! One meeting being recorded: per track, a capture thread that owns the open device and a
//! writer thread.

use super::capture::{self, Block, Feed};
use super::writer::{TrackWriter, CHUNK_SECONDS, OUT_RATE};
use super::{space, MeetingError, MeetingReport, Track, TrackStats};
use chrono::{DateTime, Local};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long opening both devices may take. Opening blocks while a macOS permission prompt is
/// open, and after about 8.5 min fails with an unrelated error (#119 spike), so give up sooner
/// with an error that says what is probably waiting.
pub const OPEN_TIMEOUT: Duration = Duration::from_secs(30);

struct TrackInfo {
    track: Track,
    device: String,
    rate: u32,
    stats: Arc<TrackStats>,
}

/// What a session's report is built from. Outlives the threads.
struct SessionInfo {
    folder: PathBuf,
    started: Instant,
    started_at: DateTime<Local>,
    /// When the recording stopped. Writers pad their track up to it, then finish.
    stopped: Arc<OnceLock<Instant>>,
    tracks: [TrackInfo; 2],
}

pub struct Session {
    info: SessionInfo,
    /// Dropping them releases the capture threads, which close their device.
    release_capture: Vec<Sender<()>>,
    captures: Vec<JoinHandle<()>>,
    writers: Vec<JoinHandle<()>>,
}

impl Session {
    pub fn start(meetings_root: &Path) -> Result<Self, MeetingError> {
        std::fs::create_dir_all(meetings_root).map_err(|e| io_error(meetings_root, e))?;
        space::ensure_free_space(meetings_root)?;

        let stats = Track::ALL.map(|_| Arc::new(TrackStats::default()));
        let (txs, rxs): (Vec<Sender<Block>>, Vec<Receiver<Block>>) =
            Track::ALL.iter().map(|_| mpsc::channel()).unzip();
        let feeds: Vec<Feed> = txs
            .into_iter()
            .zip(&stats)
            .map(|(tx, stats)| Feed {
                tx,
                stats: stats.clone(),
            })
            .collect();
        // Both devices open at once, each on its own thread: when one is stuck (a permission
        // prompt nobody answers), the other is released as soon as the start gives up.
        let (ready_tx, ready_rx) = mpsc::channel();
        let mut release_capture = Vec::new();
        let mut captures = Vec::new();
        for (track, feed) in Track::ALL.into_iter().zip(feeds) {
            let (release, released) = mpsc::channel::<()>();
            let ready = ready_tx.clone();
            captures.push(spawn(
                &format!("meeting-open-{}", track.file_stem()),
                move || capture_thread(track, feed, ready, released),
            )?);
            release_capture.push(release);
        }
        drop(ready_tx);
        let deadline = Instant::now() + OPEN_TIMEOUT;
        let mut opened: [Option<(String, u32)>; 2] = [None, None];
        while let Some(missing) = Track::ALL
            .into_iter()
            .position(|t| opened[t as usize].is_none())
        {
            let left = deadline.saturating_duration_since(Instant::now());
            match ready_rx.recv_timeout(left) {
                Ok((track, result)) => opened[track as usize] = Some(result?),
                Err(RecvTimeoutError::Timeout) => {
                    // The stuck thread is still blocked in the OS. When it returns, nobody is
                    // waiting and it closes what it opened.
                    return Err(MeetingError::OpenTimedOut {
                        track: Track::ALL[missing],
                        seconds: OPEN_TIMEOUT.as_secs(),
                    });
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(MeetingError::Io {
                        message: format!(
                            "the {:?} capture thread ended while opening",
                            Track::ALL[missing]
                        ),
                    })
                }
            }
        }
        let opened = opened.map(|o| o.expect("both tracks reported"));

        // Sample 0 of both tracks is this instant. Audio captured earlier is trimmed.
        let started = Instant::now();
        let started_at = Local::now();
        let folder = new_folder(meetings_root, &started_at)?;
        let stopped = Arc::new(OnceLock::new());
        let mut writers = Vec::new();
        let mut tracks = Vec::new();
        for (((track, (device, rate)), rx), stats) in
            Track::ALL.into_iter().zip(opened).zip(rxs).zip(stats)
        {
            let writer =
                TrackWriter::new(&folder, track, rate, started, stats.clone()).map_err(|e| {
                    MeetingError::OpenFailed {
                        track,
                        message: format!("cannot resample {rate} Hz: {e}"),
                    }
                })?;
            let (thread_stats, stopped) = (stats.clone(), stopped.clone());
            writers.push(spawn(
                &format!("meeting-{}", track.file_stem()),
                move || writer_thread(rx, writer, &thread_stats, &stopped),
            )?);
            tracks.push(TrackInfo {
                track,
                device,
                rate,
                stats,
            });
        }
        let Ok(tracks) = <[TrackInfo; 2]>::try_from(tracks) else {
            unreachable!("one entry per track")
        };
        let info = SessionInfo {
            folder,
            started,
            started_at,
            stopped,
            tracks,
        };
        info.write_summary(&info.report());
        Ok(Self {
            info,
            release_capture,
            captures,
            writers,
        })
    }

    pub fn report(&self) -> MeetingReport {
        self.info.report()
    }

    /// Closes both devices, lets each writer drain its queue and finalize its files, and returns
    /// the final report.
    pub fn stop(self) -> MeetingReport {
        let Self {
            info,
            release_capture,
            captures,
            writers,
        } = self;
        let _ = info.stopped.set(Instant::now());
        drop(release_capture);
        for capture in captures {
            if capture.join().is_err() {
                log::error!("meeting: a capture thread panicked");
            }
        }
        for (writer, track) in writers.into_iter().zip(&info.tracks) {
            if writer.join().is_err() {
                track
                    .stats
                    .fail(format!("the {:?} writer panicked", track.track));
            }
        }
        let report = info.report();
        info.write_summary(&report);
        log::info!(
            "meeting: stopped after {} ms in {}",
            report.elapsed_ms,
            report.folder
        );
        report
    }
}

impl SessionInfo {
    fn report(&self) -> MeetingReport {
        let end = self.stopped.get().copied().unwrap_or_else(Instant::now);
        let [me, others] = &self.tracks;
        MeetingReport {
            folder: self.folder.to_string_lossy().into_owned(),
            elapsed_ms: end.duration_since(self.started).as_millis() as u64,
            me: me.stats.report(&me.device, me.rate),
            others: others.stats.report(&others.device, others.rate),
        }
    }

    /// `meeting.json` next to the WAV files: written when recording starts, rewritten at stop.
    fn write_summary(&self, report: &MeetingReport) {
        let summary = serde_json::json!({
            "started_at": self.started_at.to_rfc3339(),
            "sample_rate": OUT_RATE,
            "chunk_seconds": CHUNK_SECONDS,
            "finished": self.stopped.get().is_some(),
            "report": report,
        });
        let path = self.folder.join("meeting.json");
        if let Err(e) = serde_json::to_vec_pretty(&summary)
            .map_err(std::io::Error::other)
            .and_then(|json| std::fs::write(&path, json))
        {
            log::warn!("meeting: cannot write {}: {e}", path.display());
        }
    }
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) -> Result<JoinHandle<()>, MeetingError> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(f)
        .map_err(|e| MeetingError::Io {
            message: format!("cannot start {name}: {e}"),
        })
}

/// A track's device name and rate once open, or why it could not open.
type Opened = Result<(String, u32), MeetingError>;

/// Opens one track's device, reports it, and keeps it open until released.
fn capture_thread(
    track: Track,
    feed: Feed,
    ready: Sender<(Track, Opened)>,
    released: Receiver<()>,
) {
    let source = match capture::open(track, feed) {
        Ok(source) => source,
        Err(e) => {
            let _ = ready.send((track, Err(e)));
            return;
        }
    };
    let opened = (source.device.clone(), source.rate);
    if ready.send((track, Ok(opened))).is_ok() {
        // Blocks until the session drops its sender, or gave up on the start.
        let _ = released.recv();
    }
    drop(source);
}

fn writer_thread(
    rx: Receiver<Block>,
    mut writer: TrackWriter,
    stats: &TrackStats,
    stopped: &OnceLock<Instant>,
) {
    let mut failed = false;
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            // Audio that arrives after the stop is dropped: both tracks end at the stop.
            Ok(block) if !failed && stopped.get().is_none_or(|end| block.arrived <= *end) => {
                if let Err(e) = writer.push(block.arrived, &block.audio) {
                    stats.fail(format!("cannot write audio: {e}"));
                    failed = true;
                }
            }
            Ok(_) => {} // Keep draining so the queue does not grow.
            Err(RecvTimeoutError::Timeout) if stopped.get().is_none() => {}
            Err(_) => break,
        }
    }
    if !failed {
        if let Err(e) = writer.finish(stopped.get().copied()) {
            stats.fail(format!("cannot finish writing: {e}"));
        }
    }
}

/// `<root>/<YYYY-MM-DD_HH-MM-SS>`, with a suffix if a meeting started in the same second.
fn new_folder(root: &Path, started_at: &DateTime<Local>) -> Result<PathBuf, MeetingError> {
    let stem = started_at.format("%Y-%m-%d_%H-%M-%S").to_string();
    for n in 1..100 {
        let folder = match n {
            1 => root.join(&stem),
            n => root.join(format!("{stem}-{n}")),
        };
        match std::fs::create_dir(&folder) {
            Ok(()) => return Ok(folder),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(io_error(&folder, e)),
        }
    }
    Err(MeetingError::Io {
        message: format!("too many meetings started at {stem}"),
    })
}

fn io_error(path: &Path, e: std::io::Error) -> MeetingError {
    MeetingError::Io {
        message: format!("{}: {e}", path.display()),
    }
}
