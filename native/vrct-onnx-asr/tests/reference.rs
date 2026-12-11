//! Both model families against their references on the 28 clips of testdata/whisper/audio.
//!
//! - fbank.rs against kaldi-native-fbank 1.23.0 (kanaria-features.json: the frame count, some
//!   whole frames and every frame's sum of three clips, with Kanaria's model.json preprocessing).
//!   knf's kissfft is built with -ffast-math, so the values match to a tolerance, not to the bit.
//! - Kanaria v1.0 (huggingface.co/Parakeet-Inc/kanaria at f3a3e7d8d36931e281bebc41764d705b64895339)
//!   against its examples/v1_0/python/recognize.py (kanaria-reference.json: the text, or that it
//!   refused the clip).
//! - SenseVoiceSmall (huggingface.co/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17
//!   at 2365baeacb507f821a0c8120fcee3d484dba7a07) against sherpa-onnx 2.0.4
//!   (sensevoice-reference.json), auto and forced language, ITN on and off.
//!
//! The float models must give the reference's text. The quantized ones (Kanaria's encoder.q8.onnx,
//! SenseVoice's model.int8.onnx) flip on the last bits of the features and on the onnxruntime
//! version (the references run 1.24.4 and 1.28.2, VRCT 1.30.0): they are checked against the
//! outputs accepted for onnxruntime 1.30.0 ("ort-1.30.0"), and their count of texts identical to
//! the reference is printed.
//!
//! VRCT_WEIGHTS_ROOTS: folders holding weights/transducer/kanaria/onnx/v1_0 and
//! weights/sensevoice/sensevoice-small (';'-separated). A model file not found is skipped (and says
//! so).
use serde_json::Value;
use std::path::{Path, PathBuf};
use vrct_onnx_asr::fbank::Fbank;
use vrct_onnx_asr::{transducer, Model};

/// int16 samples / 32768 in float32, as soundfile.read(dtype="float32") gives them
fn read_wav(name: &str) -> Vec<f32> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../testdata/whisper/audio").join(format!("{name}.wav"));
    let mut reader = hound::WavReader::open(path).unwrap();
    let spec = reader.spec();
    assert_eq!((spec.sample_rate, spec.channels, spec.bits_per_sample), (16000, 1, 16));
    reader.samples::<i16>().map(|s| s.unwrap() as f32 / 32768.0).collect()
}

fn model_dir(folder: &str, file: &str) -> Option<PathBuf> {
    let dir = std::env::var("VRCT_WEIGHTS_ROOTS")
        .ok()?
        .split(';')
        .map(|root| Path::new(root).join("weights").join(folder))
        .find(|dir| dir.join(file).is_file());
    if dir.is_none() {
        eprintln!("SKIPPED {file}: no weights/{folder}/{file} in VRCT_WEIGHTS_ROOTS");
    }
    dir
}

#[test]
fn features_match_kaldi_native_fbank() {
    let data: Value = serde_json::from_str(include_str!("kanaria-features.json")).unwrap();
    let fbank = Fbank::new(&transducer::fbank_options(&data["preprocessing"]).unwrap()).unwrap();
    let bins = fbank.num_bins;
    let mut worst = 0f64;
    for (clip, want) in data["clips"].as_object().unwrap() {
        let got = fbank.compute(&read_wav(clip));
        assert_eq!(got.len() / bins, want["num_frames"].as_u64().unwrap() as usize, "{clip}: frame count");
        for (frame, values) in want["frames"].as_object().unwrap() {
            let row = &got[frame.parse::<usize>().unwrap() * bins..][..bins];
            for (g, w) in row.iter().zip(values.as_array().unwrap()) {
                worst = worst.max((*g as f64 - w.as_f64().unwrap()).abs());
            }
        }
        for (row, sum) in got.chunks(bins).zip(want["frame_sums"].as_array().unwrap()) {
            let s: f64 = row.iter().map(|&v| v as f64).sum();
            assert!((s - sum.as_f64().unwrap()).abs() < 2e-3, "{clip}: frame sum {s} != {sum}");
        }
    }
    eprintln!("largest difference in a feature value: {worst:e}");
    assert!(worst < 1e-4, "largest difference {worst}");
}

/// Runs every clip of `expected` and lists the differences; `expected` holds "text" (and "lang")
/// or, for a clip the reference refused, neither.
fn compare(expected: &Value, mut run: impl FnMut(&str) -> anyhow::Result<vrct_onnx_asr::Transcript>, strip_tags: bool) -> Vec<String> {
    let mut differences = vec![];
    for (clip, want) in expected.as_object().unwrap() {
        let got = run(clip);
        let text = want["text"].as_str().map(|t| if strip_tags { without_tags(t) } else { t.to_string() });
        let lang = want["lang"].as_str().map(|l| l.trim_start_matches("<|").trim_end_matches("|>"));
        let same = match (&got, text) {
            (Ok(t), Some(text)) => t.text == text && lang.is_none_or(|l| t.language.as_deref() == Some(l)),
            (Err(_), None) => true,
            _ => false,
        };
        if !same {
            differences.push(format!("{clip}: {:?} {:?} != {want}", got.as_ref().map(|t| &t.text), got.as_ref().map(|t| &t.language)));
        }
    }
    differences
}

/// The reference's text with its <|...|> tags removed: sherpa-onnx keeps the tags past the first
/// four (e.g. "<|Speech|>"); this crate drops every tag.
fn without_tags(text: &str) -> String {
    let mut out = text.to_string();
    while let Some(start) = out.find("<|") {
        let Some(end) = out[start..].find("|>") else { break };
        out.replace_range(start..start + end + 2, "");
    }
    out
}

#[test]
fn kanaria_matches_recognize_py() {
    let reference: Value = serde_json::from_str(include_str!("kanaria-reference.json")).unwrap();
    for (variant, encoder) in [("q8", "encoder.q8.onnx"), ("fp32", "encoder.onnx")] {
        let Some(dir) = model_dir("transducer/kanaria/onnx/v1_0", encoder) else { continue };
        // recognize.py's threads
        let mut model = Model::load("transducer", &dir, encoder, 4).unwrap();
        // recognize.py's (len + 80) // 160 frames, 9 to 6000
        assert_eq!((model.samples(), model.languages()), (Some(1360..=960_079), vec![]));
        let mut run = |clip: &str| model.transcribe(&read_wav(clip), None, false);
        let want = &reference["recognize.py"][variant];
        let differences = compare(want, &mut run, false);
        eprintln!("{variant}: {}/{} identical to recognize.py", want.as_object().unwrap().len() - differences.len(), want.as_object().unwrap().len());
        if variant == "q8" {
            eprintln!("{}", differences.join("\n"));
            let differences = compare(&reference["ort-1.30.0"][variant], &mut run, false);
            assert!(differences.is_empty(), "{variant} against ort-1.30.0:\n{}", differences.join("\n"));
        } else {
            assert!(differences.is_empty(), "{variant}:\n{}", differences.join("\n"));
        }
    }
}

#[test]
fn sensevoice_matches_sherpa_onnx() {
    let reference: Value = serde_json::from_str(include_str!("sensevoice-reference.json")).unwrap();
    for file in ["model.int8.onnx", "model.onnx"] {
        let Some(dir) = model_dir("sensevoice/sensevoice-small", file) else { continue };
        let mut model = Model::load("sensevoice", &dir, file, 4).unwrap();
        let mut languages = model.languages();
        languages.sort();
        assert_eq!((model.samples(), languages), (None, vec!["en", "ja", "ko", "yue", "zh"]));
        for mode in ["auto-itn", "forced-itn", "auto-noitn", "forced-noitn"] {
            let mut run = |clip: &str| {
                let language = if !mode.starts_with("forced") { "auto" } else if clip.starts_with("en") { "en" } else { "ja" };
                model.transcribe(&read_wav(clip), Some(language), mode.ends_with("-itn"))
            };
            let want = &reference["sherpa-onnx"][file][mode];
            let differences = compare(want, &mut run, true);
            eprintln!("{file} {mode}: {}/{} identical to sherpa-onnx (tags removed)", want.as_object().unwrap().len() - differences.len(), want.as_object().unwrap().len());
            if file == "model.int8.onnx" {
                eprintln!("{}", differences.join("\n"));
                let differences = compare(&reference["ort-1.30.0"][file][mode], &mut run, false);
                assert!(differences.is_empty(), "{file} {mode} against ort-1.30.0:\n{}", differences.join("\n"));
            } else {
                assert!(differences.is_empty(), "{file} {mode}:\n{}", differences.join("\n"));
            }
        }
    }
}

/// SenseVoiceSmall as transcribe.cpp's GGUF (huggingface.co/ghostwriter-app/SenseVoiceSmall-gguf) on
/// transcribe.cpp 0.6.0 (TRANSCRIBE_LIB_PATH: its libtranscribe.so; skipped without it): the
/// languages, the 30 s limit, and the language and a word it hears on an English and a Japanese clip
#[test]
fn sensevoice_gguf_runs_on_transcribe_cpp() {
    let file = "SenseVoiceSmall-Q4_K_M.gguf";
    let Some(dir) = model_dir("sensevoice/sensevoice-small-gguf", file) else { return };
    if std::env::var_os("TRANSCRIBE_LIB_PATH").is_none() {
        return eprintln!("SKIPPED {file}: no TRANSCRIBE_LIB_PATH");
    }
    let mut model = Model::load("sensevoice", &dir, file, 4).unwrap();
    let mut languages = model.languages();
    languages.sort();
    assert_eq!((model.samples(), languages), (Some(1..=30 * 16000), vec!["en", "ja", "ko", "yue", "zh"]));
    let en = model.transcribe(&read_wav("en00"), None, true).unwrap();
    assert_eq!(en.language.as_deref(), Some("en"), "{en:?}");
    assert!(en.text.to_lowercase().contains("hello"), "{en:?}");
    let ja = model.transcribe(&read_wav("ja00"), Some("ja"), true).unwrap();
    assert!(ja.text.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{4e00}'..='\u{9fff}').contains(&c)), "{ja:?}");
}
