//! Silero VAD v6's frame probabilities against its own Python wrapper (testdata/audio/silero-v6.json).
//! The model: VRCT_SILERO_ASSETS, or native/third_party/silero-vad (fetch-native).
use serde_json::Value;
use std::path::{Path, PathBuf};
use vrct_audio::audioop::{self, Pcm16MonoNormalizer};
use vrct_audio::vad::FRAME_SAMPLES;
use vrct_ocr::silero::SileroVad;

fn native() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The samples of a PCM16 WAV file (the "data" chunk)
fn wav_data(path: &Path) -> Vec<u8> {
    let bytes = std::fs::read(path).unwrap();
    let mut pos = 12;
    while pos + 8 <= bytes.len() {
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        if &bytes[pos..pos + 4] == b"data" {
            return bytes[pos + 8..pos + 8 + size].to_vec();
        }
        pos += 8 + size + size % 2;
    }
    panic!("no data chunk in {}", path.display());
}

#[test]
fn silero_v6_matches_its_python_wrapper() {
    let assets = std::env::var_os("VRCT_SILERO_ASSETS").map(PathBuf::from).unwrap_or_else(|| native().join("third_party/silero-vad"));
    if !assets.join("silero_vad.onnx").is_file() {
        eprintln!("SKIPPED: no silero_vad.onnx in {} (run fetch-native)", assets.display());
        return;
    }
    // silero-vad 6.3's OnnxWrapper on onnxruntime 1.30.0 over these clips in one stream (no reset)
    let data: Value = serde_json::from_slice(&std::fs::read(native().join("testdata/audio/silero-v6.json")).unwrap()).unwrap();
    let pcm: Vec<u8> = data["clips"].as_array().unwrap().iter()
        .flat_map(|c| wav_data(&native().join(format!("testdata/whisper/audio/{}.wav", c.as_str().unwrap()))))
        .collect();
    let samples: Vec<f32> = pcm.as_chunks::<2>().0.iter().map(|&s| f32::from(i16::from_le_bytes(s)) / 32768.0).collect();
    let mut silero = SileroVad::new(&assets).unwrap();
    let want = data["probs"].as_array().unwrap();
    assert_eq!(samples.len() / FRAME_SAMPLES, want.len());
    for (i, frame) in samples.as_chunks::<FRAME_SAMPLES>().0.iter().enumerate() {
        let got = silero.probability(frame).unwrap();
        assert_eq!(f64::from(got), want[i].as_f64().unwrap(), "frame {i}");
    }
}
