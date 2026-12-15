//! macOS proof for PR #127 (spoken punctuation). Not part of the PR.
//!
//! Runs a WAV through the same steps as `TranscriptionManager::transcribe`
//! for a Whisper model, with the app's default settings (no custom words,
//! no custom filler words, no translation):
//!   1. `audio_toolkit::decode_to_mono_16k` (the file-import decoder)
//!   2. `WhisperEngine::load` + `transcribe_with(WhisperInferenceParams { language, translate: false, initial_prompt: None, .. })`
//!   3. `audio_toolkit::filter_transcription_output(text, app_language, &None)`
//!   4. `spoken_punctuation::apply(text, language, false)` (the PR's file, included as is)
//!
//! Run: `cargo run --example proof_127 -- <model.bin> <app_language> <lang:wav>...`

#[allow(dead_code)]
#[path = "../src/spoken_punctuation.rs"]
mod spoken_punctuation;

use dictus_app_lib::audio_toolkit::{decode_to_mono_16k, filter_transcription_output};
use std::sync::atomic::AtomicBool;
use std::time::Instant;
use transcribe_rs::whisper_cpp::{WhisperEngine, WhisperInferenceParams};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let model = &args[0];
    let app_language = &args[1];
    let t = Instant::now();
    let mut engine = WhisperEngine::load(std::path::Path::new(model)).expect("load model");
    println!("model: {model} (loaded in {:.1}s)", t.elapsed().as_secs_f32());
    println!("app_language (filler-word filter): {app_language}");

    for job in &args[2..] {
        let (language, wav) = job.split_once(':').expect("lang:wav");
        let cancel = AtomicBool::new(false);
        let audio = decode_to_mono_16k(wav, &cancel, &mut |_| {}).expect("decode");
        let params = WhisperInferenceParams {
            language: if language == "auto" { None } else { Some(language.to_string()) },
            translate: false,
            initial_prompt: None,
            ..Default::default()
        };
        let t = Instant::now();
        let raw = engine.transcribe_with(&audio, &params).expect("transcribe").text;
        let secs = t.elapsed().as_secs_f32();
        let filtered = filter_transcription_output(&raw, app_language, &None);
        let converted = spoken_punctuation::apply(&filtered, language, false);

        println!();
        println!("=== language = {language}   file = {}   ({:.1}s audio, {:.1}s)",
            std::path::Path::new(wav).file_name().unwrap().to_string_lossy(),
            audio.len() as f32 / 16000.0, secs);
        println!("raw Whisper : {raw:?}");
        println!("filtered    : {filtered:?}");
        println!("converted   : {converted:?}");
        println!("converted, as displayed:");
        for line in converted.lines() {
            println!("  | {line}");
        }
    }
}
