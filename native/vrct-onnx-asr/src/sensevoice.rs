//! SenseVoiceSmall (FunAudioLLM, iic/SenseVoiceSmall) as sherpa-onnx 2.0.4 runs its own export
//! (huggingface.co/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17, export-onnx.py):
//! OfflineRecognizer.from_sense_voice and one stream, greedy CTC
//! (offline-recognizer-sense-voice-impl.h, offline-ctc-greedy-search-decoder.cc).
//!
//! Features: knf fbank with sherpa's settings for this model (hamming window, snip_edges, 20 Hz to
//! Nyquist, 80 bins, samples * 32768 when the metadata's normalize_samples is 0), low frame rate
//! stacking (lfr.cc) and CMVN, both from the model's metadata. The model prepends four query frames
//! (language, event, emotion, text normalisation), so its first four tokens are those tags; the
//! language tag is returned, the others are dropped.
//!
//! A model folder holds the model (the caller picks one: model.onnx or model.int8.onnx) and
//! tokens.txt.
use crate::fbank::{Fbank, FbankOptions, Window};
use crate::{argmax_logprob, read_tokens, session, Transcript};
use anyhow::{bail, ensure, Context, Result};
use ort::session::Session;
use ort::value::Tensor;
use std::path::Path;

/// the query frames the export prepends (language, event and emotion, text normalisation)
const QUERY_FRAMES: usize = 4;

pub struct SenseVoice {
    session: Session,
    fbank: Fbank,
    tokens: Vec<String>,
    /// lfr_window_size, lfr_window_shift
    lfr: (usize, usize),
    neg_mean: Vec<f32>,
    inv_stddev: Vec<f32>,
    /// normalize_samples 0: knf gets samples * 32768
    scale: f32,
    /// the metadata's lang_<code> ids
    languages: Vec<(String, i32)>,
    with_itn: i32,
    without_itn: i32,
    blank_id: usize,
}

/// sherpa's InitFeatConfig on FeatureExtractorConfig's defaults
fn fbank_options() -> FbankOptions {
    FbankOptions {
        sample_rate: 16000.0,
        num_bins: 80,
        frame_length_ms: 25.0,
        frame_shift_ms: 10.0,
        window: Window::Hamming,
        snip_edges: true,
        preemph: 0.97,
        low_freq: 20.0,
        high_freq: 0.0,
    }
}

/// ApplyLfr: `size` frames around every `shift`-th one, the first and last frames repeated at the
/// edges; [ceil(frames / shift)][size * dim]
fn lfr(features: &[f32], dim: usize, size: usize, shift: usize) -> Vec<f32> {
    let frames = features.len() / dim;
    if frames == 0 {
        return vec![];
    }
    let left = (size - 1) / 2;
    let mut out = Vec::with_capacity((1 + (frames - 1) / shift) * size * dim);
    for i in 0..1 + (frames - 1) / shift {
        for j in 0..size {
            let frame = (i * shift + j).saturating_sub(left).min(frames - 1);
            out.extend_from_slice(&features[frame * dim..(frame + 1) * dim]);
        }
    }
    out
}

/// <|ja|>, <|EMO_UNKNOWN|>, <|Speech|>, <|withitn|>, ...
fn is_tag(token: &str) -> bool {
    token.len() > 4 && token.starts_with("<|") && token.ends_with("|>")
}

/// SymbolTable::operator[]: a leading ▁ becomes a space
fn symbol(token: &str) -> String {
    token.strip_prefix('▁').map_or_else(|| token.to_string(), |rest| format!(" {rest}"))
}

impl SenseVoice {
    /// The model `file` in `dir` on `threads` intra-op threads.
    pub fn new(dir: &Path, file: &str, threads: usize) -> Result<Self> {
        let session = session(&dir.join(file), threads)?;
        let metadata = session.metadata()?;
        // a missing key reads as empty, as in sherpa's LookupCustomModelMetaData
        let get = |key: &str| metadata.custom(key).filter(|v| !v.is_empty());
        let meta = |key: &str| get(key).with_context(|| format!("{file}: no {key} in the metadata"));
        let int = |key: &str| -> Result<i32> { meta(key)?.parse().with_context(|| format!("{file}: metadata {key}")) };
        let floats = |key: &str| -> Result<Vec<f32>> {
            meta(key)?.split(',').map(|v| v.parse().with_context(|| format!("{file}: metadata {key}"))).collect()
        };
        ensure!(meta("model_type")? == "sense_voice_ctc", "{file}: model_type {} is not sense_voice_ctc", meta("model_type")?);
        let lfr = (usize::try_from(int("lfr_window_size")?)?, usize::try_from(int("lfr_window_shift")?)?);
        ensure!(lfr.0 > 0 && lfr.1 > 0, "{file}: bad lfr_window_size / lfr_window_shift");
        let (neg_mean, inv_stddev) = (floats("neg_mean")?, floats("inv_stddev")?);
        let fbank = Fbank::new(&fbank_options())?;
        ensure!(neg_mean.len() == fbank.num_bins * lfr.0 && inv_stddev.len() == neg_mean.len(), "{file}: CMVN of the wrong size");
        let languages = metadata.custom_keys()?.into_iter()
            .filter_map(|k| k.strip_prefix("lang_").map(String::from))
            .map(|code| Ok((code.clone(), int(&format!("lang_{code}"))?)))
            .collect::<Result<_>>()?;
        let tokens = read_tokens(&dir.join("tokens.txt"), usize::try_from(int("vocab_size")?)?)?;
        let scale = if int("normalize_samples")? == 0 { 32768.0 } else { 1.0 };
        let (with_itn, without_itn) = (int("with_itn")?, int("without_itn")?);
        let blank_id = get("blank_id").map_or(Ok(0), |v| v.parse()).context("metadata blank_id")?;
        drop(metadata);
        Ok(Self { session, fbank, tokens, lfr, neg_mean, inv_stddev, scale, languages, with_itn, without_itn, blank_id })
    }

    /// The language codes of the metadata (lang_<code>) but "auto" and "nospeech"
    pub fn languages(&self) -> Vec<&str> {
        self.languages.iter().map(|(code, _)| code.as_str()).filter(|c| !matches!(*c, "auto" | "nospeech")).collect()
    }

    /// One utterance. `language`: "auto" or a code with a lang_<code> id in the metadata (zh en yue
    /// ja ko; sherpa uses 0, auto, for unknown codes, this errors). `use_itn`: punctuation and
    /// digits (with_itn) or not (without_itn).
    pub fn transcribe(&mut self, audio: &[f32], language: &str, use_itn: bool) -> Result<Transcript> {
        let Some(&(_, language_id)) = self.languages.iter().find(|(code, _)| code == language) else {
            bail!("SenseVoice: unknown language {language}");
        };
        let scaled: Vec<f32> = audio.iter().map(|&s| s * self.scale).collect();
        let dim = self.fbank.num_bins * self.lfr.0;
        let mut x = lfr(&self.fbank.compute(&scaled), self.fbank.num_bins, self.lfr.0, self.lfr.1);
        // ApplyCMVN
        for row in x.chunks_mut(dim) {
            for ((v, m), s) in row.iter_mut().zip(&self.neg_mean).zip(&self.inv_stddev) {
                *v = (*v + m) * s;
            }
        }
        let frames = x.len() / dim;
        let text_norm = if use_itn { self.with_itn } else { self.without_itn };
        let out = self.session.run(ort::inputs![
            Tensor::from_array(([1usize, frames, dim], x))?,
            Tensor::from_array(([1usize], vec![frames as i32]))?,
            Tensor::from_array(([1usize], vec![language_id]))?,
            Tensor::from_array(([1usize], vec![text_norm]))?,
        ])?;
        let (shape, logits) = out[0].try_extract_tensor::<f32>()?;
        let vocab = shape[2] as usize;
        // the decoder reads num_frames + 4 frames
        ensure!(logits.len() >= (frames + QUERY_FRAMES) * vocab, "logits for {} frames, not {}", logits.len() / vocab, frames + QUERY_FRAMES);
        let (ids, logprobs) = ctc_greedy(&logits[..(frames + QUERY_FRAMES) * vocab], vocab, self.blank_id);
        drop(out);
        let piece = |&id: &i64| self.tokens.get(id as usize).map(String::as_str).with_context(|| format!("token {id} not in tokens.txt"));
        // ConvertSenseVoiceResult: tokens 0..3 are the tags, the language first
        let language = match ids.len() >= 3 {
            true => Some(piece(&ids[0])?.trim_start_matches("<|").trim_end_matches("|>").to_string()),
            false => None,
        };
        // past the four tags, sherpa keeps whatever follows; tags there too (e.g. <|Speech|> when
        // the model emits fewer than four) are dropped here
        let (mut tokens, mut kept) = (vec![], vec![]);
        for (id, logprob) in ids.iter().zip(&logprobs).skip(QUERY_FRAMES) {
            if !is_tag(piece(id)?) {
                tokens.push(*id);
                kept.push(*logprob);
            }
        }
        let text = tokens.iter().map(|id| piece(id).map(symbol)).collect::<Result<String>>()?;
        Ok(Transcript { text, language, tokens, logprobs: kept })
    }
}

/// OfflineCtcGreedySearchDecoder: the argmax of every frame, repeats and blanks dropped
fn ctc_greedy(logits: &[f32], vocab: usize, blank: usize) -> (Vec<i64>, Vec<f32>) {
    let (mut ids, mut logprobs) = (vec![], vec![]);
    let mut prev = None;
    for frame in logits.chunks(vocab) {
        let (y, logprob) = argmax_logprob(frame);
        if y != blank && Some(y) != prev {
            ids.push(y as i64);
            logprobs.push(logprob);
        }
        prev = Some(y);
    }
    (ids, logprobs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lfr_repeats_the_edge_frames() {
        // 5 frames of dim 1, window 3, shift 2: frames 0,1,2 centred at 0, 2, 4
        let f = [10.0, 11.0, 12.0, 13.0, 14.0];
        assert_eq!(lfr(&f, 1, 3, 2), [10.0, 10.0, 11.0, 11.0, 12.0, 13.0, 13.0, 14.0, 14.0]);
        // window 7, shift 6 (SenseVoice): 7 frames give 2 outputs
        let f: Vec<f32> = (0..7).map(|v| v as f32).collect();
        assert_eq!(lfr(&f, 1, 7, 6), [0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 3.0, 4.0, 5.0, 6.0, 6.0, 6.0, 6.0]);
        assert!(lfr(&[], 1, 7, 6).is_empty());
    }

    #[test]
    fn ctc_greedy_drops_blanks_and_repeats() {
        let one_hot = |ids: &[usize]| ids.iter().flat_map(|&i| (0..3).map(move |k| if k == i { 1.0 } else { 0.0 })).collect::<Vec<f32>>();
        let (ids, logprobs) = ctc_greedy(&one_hot(&[1, 1, 0, 1, 2, 2, 0, 0, 2]), 3, 0);
        assert_eq!(ids, [1, 1, 2, 2]);
        assert_eq!(logprobs.len(), 4);
    }

    #[test]
    fn a_leading_word_mark_becomes_a_space() {
        assert_eq!(symbol("▁hello"), " hello");
        assert_eq!(symbol("▁"), " ");
        assert_eq!(symbol("今日"), "今日");
        assert_eq!(symbol("a▁b"), "a▁b");
        assert!(is_tag("<|Speech|>") && !is_tag("<unk>") && !is_tag("<||>"));
    }
}
