//! Places a track's audio on the meeting's shared timeline: frame `n` of the output is
//! `n / rate` seconds after the moment the meeting started, whatever device it came from.
//!
//! Four rules, all driven by the wall-clock time at which each buffer arrived:
//!
//! - **Before the start.** Buffers that ended before the meeting started (queued while the
//!   other device was opening, or while a permission prompt was open) are dropped.
//! - **Start.** A buffer can arrive late, carrying audio that queued while the system was busy
//!   (on macOS, creating the system audio tap delays the microphone's first callbacks by about
//!   200 ms). So the first [`SETTLE`] of audio is held back, and the track's start is taken from
//!   the buffer that arrived with the least delay. Audio from before the meeting's start is then
//!   trimmed, and a device that started later gets leading silence. Both tracks therefore start
//!   at the same instant.
//! - **Drift and gaps.** A device can lose audio without reporting it (PulseAudio under load),
//!   stop delivering while nothing plays (WASAPI loopback), or run on a clock slightly faster or
//!   slower than the system's. When a track stays off the clock by more than [`GAP_TOLERANCE`]
//!   for [`GAP_CONFIRM`], it is put back: silence fills the missing time (counted as lost), or
//!   the surplus audio is dropped. A late callback is scheduling jitter, not loss: the audio queued
//!   behind it arrives in quick succession and catches up well within that second. A gap longer
//!   than [`GAP_CONFIRM`] during which nothing arrived at all is filled at once.
//! - **End.** At stop, each track is padded with silence up to the stop instant, so both tracks
//!   have the same length.

use std::time::{Duration, Instant};

/// How far a track may fall behind the clock before silence is inserted. Well above callback
/// jitter (10 to 20 ms buffers), well below what a listener would notice as misalignment.
pub const GAP_TOLERANCE: Duration = Duration::from_millis(100);

/// How long a track must stay off the clock before it is put back. Until then, up to this much
/// audio sits off its place on the timeline by the size of the gap.
pub const GAP_CONFIRM: Duration = Duration::from_secs(1);

/// How much audio is held back at the start to find the track's true start.
pub const SETTLE: Duration = Duration::from_secs(1);

/// What to write, in order.
#[derive(Debug, PartialEq)]
pub enum Piece {
    Silence(u64),
    Audio(Vec<f32>),
}

enum State {
    /// Holding the first buffers: their audio, and the earliest start they imply, in frames
    /// from the meeting's start.
    Settling {
        first_arrival: Instant,
        audio: Vec<f32>,
        start: i64,
    },
    Placing {
        /// Frames placed so far, silence included.
        placed: u64,
        /// Since when the track has been off the clock by more than the tolerance.
        off_since: Option<Instant>,
        /// When the last buffer arrived.
        last_arrival: Instant,
    },
}

pub struct Timeline {
    rate: f64,
    start: Instant,
    tolerance: i64,
    /// `None` until the first buffer.
    state: Option<State>,
    lost: u64,
    dropped: u64,
}

impl Timeline {
    pub fn new(rate: u32, start: Instant) -> Self {
        Self {
            rate: rate as f64,
            start,
            tolerance: (GAP_TOLERANCE.as_secs_f64() * rate as f64) as i64,
            state: None,
            lost: 0,
            dropped: 0,
        }
    }

    /// Frames of silence inserted for lost audio, the leading silence excluded.
    pub fn lost_frames(&self) -> u64 {
        self.lost
    }

    /// Frames of surplus audio dropped to put a track that ran ahead back on the clock.
    pub fn dropped_frames(&self) -> u64 {
        self.dropped
    }

    /// Frames placed so far, silence included. Audio still held back is not counted.
    pub fn placed_frames(&self) -> u64 {
        match self.state {
            Some(State::Placing { placed, .. }) => placed,
            _ => 0,
        }
    }

    /// `arrived` is when the capture callback delivered `audio`, i.e. just after its last frame.
    pub fn place(&mut self, arrived: Instant, audio: &[f32]) -> Vec<Piece> {
        let end = self.frames_since_start(arrived);
        if end <= 0 {
            return Vec::new();
        }
        match self.state.take() {
            None => {
                self.state = Some(State::Settling {
                    first_arrival: arrived,
                    audio: audio.to_vec(),
                    start: end - audio.len() as i64,
                });
                self.settle_if_due(arrived)
            }
            Some(State::Settling {
                first_arrival,
                audio: mut held,
                start,
            }) => {
                held.extend_from_slice(audio);
                self.state = Some(State::Settling {
                    first_arrival,
                    start: start.min(end - held.len() as i64),
                    audio: held,
                });
                self.settle_if_due(arrived)
            }
            Some(State::Placing {
                placed,
                off_since,
                last_arrival,
            }) => {
                // Positive: the track is behind the clock. Negative: ahead of it.
                let offset = end - audio.len() as i64 - placed as i64;
                let confirm = (GAP_CONFIRM.as_secs_f64() * self.rate) as i64;
                let idle = self.frames_between(last_arrival, arrived);
                let since = off_since.unwrap_or(arrived);
                let correct = if offset.abs() <= self.tolerance {
                    false
                } else if offset >= confirm && idle >= offset - self.tolerance {
                    // Nothing arrived during the whole gap: it is real, not a late callback.
                    true
                } else {
                    arrived.duration_since(since) >= GAP_CONFIRM
                };
                let mut pieces = Vec::with_capacity(2);
                let mut audio = audio;
                let mut placed = placed;
                let mut off_since = (offset.abs() > self.tolerance).then_some(since);
                if correct && offset > 0 {
                    self.lost += offset as u64;
                    placed += offset as u64;
                    pieces.push(Piece::Silence(offset as u64));
                    off_since = None;
                } else if correct {
                    let surplus = (-offset) as usize;
                    let drop = surplus.min(audio.len());
                    self.dropped += drop as u64;
                    audio = &audio[drop..];
                    // A surplus longer than this buffer is dropped from the next ones too.
                    off_since = (drop < surplus).then_some(since);
                }
                placed += audio.len() as u64;
                if !audio.is_empty() {
                    pieces.push(Piece::Audio(audio.to_vec()));
                }
                self.state = Some(State::Placing {
                    placed,
                    off_since,
                    last_arrival: arrived,
                });
                pieces
            }
        }
    }

    /// What extends the track to `end`, when recording stopped: the audio still held back, then
    /// silence, so every track has the same length. Silence longer than the tolerance counts as
    /// lost, like any other gap.
    pub fn pad_to(&mut self, end: Instant) -> Vec<Piece> {
        let mut pieces = self.flush(end);
        let placed = self.placed_frames();
        let gap = (self.frames_since_start(end) - placed as i64).max(0) as u64;
        if gap as i64 > self.tolerance {
            self.lost += gap;
        }
        self.state = Some(State::Placing {
            placed: placed + gap,
            off_since: None,
            last_arrival: end,
        });
        if gap > 0 {
            pieces.push(Piece::Silence(gap));
        }
        pieces
    }

    /// Places the audio still held back, from the earliest start seen.
    pub fn flush(&mut self, now: Instant) -> Vec<Piece> {
        let (audio, start) = match self.state.take() {
            Some(State::Settling { audio, start, .. }) => (audio, start),
            other => {
                self.state = other;
                return Vec::new();
            }
        };
        let (silence, audio) = if start < 0 {
            let trim = ((-start) as usize).min(audio.len());
            (0, audio[trim..].to_vec())
        } else {
            (start as u64, audio)
        };
        self.state = Some(State::Placing {
            placed: silence + audio.len() as u64,
            off_since: None,
            last_arrival: now,
        });
        let mut pieces = Vec::with_capacity(2);
        if silence > 0 {
            pieces.push(Piece::Silence(silence));
        }
        if !audio.is_empty() {
            pieces.push(Piece::Audio(audio));
        }
        pieces
    }

    fn settle_if_due(&mut self, now: Instant) -> Vec<Piece> {
        match &self.state {
            Some(State::Settling { first_arrival, .. })
                if now.duration_since(*first_arrival) >= SETTLE =>
            {
                self.flush(now)
            }
            _ => Vec::new(),
        }
    }

    fn frames_between(&self, from: Instant, to: Instant) -> i64 {
        (to.saturating_duration_since(from).as_secs_f64() * self.rate).round() as i64
    }

    fn frames_since_start(&self, at: Instant) -> i64 {
        let secs = match at.checked_duration_since(self.start) {
            Some(d) => d.as_secs_f64(),
            None => -self.start.duration_since(at).as_secs_f64(),
        };
        (secs * self.rate).round() as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 1000; // 1 frame per ms keeps the arithmetic readable.

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// Feeds `(arrival ms, audio)` buffers, then stops at `stop_ms`. Returns the track as
    /// written, a value per frame (0.0 for silence), and the frames counted as lost.
    fn record(t0: Instant, buffers: &[(u64, Vec<f32>)], stop_ms: u64) -> (Vec<f32>, u64) {
        let mut tl = Timeline::new(RATE, t0);
        let mut track = Vec::new();
        let mut write = |pieces: Vec<Piece>| {
            for p in pieces {
                match p {
                    Piece::Silence(n) => track.extend(std::iter::repeat_n(0.0, n as usize)),
                    Piece::Audio(a) => track.extend(a),
                }
            }
        };
        for (at, audio) in buffers {
            write(tl.place(t0 + ms(*at), audio));
        }
        write(tl.pad_to(t0 + ms(stop_ms)));
        assert_eq!(tl.placed_frames(), track.len() as u64);
        (track, tl.lost_frames())
    }

    /// A device whose frame `k` holds the value `k + 1` (never 0), capturing from `first_ms`
    /// after the start, delivering `len`-frame buffers on time, up to `until_ms`.
    fn steady(first_ms: i64, len: usize, until_ms: u64) -> Vec<(u64, Vec<f32>)> {
        let mut out = Vec::new();
        let mut k = 0usize;
        while first_ms + (k + len) as i64 <= until_ms as i64 {
            // Buffers that end before the start never reach a test: they are skipped.
            let end = (first_ms + (k + len) as i64).max(0) as u64;
            out.push((end, (k..k + len).map(|v| (v + 1) as f32).collect()));
            k += len;
        }
        out
    }

    #[test]
    fn audio_captured_before_the_start_is_trimmed() {
        let t0 = Instant::now() + ms(1000);
        // Capturing since 30 ms before the start; the first buffer holds 50 ms.
        let mut buffers = vec![(20, (0..50).map(|v| (v + 1) as f32).collect())];
        // Then on time, from frame 50 on (the first 5 buffers are the ones above).
        buffers.extend(steady(-30, 10, 2000).into_iter().skip(5));
        let (track, lost) = record(t0, &buffers, 2000);
        // Sample 0 is the frame captured at the start: frame 30, value 31.
        assert_eq!(track[0], 31.0);
        assert_eq!(track.len(), 2000);
        assert_eq!(lost, 0);
    }

    #[test]
    fn a_device_that_starts_late_gets_leading_silence_not_counted_as_lost() {
        let t0 = Instant::now();
        let (track, lost) = record(t0, &steady(300, 20, 2000), 2000);
        assert!(track[..300].iter().all(|s| *s == 0.0));
        assert_eq!(track[300], 1.0);
        assert_eq!(lost, 0);
    }

    #[test]
    fn audio_that_queued_at_the_start_does_not_shift_the_track() {
        // Capturing from the start, but the first 260 ms arrive in a burst from 250 ms on, as
        // when macOS creates the system audio tap while the microphone is starting.
        let t0 = Instant::now();
        let mut buffers: Vec<(u64, Vec<f32>)> = (0..13)
            .map(|i| {
                let k = i * 20;
                (
                    250 + i as u64,
                    (k..k + 20).map(|v| (v + 1) as f32).collect(),
                )
            })
            .collect();
        buffers.extend(steady(0, 20, 3000).into_iter().skip(13));
        let (track, lost) = record(t0, &buffers, 3000);
        assert_eq!(
            track[0], 1.0,
            "the first frame is the one captured at the start"
        );
        assert_eq!(track[2000], 2001.0);
        assert_eq!(track.len(), 3000);
        assert_eq!(lost, 0);
    }

    #[test]
    fn one_late_buffer_is_jitter_and_inserts_nothing() {
        let t0 = Instant::now();
        let mut buffers = steady(0, 20, 2000);
        // The buffer due at 1500 ms is 150 ms late; the ones queued behind it follow 1 ms apart.
        for (i, b) in buffers.iter_mut().enumerate().skip(74).take(8) {
            b.0 = 1650 + (i as u64 - 74);
        }
        let (track, lost) = record(t0, &buffers, 2000);
        assert_eq!(lost, 0);
        assert_eq!(track.len(), 2000);
        assert!(track.iter().all(|s| *s != 0.0), "no silence inserted");
    }

    #[test]
    fn audio_lost_for_good_is_replaced_by_silence_and_counted() {
        let t0 = Instant::now();
        // The audio from 2000 ms to 2500 ms never arrives.
        let buffers: Vec<_> = steady(0, 20, 5000)
            .into_iter()
            .filter(|(at, _)| !(2020..=2500).contains(at))
            .collect();
        let (track, lost) = record(t0, &buffers, 5000);
        assert_eq!(lost, 500);
        assert_eq!(track.len(), 5000);
        // Back in place a second after the loss: the frame captured at 4000 ms is at 4000.
        assert_eq!(track[4000], 4001.0);
    }

    #[test]
    fn a_track_is_padded_to_the_stop_so_both_tracks_end_together() {
        let t0 = Instant::now();
        // The last buffer arrived 20 ms before the stop: padding, not loss.
        let (talking, lost) = record(t0, &steady(0, 20, 1980), 2000);
        assert_eq!(lost, 0);
        // A loopback that never delivered (nothing played on Windows) is silence all along.
        let (silent, silent_lost) = record(t0, &[], 2000);
        assert_eq!(silent_lost, 2000);
        assert_eq!(talking.len(), silent.len());
    }

    #[test]
    fn a_backlog_from_before_the_start_is_dropped_whole() {
        // The microphone captured for 5 s before the start (a permission prompt was open), and
        // that backlog arrives in a burst right after the start, then live audio follows.
        let t0 = Instant::now() + ms(10_000);
        let mut tl = Timeline::new(RATE, t0);
        let mut track = Vec::new();
        for i in 0..250u64 {
            // Backlog: 5000 frames, values -1 so they can be told apart.
            let arrived = t0 + ms(i / 50);
            for p in tl.place(arrived, &[-1.0; 20]) {
                if let Piece::Audio(a) = p {
                    track.extend(a);
                }
            }
        }
        for (at, audio) in steady(0, 20, 3000).into_iter().skip(1) {
            for p in tl.place(t0 + ms(at), &audio) {
                match p {
                    Piece::Silence(n) => track.extend(std::iter::repeat_n(0.0, n as usize)),
                    Piece::Audio(a) => track.extend(a),
                }
            }
        }
        assert!(
            track.iter().filter(|s| **s == -1.0).count() <= 100,
            "at most the tolerance of backlog is kept"
        );
        assert!((track.len() as i64 - 3000).abs() <= 100);
    }

    #[test]
    fn a_track_that_runs_ahead_of_the_clock_is_put_back() {
        // A device whose clock runs 1 % fast: 10.1 ms of audio every 10 ms, for 30 s.
        let t0 = Instant::now();
        let mut buffers: Vec<(u64, Vec<f32>)> = Vec::new();
        let mut k = 0usize;
        for i in 1..=3000u64 {
            let len = if i % 10 == 0 { 11 } else { 10 };
            buffers.push((i * 10, (k..k + len).map(|v| (v + 1) as f32).collect()));
            k += len;
        }
        let mut tl = Timeline::new(RATE, t0);
        let mut placed = 0;
        for (at, audio) in &buffers {
            for p in tl.place(t0 + ms(*at), audio) {
                match p {
                    Piece::Silence(n) => placed += n,
                    Piece::Audio(a) => placed += a.len() as u64,
                }
            }
            let drift = placed as i64 - *at as i64;
            assert!(
                drift <= 2 * RATE as i64 / 10,
                "{drift} frames ahead at {at} ms"
            );
        }
        assert!(tl.dropped_frames() > 0);
        assert_eq!(tl.lost_frames(), 0);
    }

    #[test]
    fn a_long_gap_with_nothing_delivered_is_filled_at_once() {
        // A Windows loopback stops delivering while nothing plays, then a sound starts at 5 s:
        // that sound goes at 5 s, not a second of audio too early.
        let t0 = Instant::now();
        let mut buffers = steady(0, 20, 2000);
        buffers.extend((0..50u64).map(|i| (5020 + i * 20, vec![9.0; 20])));
        let (track, lost) = record(t0, &buffers, 6000);
        assert_eq!(track.len(), 6000);
        assert_eq!(track[4990], 0.0);
        assert_eq!(track[5000], 9.0);
        assert_eq!(lost, 3000);
    }

    #[test]
    fn two_devices_at_different_rates_start_at_the_same_instant() {
        let t0 = Instant::now();
        // Leading silence, in ms, of a device that starts `from_ms` after the start.
        let lead_ms = |rate: u32, from_ms: u64| {
            let mut tl = Timeline::new(rate, t0);
            let buf = vec![1.0; rate as usize / 100];
            let mut pieces = Vec::new();
            for i in 1..=150 {
                pieces.extend(tl.place(t0 + ms(from_ms + i * 10), &buf));
            }
            match pieces.first() {
                Some(Piece::Silence(n)) => *n as f64 * 1000.0 / rate as f64,
                _ => 0.0,
            }
        };
        assert!((lead_ms(48_000, 40) - 40.0).abs() < 0.1);
        assert!(lead_ms(44_100, 0).abs() < 0.1);
    }
}
