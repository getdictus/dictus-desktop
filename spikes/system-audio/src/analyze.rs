//! Offline checks on a recorded pair: levels, marker tones (drift from the audio itself) and,
//! given the two clips that were played, which clip each track contains.

use anyhow::{ensure, Result};
use serde_json::json;
use std::path::{Path, PathBuf};

const RATE: f32 = 16_000.0;
const ENV_HZ: usize = 100;

fn read(path: &Path) -> Result<Vec<f32>> {
    let mut r = hound::WavReader::open(path)?;
    let spec = r.spec();
    ensure!(
        spec.sample_rate == 16_000 && spec.channels == 1 && spec.bits_per_sample == 16,
        "{} must be 16 kHz mono 16-bit",
        path.display()
    );
    Ok(r.samples::<i16>()
        .map(|s| s.map(|s| s as f32 / 32768.0))
        .collect::<Result<_, _>>()?)
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

fn rms(x: &[f32]) -> f32 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt()
}

fn levels(x: &[f32]) -> serde_json::Value {
    let peak = x.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let windows: Vec<f32> = x
        .chunks(10 * RATE as usize)
        .map(|w| (db(rms(w)) * 10.0).round() / 10.0)
        .collect();
    json!({
        "seconds": x.len() as f32 / RATE,
        "rms_dbfs": db(rms(x)),
        "peak_dbfs": db(peak),
        "rms_dbfs_per_10s": windows,
    })
}

/// Onsets (seconds) of a pure tone at `hz`: 10 ms frames where the Goertzel power at `hz`
/// holds most of the frame energy and the frame is loud. Onsets closer than 1 s merge.
fn markers(x: &[f32], hz: f32) -> Vec<f64> {
    let n = (RATE as usize) / 100;
    let k = 2.0 * (2.0 * std::f32::consts::PI * hz / RATE).cos();
    let mut out: Vec<f64> = Vec::new();
    let mut prev_hit = false;
    for (i, f) in x.chunks_exact(n).enumerate() {
        let (mut s1, mut s2) = (0.0f32, 0.0f32);
        for &v in f {
            let s0 = v + k * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        let tone = (s1 * s1 + s2 * s2 - k * s1 * s2) * 2.0 / (n * n) as f32;
        let energy = rms(f).powi(2);
        let hit = energy > 1e-3 && tone / energy > 0.6;
        if hit && !prev_hit {
            let t = (i * n) as f64 / RATE as f64;
            if out.last().is_none_or(|&l| t - l > 1.0) {
                out.push(t);
            }
        }
        prev_hit = hit;
    }
    out
}

fn envelope(x: &[f32]) -> Vec<f32> {
    x.chunks(RATE as usize / ENV_HZ).map(rms).collect()
}

/// Best Pearson correlation of 20 s of the track envelope (from 5 s in) against the reference
/// clip's envelope, played in a loop, over every lag. Near 1: the track contains the clip.
fn contains(track: &[f32], reference: &[f32]) -> Option<f32> {
    let t: Vec<f32> = envelope(track)
        .into_iter()
        .skip(5 * ENV_HZ)
        .take(20 * ENV_HZ)
        .collect();
    let once = envelope(reference);
    if t.len() < 20 * ENV_HZ || once.len() < ENV_HZ {
        return None;
    }
    let r: Vec<f32> = once
        .iter()
        .cycle()
        .take(once.len() + t.len())
        .copied()
        .collect();
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
    let tm = mean(&t);
    let td: Vec<f32> = t.iter().map(|v| v - tm).collect();
    let tn = td.iter().map(|v| v * v).sum::<f32>().sqrt();
    if tn == 0.0 {
        return None;
    }
    let mut best: Option<f32> = None;
    for lag in 0..once.len() {
        let w = &r[lag..lag + t.len()];
        let wm = mean(w);
        let (mut num, mut wn) = (0.0f32, 0.0f32);
        for (a, b) in w.iter().zip(&td) {
            num += (a - wm) * b;
            wn += (a - wm) * (a - wm);
        }
        if wn > 0.0 {
            let c = num / (wn.sqrt() * tn);
            best = Some(best.map_or(c, |b: f32| b.max(c)));
        }
    }
    best
}

pub fn run(dir: &Path, marker_hz: f32, refs: Option<(PathBuf, PathBuf)>) -> Result<()> {
    let me = read(&dir.join("me.wav"))?;
    let others = read(&dir.join("others.wav"))?;
    let (mm, mo) = (markers(&me, marker_hz), markers(&others, marker_hz));
    let offsets: Vec<f64> = mm.iter().zip(&mo).map(|(a, b)| (b - a) * 1000.0).collect();
    let marker_drift = match (
        offsets.first(),
        offsets.len() == mm.len() && mm.len() == mo.len(),
    ) {
        (Some(&first), true) => {
            let rel: Vec<f64> = offsets.iter().map(|o| o - first).collect();
            json!({
                "pairs": offsets.len(),
                "span_s": mm.last().unwrap() - mm.first().unwrap(),
                "offset_ms_first": first,
                "drift_ms_last": rel.last(),
                "drift_ms_max_abs": rel.iter().fold(0.0f64, |m, d| m.max(d.abs())),
                "resolution_ms": 10,
            })
        }
        _ => {
            json!({ "error": "marker counts differ or none found", "me": mm.len(), "others": mo.len() })
        }
    };
    let mut report = json!({
        "me": levels(&me),
        "others": levels(&others),
        "markers": { "hz": marker_hz, "me_s": mm, "others_s": mo, "drift": marker_drift },
    });
    if let Some((ref_me, ref_others)) = refs {
        let (a, b) = (read(&ref_me)?, read(&ref_others)?);
        report["separation"] = json!({
            "me_contains_me_clip": contains(&me, &a),
            "me_contains_others_clip": contains(&me, &b),
            "others_contains_me_clip": contains(&others, &a),
            "others_contains_others_clip": contains(&others, &b),
        });
    }
    let text = serde_json::to_string_pretty(&report)?;
    std::fs::write(dir.join("analysis.json"), &text)?;
    println!("{text}");
    Ok(())
}
