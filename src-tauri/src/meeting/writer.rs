//! Turns one track's captured buffers into 16 kHz mono 16-bit WAV files on disk.
//!
//! Each track is cut into files of [`CHUNK_SECONDS`] (`me-000.wav`, `me-001.wav`, ...). Chunk `n`
//! of every track covers the same stretch of the meeting, because both tracks share one timeline.
//! The open chunk's header is rewritten every second, so a crash leaves valid files that miss at
//! most the last second.

use super::timeline::{Piece, Timeline};
use super::{Track, TrackStats};
use hound::{SampleFormat, WavSpec, WavWriter};
use rubato::{FftFixedIn, Resampler};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

pub const OUT_RATE: u32 = 16_000;
pub const CHUNK_SECONDS: u64 = 60;
const RESAMPLER_CHUNK: usize = 1024;

const SPEC: WavSpec = WavSpec {
    channels: 1,
    sample_rate: OUT_RATE,
    bits_per_sample: 16,
    sample_format: SampleFormat::Int,
};

pub fn chunk_path(dir: &Path, track: Track, index: u32) -> PathBuf {
    dir.join(format!("{}-{index:03}.wav", track.file_stem()))
}

/// A sequence of WAV files of `chunk_len` samples each.
pub struct ChunkedWav {
    dir: PathBuf,
    track: Track,
    chunk_len: u64,
    flush_every: u64,
    open: Option<WavWriter<BufWriter<File>>>,
    index: u32,
    in_chunk: u64,
    unflushed: u64,
    total: u64,
}

impl ChunkedWav {
    pub fn new(dir: &Path, track: Track, chunk_len: u64, flush_every: u64) -> Self {
        Self {
            dir: dir.to_owned(),
            track,
            chunk_len,
            flush_every,
            open: None,
            index: 0,
            in_chunk: 0,
            unflushed: 0,
            total: 0,
        }
    }

    pub fn total(&self) -> u64 {
        self.total
    }

    pub fn write(&mut self, samples: impl IntoIterator<Item = i16>) -> hound::Result<()> {
        for sample in samples {
            let wav = match self.open.as_mut() {
                Some(wav) => wav,
                None => self.open.insert(WavWriter::create(
                    chunk_path(&self.dir, self.track, self.index),
                    SPEC,
                )?),
            };
            wav.write_sample(sample)?;
            self.in_chunk += 1;
            self.unflushed += 1;
            self.total += 1;
            if self.in_chunk == self.chunk_len {
                if let Some(wav) = self.open.take() {
                    wav.finalize()?;
                }
                self.index += 1;
                self.in_chunk = 0;
                self.unflushed = 0;
            } else if self.unflushed >= self.flush_every {
                wav.flush()?;
                self.unflushed = 0;
            }
        }
        Ok(())
    }

    /// Finalizes the open chunk. Returns the samples written over all chunks.
    pub fn finish(mut self) -> hound::Result<u64> {
        if let Some(wav) = self.open.take() {
            wav.finalize()?;
        }
        Ok(self.total)
    }
}

/// One track's pipeline: shared timeline, then resampling to 16 kHz, then chunked WAV files.
pub struct TrackWriter {
    rate: u32,
    timeline: Timeline,
    resampler: Option<FftFixedIn<f32>>,
    pending: Vec<f32>,
    /// Output samples still to drop: the resampler's delay, so output starts at the first frame.
    skip: usize,
    wav: ChunkedWav,
    stats: Arc<TrackStats>,
}

impl TrackWriter {
    pub fn new(
        dir: &Path,
        track: Track,
        rate: u32,
        start: Instant,
        stats: Arc<TrackStats>,
    ) -> Result<Self, rubato::ResamplerConstructionError> {
        let resampler = (rate != OUT_RATE)
            .then(|| {
                FftFixedIn::<f32>::new(rate as usize, OUT_RATE as usize, RESAMPLER_CHUNK, 1, 1)
            })
            .transpose()?;
        Ok(Self {
            rate,
            timeline: Timeline::new(rate, start),
            skip: resampler.as_ref().map_or(0, |r| r.output_delay()),
            resampler,
            pending: Vec::new(),
            wav: ChunkedWav::new(dir, track, CHUNK_SECONDS * OUT_RATE as u64, OUT_RATE as u64),
            stats,
        })
    }

    /// `audio` is mono at the device rate; `arrived` is when its capture callback ran.
    pub fn push(&mut self, arrived: Instant, audio: &[f32]) -> hound::Result<()> {
        let peak = audio.iter().fold(0f32, |m, s| m.max(s.abs())).min(1.0);
        self.stats.peak.fetch_max(peak.to_bits(), Ordering::Relaxed);
        let pieces = self.timeline.place(arrived, audio);
        self.write(pieces)
    }

    /// Writes the audio still held back, pads the track with silence up to `end` (when
    /// recording stopped), flushes the resampler and finalizes the open chunk. Returns the
    /// samples written.
    pub fn finish(mut self, end: Option<Instant>) -> hound::Result<u64> {
        let pieces = match end {
            Some(end) => self.timeline.pad_to(end),
            None => self.timeline.flush(Instant::now()),
        };
        self.write(pieces)?;
        let dropped = self.timeline.dropped_frames();
        if dropped > 0 {
            log::info!(
                "meeting: dropped {} ms of audio that ran ahead of the clock",
                dropped * 1000 / self.rate as u64
            );
        }
        if self.resampler.is_some() {
            let expected = self.timeline.placed_frames() * OUT_RATE as u64 / self.rate as u64;
            let zeros = vec![0.0; RESAMPLER_CHUNK];
            while self.wav.total() < expected {
                self.feed(&zeros, expected)?;
            }
        }
        self.wav.finish()
    }

    fn write(&mut self, pieces: Vec<Piece>) -> hound::Result<()> {
        let lost = self.timeline.lost_frames() * OUT_RATE as u64 / self.rate as u64;
        self.stats.lost.store(lost, Ordering::Relaxed);
        for piece in pieces {
            match piece {
                Piece::Silence(frames) => {
                    // In bounded slices: a loopback idle for an hour is an hour of silence.
                    let zeros = [0.0; RESAMPLER_CHUNK];
                    let mut left = frames as usize;
                    while left > 0 {
                        let n = left.min(RESAMPLER_CHUNK);
                        self.feed(&zeros[..n], u64::MAX)?;
                        left -= n;
                    }
                }
                Piece::Audio(audio) => self.feed(&audio, u64::MAX)?,
            }
        }
        Ok(())
    }

    fn feed(&mut self, audio: &[f32], limit: u64) -> hound::Result<()> {
        let Some(resampler) = self.resampler.as_mut() else {
            return self.emit(audio.to_vec(), limit);
        };
        self.pending.extend_from_slice(audio);
        let mut out = Vec::new();
        let mut used = 0;
        while self.pending.len() - used >= RESAMPLER_CHUNK {
            let chunk = &self.pending[used..used + RESAMPLER_CHUNK];
            match resampler.process(&[chunk], None) {
                Ok(mut o) => out.append(&mut o[0]),
                Err(e) => log::warn!("meeting: resampler failed on a chunk: {e}"),
            }
            used += RESAMPLER_CHUNK;
        }
        self.pending.drain(..used);
        self.emit(out, limit)
    }

    fn emit(&mut self, out: Vec<f32>, limit: u64) -> hound::Result<()> {
        let skip = self.skip.min(out.len());
        self.skip -= skip;
        let room = limit.saturating_sub(self.wav.total()) as usize;
        let samples = out[skip..]
            .iter()
            .take(room)
            .map(|s| (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16);
        self.wav.write(samples)?;
        self.stats
            .written
            .store(self.wav.total(), Ordering::Relaxed);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn read(path: &Path) -> Vec<i16> {
        hound::WavReader::open(path)
            .unwrap()
            .samples::<i16>()
            .map(Result::unwrap)
            .collect()
    }

    #[test]
    fn audio_is_cut_into_chunks_of_equal_length() {
        let dir = tempfile::tempdir().unwrap();
        let mut wav = ChunkedWav::new(dir.path(), Track::Me, 100, 10);
        wav.write((0..250).map(|i| i as i16)).unwrap();
        assert_eq!(wav.finish().unwrap(), 250);

        let chunks: Vec<Vec<i16>> = (0..3)
            .map(|i| read(&chunk_path(dir.path(), Track::Me, i)))
            .collect();
        assert_eq!(
            chunks.iter().map(Vec::len).collect::<Vec<_>>(),
            [100, 100, 50]
        );
        assert_eq!(chunks[1][0], 100);
        assert!(!chunk_path(dir.path(), Track::Me, 3).exists());
    }

    #[test]
    fn a_crash_loses_at_most_the_samples_since_the_last_flush() {
        let dir = tempfile::tempdir().unwrap();
        let mut wav = ChunkedWav::new(dir.path(), Track::Others, 100, 10);
        wav.write((0..175).map(|i| i as i16)).unwrap();
        // A crash: the writer is never finalized.
        std::mem::forget(wav);

        assert_eq!(read(&chunk_path(dir.path(), Track::Others, 0)).len(), 100);
        assert_eq!(read(&chunk_path(dir.path(), Track::Others, 1)).len(), 70);
    }

    #[test]
    fn tracks_at_different_device_rates_put_the_same_sound_at_the_same_sample() {
        // A click 1 s into the meeting, captured by a 48 kHz mic and a 44.1 kHz tap that each
        // started at a different moment.
        let dir = tempfile::tempdir().unwrap();
        let start = Instant::now();
        let click_at = |rate: u32, first: Duration, buf: usize| {
            let stats = Arc::new(TrackStats::default());
            let track = if rate == 48_000 {
                Track::Me
            } else {
                Track::Others
            };
            let mut w = TrackWriter::new(dir.path(), track, rate, start, stats).unwrap();
            let total = 2 * rate as usize;
            let mut audio = vec![0.0f32; total];
            audio[rate as usize..rate as usize + rate as usize / 100].fill(0.8);
            let skip = (first.as_secs_f64() * rate as f64) as usize;
            for (i, block) in audio[skip..].chunks(buf).enumerate() {
                let end = skip + (i * buf) + block.len();
                let arrived = start + Duration::from_secs_f64(end as f64 / rate as f64);
                w.push(arrived, block).unwrap();
            }
            let written = w.finish(None).unwrap();
            let samples = read(&chunk_path(dir.path(), track, 0));
            assert_eq!(samples.len() as u64, written);
            samples.iter().position(|s| s.abs() > 8000).unwrap()
        };
        let mic = click_at(48_000, Duration::from_millis(30), 512);
        let tap = click_at(44_100, Duration::from_millis(5), 441);
        // 1 s at 16 kHz, within 1 ms on both tracks.
        assert!(mic.abs_diff(16_000) <= 16, "mic click at {mic}");
        assert!(tap.abs_diff(16_000) <= 16, "tap click at {tap}");
    }
}
