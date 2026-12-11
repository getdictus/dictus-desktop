//! Throwaway spike for issue #119: record the microphone ("me") and the computer's audio
//! output ("others") at the same time into two 16 kHz mono WAV files.

mod analyze;
mod platform;
mod record;

use anyhow::{bail, Context, Result};
use std::path::PathBuf;

const USAGE: &str = "usage:
  system-audio-spike record --seconds N --out <dir> [--checkpoint-secs 10]
  system-audio-spike devices
  system-audio-spike analyze --dir <dir> [--marker-hz 3000] [--ref-me <wav> --ref-others <wav>]";

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("record") => {
            let seconds: u64 = flag(&args, "--seconds")
                .context("--seconds is required")?
                .parse()?;
            let out = PathBuf::from(flag(&args, "--out").context("--out is required")?);
            let checkpoint: u64 = flag(&args, "--checkpoint-secs")
                .map(|s| s.parse())
                .transpose()?
                .unwrap_or(10);
            record::run(seconds, &out, checkpoint)
        }
        Some("devices") => platform::list_devices(),
        Some("analyze") => {
            let dir = PathBuf::from(flag(&args, "--dir").context("--dir is required")?);
            let marker_hz: f32 = flag(&args, "--marker-hz")
                .map(|s| s.parse())
                .transpose()?
                .unwrap_or(3000.0);
            let refs = match (flag(&args, "--ref-me"), flag(&args, "--ref-others")) {
                (Some(a), Some(b)) => Some((PathBuf::from(a), PathBuf::from(b))),
                (None, None) => None,
                _ => bail!("give both --ref-me and --ref-others, or neither"),
            };
            analyze::run(&dir, marker_hz, refs)
        }
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    }
}
