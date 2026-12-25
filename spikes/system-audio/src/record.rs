use crate::platform::{self, Source};
use anyhow::{bail, Context, Result};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use rubato::{FftFixedIn, Resampler};
use serde_json::json;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const OUT_RATE: u32 = 16_000;
const CHUNK: usize = 1024;

/// What the callback, writer and main threads share about one track.
struct Clock {
    /// Estimated wall time of the first captured frame: the first callback minus its length.
    first_frame: OnceLock<Instant>,
    /// Latest callback: when it ran and the frames delivered so far, including it.
    last: Mutex<(Instant, u64)>,
    errors: AtomicU64,
}

impl Clock {
    fn new() -> Self {
        Self {
            first_frame: OnceLock::new(),
            last: Mutex::new((Instant::now(), 0)),
            errors: AtomicU64::new(0),
        }
    }

    fn frames(&self) -> u64 {
        self.last.lock().unwrap().1
    }
}

struct Track {
    name: &'static str,
    source_label: String,
    rate: u32,
    channels: u16,
    format: SampleFormat,
    buffer: cpal::BufferSize,
    clock: Arc<Clock>,
    stream: cpal::Stream,
    writer: JoinHandle<Result<u64>>,
}

pub fn run(seconds: u64, out: &Path, checkpoint_secs: u64) -> Result<()> {
    std::fs::create_dir_all(out)?;
    let (me, others) = platform::sources()?;
    let stop = Arc::new(AtomicBool::new(false));
    let started_unix_ms = unix_ms();
    let t0 = Instant::now();

    let me = start("me", me, &out.join("me.wav"), stop.clone(), t0)?;
    let others = start("others", others, &out.join("others.wav"), stop.clone(), t0)?;
    for t in [&me, &others] {
        eprintln!(
            "{}: {} {} Hz {} ch {:?} buffer {:?}",
            t.name, t.source_label, t.rate, t.channels, t.format, t.buffer
        );
    }

    // Opening can block on a permission prompt (macOS), so the length counts from here.
    let opened = Instant::now();
    let mut checkpoints = Vec::new();
    let end = opened + Duration::from_secs(seconds);
    let mut next = opened + Duration::from_secs(checkpoint_secs);
    while Instant::now() < end {
        std::thread::sleep(next.min(end).saturating_duration_since(Instant::now()));
        if Instant::now() >= next {
            let (a, b) = (skew_ms(&me), skew_ms(&others));
            let t = t0.elapsed().as_secs_f64();
            if let (Some(a), Some(b)) = (a, b) {
                eprintln!("t={t:7.1}s me_skew={a:8.2}ms others_skew={b:8.2}ms");
                checkpoints.push(json!({ "t_s": t, "me_skew_ms": a, "others_skew_ms": b }));
            } else {
                eprintln!("t={t:7.1}s waiting for first callback: me={a:?} others={b:?}");
            }
            next += Duration::from_secs(checkpoint_secs);
        }
    }

    let report = json!({
        "started_unix_ms": started_unix_ms,
        "seconds": seconds,
        "out_rate": OUT_RATE,
        "streams_open_ms_after_start": opened.duration_since(t0).as_secs_f64() * 1000.0,
        "me": finish(&me, t0, started_unix_ms),
        "others": finish(&others, t0, started_unix_ms),
        "drift": drift(&checkpoints),
        "checkpoints": checkpoints,
    });
    drop(me.stream);
    drop(others.stream);
    stop.store(true, Ordering::SeqCst);
    let mut report = report;
    report["me"]["wav_samples"] = json!(me.writer.join().expect("me writer panicked")?);
    report["others"]["wav_samples"] =
        json!(others.writer.join().expect("others writer panicked")?);

    let path = out.join("timing.json");
    std::fs::write(&path, serde_json::to_string_pretty(&report)?)?;
    println!("{}", serde_json::to_string_pretty(&report["drift"])?);
    println!(
        "wrote {} {} {}",
        out.join("me.wav").display(),
        out.join("others.wav").display(),
        path.display()
    );
    Ok(())
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// At the latest callback: audio delivered minus wall time since the first frame. Its change
/// over the run is how far this track's sample clock moves against the system clock.
fn skew_ms(t: &Track) -> Option<f64> {
    let first = *t.clock.first_frame.get()?;
    let (at, frames) = *t.clock.last.lock().unwrap();
    let audio_s = frames as f64 / t.rate as f64;
    Some((audio_s - at.duration_since(first).as_secs_f64()) * 1000.0)
}

fn finish(t: &Track, t0: Instant, started_unix_ms: u64) -> serde_json::Value {
    let first = t
        .clock
        .first_frame
        .get()
        .map(|f| f.saturating_duration_since(t0).as_secs_f64() * 1000.0);
    json!({
        "source": t.source_label,
        "device_rate": t.rate,
        "device_channels": t.channels,
        "device_format": format!("{:?}", t.format),
        "buffer": format!("{:?}", t.buffer),
        "first_frame_ms_after_start": first,
        "first_frame_unix_ms": first.map(|f| started_unix_ms as f64 + f),
        "device_frames": t.clock.frames(),
        "stream_errors": t.clock.errors.load(Ordering::SeqCst),
    })
}

/// Drift between the two tracks, relative to the first checkpoint: positive means "me" has
/// delivered more audio than "others" for the same wall time.
fn drift(checkpoints: &[serde_json::Value]) -> serde_json::Value {
    let pairs: Vec<(f64, f64)> = checkpoints
        .iter()
        .map(|c| {
            let d = c["me_skew_ms"].as_f64().unwrap() - c["others_skew_ms"].as_f64().unwrap();
            (c["t_s"].as_f64().unwrap(), d)
        })
        .collect();
    let Some(&(t_first, d_first)) = pairs.first() else {
        return json!(null);
    };
    let rel: Vec<f64> = pairs.iter().map(|(_, d)| d - d_first).collect();
    let max_abs = rel.iter().fold(0.0f64, |m, d| m.max(d.abs()));
    let (t_last, _) = *pairs.last().unwrap();
    let last = *rel.last().unwrap();
    let ppm = if t_last > t_first {
        last / 1000.0 / (t_last - t_first) * 1e6
    } else {
        0.0
    };
    json!({
        "checkpoints": pairs.len(),
        "span_s": t_last - t_first,
        "final_drift_ms": last,
        "max_abs_drift_ms": max_abs,
        "drift_ppm": ppm,
    })
}

fn start(
    name: &'static str,
    src: Source,
    path: &Path,
    stop: Arc<AtomicBool>,
    t0: Instant,
) -> Result<Track> {
    let Source {
        device,
        config,
        label,
    } = src;
    let (rate, channels, format) = (
        config.sample_rate(),
        config.channels(),
        config.sample_format(),
    );
    let buffer = platform::buffer_size(&config);
    let clock = Arc::new(Clock::new());
    let (tx, rx) = channel::<Vec<f32>>();
    let writer = {
        let (path, clock) = (path.to_owned(), clock.clone());
        std::thread::spawn(move || write_wav(rx, rate, &path, &stop, &clock, t0))
    };
    let mut stream_config: cpal::StreamConfig = config.into();
    stream_config.buffer_size = buffer;
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, &stream_config, tx, clock.clone()),
        SampleFormat::I16 => build::<i16>(&device, &stream_config, tx, clock.clone()),
        SampleFormat::I32 => build::<i32>(&device, &stream_config, tx, clock.clone()),
        SampleFormat::U8 => build::<u8>(&device, &stream_config, tx, clock.clone()),
        f => bail!("{name}: unsupported sample format {f:?}"),
    }
    .with_context(|| format!("{name}: open {label} with {buffer:?}"))?;
    stream
        .play()
        .with_context(|| format!("{name}: start {label}"))?;
    Ok(Track {
        name,
        source_label: label,
        rate,
        channels,
        format,
        buffer,
        clock,
        stream,
        writer,
    })
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    tx: Sender<Vec<f32>>,
    clock: Arc<Clock>,
) -> Result<cpal::Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let ch = config.channels as usize;
    let rate = config.sample_rate as f64;
    let err_clock = clock.clone();
    Ok(device.build_input_stream(
        *config,
        move |data: &[T], _: &cpal::InputCallbackInfo| {
            let now = Instant::now();
            let mono: Vec<f32> = data
                .chunks_exact(ch)
                .map(|f| {
                    f.iter()
                        .map(|&s| <f32 as FromSample<T>>::from_sample_(s))
                        .sum::<f32>()
                        / ch as f32
                })
                .collect();
            clock
                .first_frame
                .get_or_init(|| now - Duration::from_secs_f64(mono.len() as f64 / rate));
            {
                let mut last = clock.last.lock().unwrap();
                *last = (now, last.1 + mono.len() as u64);
            }
            let _ = tx.send(mono);
        },
        move |e| {
            err_clock.errors.fetch_add(1, Ordering::SeqCst);
            eprintln!("stream error: {e}");
        },
        None,
    )?)
}

/// Downmixed device-rate audio in, 16 kHz mono i16 WAV out, padded at the start with silence
/// so that sample 0 of every track is the moment recording started. Returns the samples written.
fn write_wav(
    rx: Receiver<Vec<f32>>,
    rate: u32,
    path: &Path,
    stop: &AtomicBool,
    clock: &Clock,
    t0: Instant,
) -> Result<u64> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: OUT_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut wav = hound::WavWriter::create(path, spec)?;
    let mut resampler = (rate != OUT_RATE)
        .then(|| FftFixedIn::<f32>::new(rate as usize, OUT_RATE as usize, CHUNK, 1, 1))
        .transpose()?;
    // The FFT resampler delays its output: drop that many samples so the WAV starts at the
    // first captured frame, which the drift check relies on.
    let mut skip = resampler.as_ref().map_or(0, |r| r.output_delay());
    let mut pending: Vec<f32> = Vec::new();
    let (mut frames_in, mut written, mut padded) = (0u64, 0u64, 0u64);
    let mut put = |wav: &mut hound::WavWriter<_>, samples: &[f32], limit: u64| -> Result<()> {
        for &s in samples {
            if skip > 0 {
                skip -= 1;
                continue;
            }
            if written >= limit {
                break;
            }
            wav.write_sample((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)?;
            written += 1;
        }
        Ok(())
    };
    loop {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(buf) => {
                if frames_in == 0 {
                    let lead = clock
                        .first_frame
                        .get()
                        .map_or(0.0, |f| f.saturating_duration_since(t0).as_secs_f64());
                    let pad = (lead * OUT_RATE as f64).round() as u64;
                    for _ in 0..pad {
                        wav.write_sample(0i16)?;
                    }
                    padded = pad;
                }
                frames_in += buf.len() as u64;
                match resampler.as_mut() {
                    None => put(&mut wav, &buf, u64::MAX)?,
                    Some(r) => {
                        pending.extend_from_slice(&buf);
                        while pending.len() >= CHUNK {
                            let out = r.process(&[&pending[..CHUNK]], None)?;
                            put(&mut wav, &out[0], u64::MAX)?;
                            pending.drain(..CHUNK);
                        }
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) if !stop.load(Ordering::SeqCst) => {}
            Err(_) => break,
        }
    }
    if let Some(r) = resampler.as_mut() {
        let expected = frames_in * OUT_RATE as u64 / rate as u64;
        pending.resize(CHUNK, 0.0);
        for _ in 0..3 {
            let out = r.process(&[&pending[..]], None)?;
            put(&mut wav, &out[0], expected)?;
            pending.iter_mut().for_each(|s| *s = 0.0);
        }
    }
    wav.finalize()?;
    Ok(padded + written)
}
