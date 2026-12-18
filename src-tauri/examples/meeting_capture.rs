//! Records a meeting through `MeetingRecorder`, the object behind the `start_meeting_recording`,
//! `meeting_recording_status` and `stop_meeting_recording` commands, without the app or its data.
//!
//!   cargo run --example meeting_capture -- --seconds 60 --out <dir> [--play]
//!
//! `<dir>` stands in for `<app data>/meetings`. With `--play` (macOS), once both tracks are open,
//! `afplay` plays a 0.1 s 1 kHz beep every 5 s at low volume: "Others" gets it digitally, "Me"
//! through the room. Prints a JSON report: per track, the duration on disk, levels, lost audio,
//! stream errors, and the beep onsets, whose offsets between tracks show the alignment.

use dictus_app_lib::meeting::{MeetingRecorder, MeetingReport, MeetingStatus, OUT_RATE};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const BEEP_EVERY_S: u32 = 5;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1).cloned())
    };
    let seconds: u64 = flag("--seconds").ok_or("--seconds N")?.parse()?;
    let out = PathBuf::from(flag("--out").ok_or("--out <dir>")?);
    let play = args.iter().any(|a| a == "--play");

    let recorder = MeetingRecorder::default();
    let opening = Instant::now();
    let status = recorder.start(&out).map_err(|e| format!("start: {e}"))?;
    let open_ms = opening.elapsed().as_millis();
    let MeetingStatus::Recording { report } = status else {
        return Err("start did not return a recording".into());
    };
    eprintln!("recording into {} (opened in {open_ms} ms)", report.folder);

    let player = if play {
        let feed = Path::new(&report.folder).join("feed.wav");
        write_feed(&feed, seconds as u32)?;
        Some(
            std::process::Command::new("afplay")
                .args(["-v", "0.2", "-t", &seconds.to_string()])
                .arg(&feed)
                .spawn()?,
        )
    } else {
        None
    };

    // Poll like the Debug page does, and keep the highest level each track reached.
    let mut peak = [0f32; 2];
    let end = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(250));
        if let MeetingStatus::Recording { report } = recorder.status() {
            peak[0] = peak[0].max(report.me.level);
            peak[1] = peak[1].max(report.others.level);
        }
    }
    let MeetingStatus::Idle { last: Some(last) } = recorder.stop() else {
        return Err("stop did not return the last recording".into());
    };
    if let Some(mut player) = player {
        let _ = player.kill();
        let _ = player.wait();
    }

    let folder = PathBuf::from(&last.folder);
    let me = analyze(&folder, "me")?;
    let others = analyze(&folder, "others")?;
    let offsets: Vec<f64> = me
        .onsets_ms
        .iter()
        .filter_map(|m| {
            others
                .onsets_ms
                .iter()
                .map(|o| m - o)
                .find(|d| d.abs() < 1000.0)
        })
        .collect();
    let report = json!({
        "seconds_requested": seconds,
        "open_ms": open_ms,
        "status_at_stop": status_json(&last),
        "highest_status_level": { "me": peak[0], "others": peak[1] },
        "me": me.to_json(),
        "others": others.to_json(),
        "tracks_same_length": me.samples == others.samples,
        "beep_offsets_me_minus_others_ms": offsets,
        "meeting_json": serde_json::from_slice::<serde_json::Value>(&std::fs::read(folder.join("meeting.json"))?)?,
    });
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

fn status_json(r: &MeetingReport) -> serde_json::Value {
    serde_json::to_value(r).unwrap_or_default()
}

struct TrackFiles {
    chunks: Vec<(String, u64)>,
    samples: u64,
    peak_dbfs: f64,
    rms_dbfs: f64,
    onsets_ms: Vec<f64>,
}

impl TrackFiles {
    fn to_json(&self) -> serde_json::Value {
        json!({
            "chunks": self.chunks.iter().map(|(n, s)| json!({ "file": n, "samples": s })).collect::<Vec<_>>(),
            "samples": self.samples,
            "duration_s": self.samples as f64 / OUT_RATE as f64,
            "peak_dbfs": self.peak_dbfs,
            "rms_dbfs": self.rms_dbfs,
            "beep_onsets_ms": self.onsets_ms,
        })
    }
}

/// Reads every chunk of a track back from disk.
fn analyze(folder: &Path, stem: &str) -> Result<TrackFiles, Box<dyn std::error::Error>> {
    let mut chunks = Vec::new();
    let mut samples: Vec<f64> = Vec::new();
    for i in 0.. {
        let name = format!("{stem}-{i:03}.wav");
        let path = folder.join(&name);
        if !path.exists() {
            break;
        }
        let mut reader = hound::WavReader::open(&path)?;
        let spec = reader.spec();
        assert_eq!(
            (spec.sample_rate, spec.channels, spec.bits_per_sample),
            (OUT_RATE, 1, 16)
        );
        let before = samples.len();
        for s in reader.samples::<i16>() {
            samples.push(s? as f64 / i16::MAX as f64);
        }
        chunks.push((name, (samples.len() - before) as u64));
    }
    let db = |x: f64| 20.0 * x.max(1e-9).log10();
    let peak = samples.iter().fold(0f64, |m, s| m.max(s.abs()));
    let rms = (samples.iter().map(|s| s * s).sum::<f64>() / samples.len().max(1) as f64).sqrt();
    Ok(TrackFiles {
        chunks,
        samples: samples.len() as u64,
        peak_dbfs: db(peak),
        rms_dbfs: db(rms),
        onsets_ms: onsets(&samples),
    })
}

/// Where a 1 kHz beep starts: the 5 ms energy of a narrow band around 1 kHz rises above a
/// third of its highest value, after at least 2 s below it.
fn onsets(samples: &[f64]) -> Vec<f64> {
    let win = OUT_RATE as usize / 200;
    let w = 2.0 * std::f64::consts::PI * 1000.0 / OUT_RATE as f64;
    let energy: Vec<f64> = samples
        .chunks(win)
        .map(|c| {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, s) in c.iter().enumerate() {
                re += s * (w * i as f64).cos();
                im += s * (w * i as f64).sin();
            }
            re * re + im * im
        })
        .collect();
    let top = energy.iter().cloned().fold(0.0, f64::max);
    if top <= 0.0 {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut last_loud: Option<usize> = None;
    for (i, e) in energy.iter().enumerate() {
        if *e > top / 3.0 {
            if last_loud.is_none_or(|l| i - l >= 400) {
                found.push(i as f64 * 5.0);
            }
            last_loud = Some(i);
        }
    }
    found
}

/// A 0.1 s, 1 kHz beep every few seconds, silence in between, at 16 kHz.
fn write_feed(path: &Path, seconds: u32) -> hound::Result<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: OUT_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut wav = hound::WavWriter::create(path, spec)?;
    for n in 0..seconds * OUT_RATE {
        let t = n % (BEEP_EVERY_S * OUT_RATE);
        let s = if (OUT_RATE..OUT_RATE + OUT_RATE / 10).contains(&t) {
            0.5 * (2.0 * std::f64::consts::PI * 1000.0 * n as f64 / OUT_RATE as f64).sin()
        } else {
            0.0
        };
        wav.write_sample((s * i16::MAX as f64) as i16)?;
    }
    wav.finalize()
}
