//! Where each track comes from, per OS. "Me" is the default input everywhere. "Others" is what
//! the default output plays:
//!
//! | OS      | Others                                                    | Backend          |
//! | ------- | --------------------------------------------------------- | ---------------- |
//! | macOS   | Core Audio process tap of the default output (14.2+)      | cpal 0.16 + tap  |
//! | Windows | WASAPI loopback of the default render endpoint            | cpal 0.16        |
//! | Linux   | Monitor source of the default sink (PulseAudio protocol)  | `pulseaudio`     |
//!
//! The app's cpal is 0.16. cpal 0.18 does all three itself, but it cannot sit next to 0.16 in one
//! build (both link the native `alsa` library), and moving the dictation recorder to 0.18 is its
//! own change. So this module reproduces the two pieces of cpal 0.18 it needs: the macOS tap
//! (`macos_tap.rs`, after cpal 0.18's `loopback.rs`) and the PulseAudio record stream (`pulse.rs`).

#[cfg(not(target_os = "linux"))]
mod cpal_backend;
#[cfg(target_os = "macos")]
mod macos_tap;
#[cfg(target_os = "linux")]
mod pulse;

use super::{MeetingError, Track, TrackStats};
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Instant;

/// One capture callback's audio: mono, at the device rate.
pub struct Block {
    /// When the callback ran, just after the last frame was captured.
    pub arrived: Instant,
    pub audio: Vec<f32>,
}

/// Where a capture callback sends its audio and reports stream errors.
#[derive(Clone)]
pub struct Feed {
    pub tx: Sender<Block>,
    pub stats: Arc<TrackStats>,
}

impl Feed {
    /// Downmixes interleaved frames to mono and sends them on.
    pub fn send_frames(&self, interleaved: impl Iterator<Item = f32>, channels: usize) {
        let arrived = Instant::now();
        let mut audio = Vec::new();
        let mut frame = 0f32;
        for (i, s) in interleaved.enumerate() {
            frame += s;
            if i % channels == channels - 1 {
                audio.push(frame / channels as f32);
                frame = 0.0;
            }
        }
        // The writer is gone once the session stopped or gave up opening: nothing to do.
        let _ = self.tx.send(Block { arrived, audio });
    }

    pub fn stream_error(&self, error: impl std::fmt::Display) {
        self.stats.stream_errors.fetch_add(1, Ordering::Relaxed);
        log::warn!("meeting: stream error: {error}");
    }
}

/// An open capture. Audio flows to its [`Feed`] until it is dropped.
pub struct Source {
    pub device: String,
    pub rate: u32,
    /// The OS objects that keep the capture running, dropped in field order.
    pub _keep: Box<dyn std::any::Any>,
}

pub fn open(track: Track, feed: Feed) -> Result<Source, MeetingError> {
    #[cfg(not(target_os = "linux"))]
    return cpal_backend::open(track, feed);
    #[cfg(target_os = "linux")]
    return pulse::open(track, feed);
}
