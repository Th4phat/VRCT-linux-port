//! Speech recognition of one utterance with ONNX models on onnxruntime (the dynamically loaded
//! library vrct-ocr's init_ort opens), two model families, each as its own reference runs it:
//! - `transducer`: RNN-T (Kanaria v1.0's layout and its examples/v1_0/python/recognize.py),
//!   transducer.rs;
//! - `sensevoice`: SenseVoiceSmall as sherpa-onnx 2.0.4 exports and runs it, sensevoice.rs; or as a
//!   transcribe.cpp GGUF, gguf.rs.
//!
//! Audio: mono 16 kHz float samples in -1..1 (int16 / 32768).
pub mod fbank;
pub mod gguf;
pub mod sensevoice;
pub mod transducer;

use anyhow::{anyhow, bail, Context, Result};
use ort::session::{Session, SessionOutputs};
use ort::value::DynValue;
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Transcript {
    pub text: String,
    /// the language the model reported (sensevoice: its language tag without <| |>, e.g. "ja" or
    /// "nospeech"); None for models that report none
    pub language: Option<String>,
    /// the emitted token ids, tags excluded
    pub tokens: Vec<i64>,
    /// per emitted token: its log-softmax over the logits of the step it won
    pub logprobs: Vec<f32>,
}

pub enum Model {
    Transducer(transducer::Transducer),
    SenseVoice(sensevoice::SenseVoice),
    Gguf(gguf::Gguf),
}

impl Model {
    /// `family`: "transducer" or "sensevoice". `file`: the transducer's encoder or the SenseVoice
    /// model, a file in `dir` (each family's rest has fixed names). `threads`: intra-op threads of
    /// the large graph.
    pub fn load(family: &str, dir: &Path, file: &str, threads: usize) -> Result<Self> {
        Ok(match family {
            "transducer" => Model::Transducer(transducer::Transducer::new(dir, file, threads)?),
            "sensevoice" if file.ends_with(".gguf") => Model::Gguf(gguf::Gguf::new(dir, file, threads)?),
            "sensevoice" => Model::SenseVoice(sensevoice::SenseVoice::new(dir, file, threads)?),
            _ => bail!("unknown model family {family}"),
        })
    }

    /// The audio lengths (samples) `transcribe` takes: the transducer's recognize.py range; None for
    /// SenseVoice, which takes any (its output degrades past about 45 s)
    pub fn samples(&self) -> Option<std::ops::RangeInclusive<usize>> {
        match self {
            Model::Transducer(m) => Some(m.samples()),
            Model::SenseVoice(_) => None,
            Model::Gguf(m) => m.max_samples().map(|max| 1..=max),
        }
    }

    /// The language codes `transcribe` takes besides "auto" (sensevoice: zh en yue ja ko); none for
    /// the transducer, which has one language and no input for it
    pub fn languages(&self) -> Vec<&str> {
        match self {
            Model::Transducer(_) => vec![],
            Model::SenseVoice(m) => m.languages(),
            Model::Gguf(m) => m.languages(),
        }
    }

    /// `language`: None or "auto" to detect, else one of the model's codes (sensevoice: zh en yue ja
    /// ko). `use_itn`: sensevoice's inverse text normalisation (punctuation, digits). The
    /// transducer has one language and neither input, and ignores both.
    pub fn transcribe(&mut self, audio: &[f32], language: Option<&str>, use_itn: bool) -> Result<Transcript> {
        match self {
            Model::Transducer(m) => m.transcribe(audio),
            Model::SenseVoice(m) => m.transcribe(audio, language.unwrap_or("auto"), use_itn),
            Model::Gguf(m) => m.transcribe(audio, language, use_itn),
        }
    }
}

/// A CPU session with `threads` intra-op threads (inter-op 1, as VRCT opens sessions). Without
/// onnxruntime's arena and memory pattern: they keep the largest run's buffers for good (Kanaria q8
/// after one 30 s utterance: 558 MB against 365 MB), for the same text and CPU time.
fn session(path: &Path, threads: usize) -> Result<Session> {
    vrct_ocr::init_ort().map_err(|e| anyhow!(e))?;
    fn open(path: &Path, threads: usize) -> ort::Result<Session> {
        Session::builder()?
            .with_intra_threads(threads)?
            .with_inter_threads(1)?
            .with_execution_providers([ort::ep::CPU::default().with_arena_allocator(false).build()])?
            .with_memory_pattern(false)?
            .commit_from_file(path)
    }
    open(path, threads).with_context(|| path.display().to_string())
}

fn output<'a>(out: &'a SessionOutputs, name: &str) -> Result<&'a DynValue> {
    out.get(name).with_context(|| format!("no output {name}"))
}

/// tokens.txt: "<token> <id>" per line (split at the last space), ids 0..vocab_size each once
fn read_tokens(path: &Path, vocab_size: usize) -> Result<Vec<String>> {
    parse_tokens(&std::fs::read_to_string(path).with_context(|| path.display().to_string())?, vocab_size)
}

fn parse_tokens(text: &str, vocab_size: usize) -> Result<Vec<String>> {
    let mut tokens = vec![None; vocab_size];
    for line in text.lines() {
        let (token, id) = line.rsplit_once(' ').with_context(|| format!("tokens.txt: bad line {line:?}"))?;
        let id: usize = id.parse().with_context(|| format!("tokens.txt: bad line {line:?}"))?;
        let slot = tokens.get_mut(id).with_context(|| format!("tokens.txt: id {id} >= vocab_size {vocab_size}"))?;
        anyhow::ensure!(slot.replace(token.to_string()).is_none(), "tokens.txt: id {id} twice");
    }
    tokens.into_iter().enumerate().map(|(id, t)| t.with_context(|| format!("tokens.txt: no id {id}"))).collect()
}

/// The first of equal maxima (numpy's argmax, std::max_element)
fn argmax(logits: &[f32]) -> usize {
    let mut best = 0;
    for (i, &v) in logits.iter().enumerate() {
        if v > logits[best] {
            best = i;
        }
    }
    best
}

/// log_softmax(logits)[best], for `best` the largest (argmax): an exp per token of the vocabulary,
/// so only for a token that is kept
fn logprob(logits: &[f32], best: usize) -> f32 {
    let max = logits[best];
    let sum: f32 = logits.iter().map(|&v| (v - max).exp()).sum();
    -sum.ln()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argmax_takes_the_first_maximum() {
        let logits = [0.0, 2.0, 2.0, 1.0];
        let i = argmax(&logits);
        let logprob = logprob(&logits, i);
        assert_eq!(i, 1);
        let expected = 2.0 - (1f32 + 2.0 * 2f32.exp() + 1f32.exp()).ln();
        assert!((logprob - expected).abs() < 1e-6, "{logprob} != {expected}");
    }

    #[test]
    fn tokens_txt_needs_every_id_once() {
        let read = parse_tokens;
        assert_eq!(read("<blk> 0\na b 2\n▁ 1\n", 3).unwrap(), ["<blk>", "▁", "a b"]);
        assert!(read("<blk> 0\nx 0\n", 2).is_err());
        assert!(read("<blk> 0\n", 2).is_err());
        assert!(read("<blk> 0\nx 2\n", 2).is_err());
    }
}
