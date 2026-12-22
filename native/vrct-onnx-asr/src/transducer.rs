//! RNN-T transducer speech recognition of one utterance, as Kanaria v1.0's
//! examples/v1_0/python/recognize.py runs it (huggingface.co/Parakeet-Inc/kanaria): Kaldi fbank
//! features (fbank.rs), the encoder over the whole utterance, then greedy search frame by frame
//! with the decoder (on a fixed-size context of the last tokens) and the joiner.
//!
//! A model folder holds model.json, an encoder (the caller picks one: Kanaria has encoder.onnx and
//! encoder.q8.onnx), decoder.onnx, joiner.onnx and tokens.txt. model.json is read for everything it
//! states: the features, the blank id, the decoder's initial context, the symbols per frame, the
//! vocabulary size and the graphs' input and output names.
use crate::fbank::{Fbank, FbankOptions, Window};
use crate::{argmax, logprob, output, read_tokens, session, Transcript};
use anyhow::{bail, ensure, Context, Result};
use ort::session::Session;
use ort::value::Tensor;
use serde_json::Value;
use std::path::Path;

/// recognize.py's accepted length in feature frames ((samples + 80) // 160): about 0.09 to 60 s.
/// Kanaria's encoder needs it: at 83 s its RotaryEmbedding fails (its cos/sin cache is too short).
const MIN_FRAMES: usize = 9;
const MAX_FRAMES: usize = 6000;

/// One graph's input and output names, in model.json's order
struct Io {
    inputs: Vec<String>,
    outputs: Vec<String>,
}

pub struct Transducer {
    encoder: Session,
    decoder: Session,
    joiner: Session,
    encoder_io: Io,
    decoder_io: Io,
    joiner_io: Io,
    fbank: Fbank,
    tokens: Vec<String>,
    blank_id: i64,
    initial_context: Vec<i64>,
    max_symbols_per_frame: usize,
}

/// model.json's files[file]: its inputs' and outputs' names
fn io(json: &Value, file: &str) -> Result<Io> {
    let names = |key: &str| -> Result<Vec<String>> {
        let list = json["files"][file][key].as_array().with_context(|| format!("model.json: no files.{file}.{key}"))?;
        list.iter().map(|v| v["name"].as_str().map(String::from).with_context(|| format!("model.json: files.{file}.{key}"))).collect()
    };
    Ok(Io { inputs: names("inputs")?, outputs: names("outputs")? })
}

/// model.json's "preprocessing" as recognize.py hands it to knf. Only what recognize.py sets is
/// supported: kaldi_fbank of 16 kHz mono (recognize.py resamples to 16 kHz whatever the json
/// says), povey window, no dither, snip_edges false.
pub fn fbank_options(p: &Value) -> Result<FbankOptions> {
    let num = |key: &str| p[key].as_f64().with_context(|| format!("preprocessing.{key}"));
    if p["type"] != "kaldi_fbank" || p["window_type"] != "povey" || num("dither")? != 0.0 || p["snip_edges"] != false
        || num("sample_rate_hz")? != 16000.0 || num("channels")? != 1.0
    {
        bail!("unsupported preprocessing (needs kaldi_fbank, 16 kHz mono, povey, dither 0, snip_edges false): {p}");
    }
    Ok(FbankOptions {
        sample_rate: num("sample_rate_hz")? as f32,
        num_bins: num("num_mel_bins")? as usize,
        frame_length_ms: num("frame_length_ms")? as f32,
        frame_shift_ms: num("frame_shift_ms")? as f32,
        window: Window::Povey,
        snip_edges: false,
        preemph: num("preemphasis_coefficient")? as f32,
        low_freq: num("low_freq_hz")? as f32,
        high_freq: num("high_freq_hz")? as f32,
    })
}

/// recognize.py's greedy search over `frames` encoder frames, generalised to model.json's
/// max_symbols_per_frame (recognize.py's loop is the case 1: one joiner call per frame).
/// `decoder` maps the context to decoder_out; `joiner` maps (frame, decoder_out) to the logits.
fn greedy_search(
    frames: usize,
    blank: i64,
    initial_context: &[i64],
    max_symbols: usize,
    mut decoder: impl FnMut(&[i64]) -> Result<Vec<f32>>,
    mut joiner: impl FnMut(usize, &[f32]) -> Result<Vec<f32>>,
) -> Result<(Vec<i64>, Vec<f32>)> {
    let mut context = initial_context.to_vec();
    let mut decoder_out = decoder(&context)?;
    let (mut tokens, mut logprobs) = (vec![], vec![]);
    for t in 0..frames {
        for _ in 0..max_symbols {
            let logits = joiner(t, &decoder_out)?;
            let token = argmax(&logits);
            if token as i64 == blank {
                break;
            }
            tokens.push(token as i64);
            logprobs.push(logprob(&logits, token));
            context.rotate_left(1);
            *context.last_mut().unwrap() = token as i64;
            decoder_out = decoder(&context)?;
        }
    }
    Ok((tokens, logprobs))
}

/// `"".join(pieces).replace("▁", " ").strip()` (Python's whitespace)
fn join_tokens<'a>(pieces: impl IntoIterator<Item = &'a str>) -> String {
    let text = pieces.into_iter().collect::<String>().replace('▁', " ");
    text.trim_matches(vrct_ocr::rapidocr::py_isspace).to_string()
}

impl Transducer {
    /// The model in `dir` with the encoder file `encoder` (listed in model.json), the encoder on
    /// `threads` intra-op threads; the decoder and the joiner on one each, as recognize.py.
    pub fn new(dir: &Path, encoder: &str, threads: usize) -> Result<Self> {
        let json_path = dir.join("model.json");
        let json: Value = serde_json::from_slice(&std::fs::read(&json_path).with_context(|| json_path.display().to_string())?)
            .with_context(|| json_path.display().to_string())?;
        if json["model_type"] != "rnnt" {
            bail!("{}: model_type {} is not rnnt", json_path.display(), json["model_type"]);
        }
        let int = |key: &str| json[key].as_i64().with_context(|| format!("model.json: {key}"));
        let vocab_size = usize::try_from(int("vocab_size")?)?;
        let initial_context: Vec<i64> = json["decoder_initial_context"].as_array().context("model.json: decoder_initial_context")?
            .iter().map(|v| v.as_i64().context("model.json: decoder_initial_context")).collect::<Result<_>>()?;
        ensure!(!initial_context.is_empty(), "model.json: empty decoder_initial_context");
        let max_symbols_per_frame = usize::try_from(int("max_symbols_per_frame")?)?;
        ensure!(max_symbols_per_frame > 0, "model.json: max_symbols_per_frame 0");
        Ok(Self {
            encoder_io: io(&json, encoder)?,
            decoder_io: io(&json, "decoder.onnx")?,
            joiner_io: io(&json, "joiner.onnx")?,
            fbank: Fbank::new(&fbank_options(&json["preprocessing"])?)?,
            tokens: read_tokens(&dir.join("tokens.txt"), vocab_size)?,
            blank_id: int("blank_id")?,
            initial_context,
            max_symbols_per_frame,
            encoder: session(&dir.join(encoder), threads)?,
            decoder: session(&dir.join("decoder.onnx"), 1)?,
            joiner: session(&dir.join("joiner.onnx"), 1)?,
        })
    }

    /// The audio lengths (samples) `transcribe` takes: MIN_FRAMES to MAX_FRAMES feature frames
    pub fn samples(&self) -> std::ops::RangeInclusive<usize> {
        self.fbank.samples_for(MIN_FRAMES)..=self.fbank.samples_for(MAX_FRAMES + 1) - 1
    }

    /// One utterance: mono samples at the model's rate (16 kHz for Kanaria), -1..1 as soundfile
    /// reads them. Errors outside recognize.py's 0.09 to 60 s.
    pub fn transcribe(&mut self, audio: &[f32]) -> Result<Transcript> {
        let frames = self.fbank.num_frames(audio.len());
        ensure!((MIN_FRAMES..=MAX_FRAMES).contains(&frames), "{frames} feature frames: use one utterance of about 0.09 to 60 seconds");
        let Self { encoder, decoder, joiner, encoder_io, decoder_io, joiner_io, fbank, tokens, blank_id, initial_context, max_symbols_per_frame } = self;
        let x = Tensor::from_array(([1usize, frames, fbank.num_bins], fbank.compute(audio)))?;
        let x_lens = Tensor::from_array(([1usize], vec![frames as i64]))?;
        let out = encoder.run(ort::inputs![encoder_io.inputs[0].as_str() => x, encoder_io.inputs[1].as_str() => x_lens])?;
        let (shape, data) = output(&out, &encoder_io.outputs[0])?.try_extract_tensor::<f32>()?;
        let dim = shape[2] as usize;
        let encoded = data.to_vec();
        let len = output(&out, &encoder_io.outputs[1])?.try_extract_tensor::<i64>()?.1[0] as usize;
        drop(out);
        ensure!(len * dim <= encoded.len(), "encoder_out_lens {len} > {} frames", encoded.len() / dim);
        let run_decoder = |context: &[i64]| -> Result<Vec<f32>> {
            let y = Tensor::from_array(([1usize, context.len()], context.to_vec()))?;
            let out = decoder.run(ort::inputs![decoder_io.inputs[0].as_str() => y])?;
            Ok(output(&out, &decoder_io.outputs[0])?.try_extract_tensor::<f32>()?.1.to_vec())
        };
        let run_joiner = |t: usize, decoder_out: &[f32]| -> Result<Vec<f32>> {
            let frame = Tensor::from_array(([1usize, dim], encoded[t * dim..(t + 1) * dim].to_vec()))?;
            let predicted = Tensor::from_array(([1usize, decoder_out.len()], decoder_out.to_vec()))?;
            let out = joiner.run(ort::inputs![joiner_io.inputs[0].as_str() => frame, joiner_io.inputs[1].as_str() => predicted])?;
            Ok(output(&out, &joiner_io.outputs[0])?.try_extract_tensor::<f32>()?.1.to_vec())
        };
        let (ids, logprobs) = greedy_search(len, *blank_id, initial_context, *max_symbols_per_frame, run_decoder, run_joiner)?;
        let pieces = ids.iter().map(|&t| tokens.get(t as usize).map(String::as_str).with_context(|| format!("token {t} not in tokens.txt")));
        let text = join_tokens(pieces.collect::<Result<Vec<_>>>()?);
        Ok(Transcript { text, language: None, tokens: ids, logprobs })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake model over vocabulary {0 blank, 1, 2}: the joiner emits `script[frame]` while the
    /// decoder's context does not end with that token yet, else blank.
    fn fake(script: &[i64], max_symbols: usize, calls: &mut Vec<Vec<i64>>) -> (Vec<i64>, Vec<f32>) {
        let decoder = |context: &[i64]| {
            calls.push(context.to_vec());
            Ok(context.iter().map(|&c| c as f32).collect())
        };
        let joiner = |t: usize, decoder_out: &[f32]| {
            let want = script[t];
            let mut logits = vec![0.0f32; 3];
            logits[if want != 0 && *decoder_out.last().unwrap() != want as f32 { want as usize } else { 0 }] = 5.0;
            Ok(logits)
        };
        greedy_search(script.len(), 0, &[-1, 0], max_symbols, decoder, joiner).unwrap()
    }

    #[test]
    fn greedy_search_follows_recognize_py() {
        let mut calls = vec![];
        let (tokens, logprobs) = fake(&[1, 0, 2, 2, 1], 1, &mut calls);
        // a token equal to the context's last one is blank in the fake: frame 3 emits nothing
        assert_eq!(tokens, [1, 2, 1]);
        // the decoder runs once at the start and once per emitted token, on the shifted context
        assert_eq!(calls, [vec![-1, 0], vec![0, 1], vec![1, 2], vec![2, 1]]);
        let expected = -(2.0 + 5f32.exp()).ln() + 5.0;
        assert!(logprobs.iter().all(|&l| (l - expected).abs() < 1e-6));
    }

    #[test]
    fn greedy_search_stops_each_frame_at_max_symbols() {
        let decoder = |context: &[i64]| Ok(vec![context.len() as f32]);
        let always_one = |_: usize, _: &[f32]| Ok(vec![0.0, 1.0]);
        let (tokens, _) = greedy_search(3, 0, &[0, 0], 2, decoder, always_one).unwrap();
        assert_eq!(tokens, [1; 6]);
    }

    #[test]
    fn tokens_join_as_recognize_py() {
        assert_eq!(join_tokens(["▁", "今日", "は", "▁hello", "▁", "\u{1f}"]), "今日は hello");
        assert_eq!(join_tokens([]), "");
    }
}
