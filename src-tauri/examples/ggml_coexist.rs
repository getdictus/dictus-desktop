//! Loads three ggml copies in one process: llama.cpp (llama-cpp-2), whisper.cpp
//! (transcribe-rs) and transcribe.cpp (transcribe-cpp, Cohere Transcribe 2 Nano).
//! Whisper runs twice before Nano and once after, on the same clip: the two
//! runs before Nano show Whisper's own run-to-run variation, so a change after
//! Nano can be told apart from it.
//!
//! Prints lengths and scores only, never transcript text: the clip may come
//! from the private test-voices corpus.
//!
//! Run: `cargo run --features ggml-probe --example ggml_coexist -- <whisper.bin> <nano.gguf> <clip.wav> [lang]`
//! The clip must be 16 kHz mono WAV.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Instant;

use transcribe_rs::whisper_cpp::{WhisperEngine, WhisperInferenceParams};

fn read_wav(path: &PathBuf) -> Vec<f32> {
    let mut reader = hound::WavReader::open(path).expect("open wav");
    let spec = reader.spec();
    assert_eq!(spec.sample_rate, 16_000, "clip must be 16 kHz");
    assert_eq!(spec.channels, 1, "clip must be mono");
    match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().map(|s| s.unwrap()).collect(),
        hound::SampleFormat::Int => {
            let scale = (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.unwrap() as f32 / scale)
                .collect()
        }
    }
}

fn words(text: &str) -> HashSet<String> {
    text.split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

fn overlap(a: &str, b: &str) -> f32 {
    let (a, b) = (words(a), words(b));
    let union = a.union(&b).count().max(1);
    a.intersection(&b).count() as f32 / union as f32
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let whisper_path = PathBuf::from(&args[1]);
    let nano_path = PathBuf::from(&args[2]);
    let clip = PathBuf::from(&args[3]);
    let lang = args.get(4).cloned();

    let pcm = read_wav(&clip);
    println!("clip_s={:.1}", pcm.len() as f32 / 16_000.0);

    let _llama = llama_cpp_2::llama_backend::LlamaBackend::init().expect("llama backend init");
    println!("llama backend: initialised");

    let t = Instant::now();
    let mut whisper = WhisperEngine::load(&whisper_path).expect("whisper load");
    println!("whisper load ms={}", t.elapsed().as_millis());
    let params = WhisperInferenceParams {
        language: lang.clone(),
        ..Default::default()
    };
    let w1 = whisper
        .transcribe_with(&pcm, &params)
        .expect("whisper run 1")
        .text;
    println!("whisper run1 chars={}", w1.len());
    let w1b = whisper
        .transcribe_with(&pcm, &params)
        .expect("whisper run 1b")
        .text;
    println!(
        "whisper run1b (control, before Nano) chars={} identical_to_run1={}",
        w1b.len(),
        w1 == w1b
    );

    let t = Instant::now();
    let nano = transcribe_cpp::Model::load(&nano_path).expect("nano load");
    println!(
        "nano load ms={} arch={} variant={} backend={} transcribe.cpp={}",
        t.elapsed().as_millis(),
        nano.arch(),
        nano.variant(),
        nano.backend(),
        transcribe_cpp::version()
    );
    println!(
        "nano supports transcript_style={}",
        nano.supports(transcribe_cpp::Feature::TranscriptStyle)
    );
    let mut session = nano.session().expect("nano session");
    let t = Instant::now();
    let n = session
        .run(
            &pcm,
            &transcribe_cpp::RunOptions {
                language: lang.clone(),
                ..Default::default()
            },
        )
        .expect("nano run")
        .text;
    println!(
        "nano run ms={} chars={} truncated={}",
        t.elapsed().as_millis(),
        n.len(),
        session.was_truncated()
    );

    let w2 = whisper
        .transcribe_with(&pcm, &params)
        .expect("whisper run 2")
        .text;
    println!(
        "whisper run2 chars={} identical_to_run1={}",
        w2.len(),
        w1 == w2
    );
    println!("word_overlap(whisper, nano)={:.2}", overlap(&w1, &n));

    drop(session);
    drop(nano);
    drop(whisper);
    println!("COEXIST OK");
}
