//! The speech models VRCT runs with ONNX Runtime (vrct-onnx-asr): a transducer (Kanaria) or
//! SenseVoice of the catalog, selected as the local recognition model (WHISPER_WEIGHT_TYPE, the
//! "Whisper" engine). The app's policy around the models' own output: which candidate languages a
//! model takes, audio too short or too long for it, what counts as nothing heard, the text joined as
//! the app shows Whisper's.
use crate::asr::Languages;
use crate::weights::{CatalogModel, Family};
use anyhow::{Context, Result};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

/// As Whisper (vrct-whisper: cpu_threads=4)
pub const THREADS: usize = 4;
/// SenseVoice is good up to 44 s (measured), truncated at 83 s: longer audio goes in equal pieces
const SENSEVOICE_MAX_SAMPLES: usize = 40 * 16000;
/// Below this mean log-probability per token, what a model wrote is noise: on noise.wav, tone.wav
/// and silence.wav both families (float and quantized) score -0.91 or lower, on the 24 speech clips
/// -0.65 or higher (native/testdata/whisper/audio)
const NOISE_LOGPROB: f32 = -0.8;

type Shared = Arc<Mutex<vrct_onnx_asr::Model>>;
/// The models that are loaded now (file, thread count): the microphone's and the speaker's session
/// share one (a second Kanaria q8 is 330 MB), each run alone; a model is freed with its last session
static LOADED: Mutex<Vec<(PathBuf, usize, Weak<Mutex<vrct_onnx_asr::Model>>)>> = Mutex::new(Vec::new());

pub struct OnnxAsr {
    pub id: String,
    pub(crate) model: Shared,
    /// the catalog's languages (VRCT names)
    languages: Vec<String>,
    /// the shortest and longest audio (samples) one run takes; longer goes in pieces
    min: usize,
    max: usize,
}

/// What a model wrote that is no speech: nothing but punctuation, SenseVoice's "nospeech", or too
/// unsure on average (NOISE_LOGPROB)
fn nothing_heard(t: &vrct_onnx_asr::Transcript) -> bool {
    let mean = t.logprobs.iter().sum::<f32>() / t.logprobs.len().max(1) as f32;
    t.language.as_deref() == Some("nospeech") || !t.text.chars().any(char::is_alphanumeric) || mean < NOISE_LOGPROB
}

/// Han, kana, CJK punctuation and fullwidth forms: the scripts written without spaces
fn cjk(c: char) -> bool {
    matches!(c, '\u{3000}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}'
                | '\u{F900}'..='\u{FAFF}' | '\u{FF00}'..='\u{FFEF}' | '\u{20000}'..='\u{2FFFF}')
}

/// The text as the app shows Whisper's: no space between CJK characters, nor between one and a
/// digit (SenseVoice writes Japanese and Chinese words apart); other words (Latin, Hangul) kept apart
fn join_words(text: &str) -> String {
    let chars: Vec<char> = text.trim().chars().collect();
    let joined = |a: char, b: char| (cjk(a) || cjk(b)) && (cjk(a) || a.is_ascii_digit()) && (cjk(b) || b.is_ascii_digit());
    chars.iter().enumerate()
        .filter(|&(i, &c)| !(c == ' ' && i > 0 && chars.get(i + 1).is_some_and(|&n| joined(chars[i - 1], n))))
        .map(|(_, &c)| c).collect()
}

/// The code a model takes for a candidate language (Whisper's column of transcription_languages.json):
/// None unless its catalog entry lists the language and the model has the code (`codes`: the
/// model's; none for a transducer, which has no input for it)
fn fit(catalog: &[String], codes: &[&str], table: &Languages, language: &str, country: &str) -> Option<String> {
    let code = table.code(language, country, "Whisper")?;
    (catalog.iter().any(|l| l == language) && (codes.is_empty() || codes.contains(&code))).then(|| code.to_string())
}

/// `len` samples in the fewest equal pieces of at most `max`
fn pieces(len: usize, max: usize) -> impl Iterator<Item = Range<usize>> {
    let n = len.div_ceil(max).max(1);
    (0..n).map(move |i| i * len / n..(i + 1) * len / n)
}

impl OnnxAsr {
    /// The catalog's model `m` from its folder `dir`: the .onnx the entry lists (the transducer's
    /// encoder: the float or the quantized one, as it was added) with the files beside it
    pub fn load(m: &CatalogModel, dir: &Path, threads: usize) -> Result<Self> {
        // SenseVoice may be a transcribe.cpp .gguf instead (vrct_onnx_asr::gguf)
        let onnx = m.weights.files.iter().map(|f| f.path.as_str())
            .find(|p| if m.family == Family::SenseVoice { p.ends_with(".onnx") || p.ends_with(".gguf") }
                      else { p.ends_with(".onnx") && p.rsplit('/').next().is_some_and(|n| n.contains("encoder")) })
            .with_context(|| format!("{}: no .onnx in its catalog entry", m.id))?;
        let (folder, file) = onnx.rsplit_once('/').unwrap_or(("", onnx));
        let dir = folder.split('/').filter(|p| !p.is_empty()).fold(dir.to_path_buf(), |d, p| d.join(p));
        // held over the load: a session that starts meanwhile waits and takes this one
        let mut loaded = LOADED.lock().unwrap_or_else(|e| e.into_inner());
        loaded.retain(|(_, _, model)| model.strong_count() > 0);
        let shared = loaded.iter().find(|(path, n, _)| *path == dir.join(file) && *n == threads).and_then(|(_, _, model)| model.upgrade());
        let model = match shared {
            Some(model) => model,
            None => {
                let model = vrct_onnx_asr::Model::load(m.family.name(), &dir, file, threads).with_context(|| format!("{}: {}", m.id, dir.display()))?;
                let model = Arc::new(Mutex::new(model));
                loaded.push((dir.join(file), threads, Arc::downgrade(&model)));
                model
            }
        };
        drop(loaded);
        let (min, max) = match model.lock().unwrap_or_else(|e| e.into_inner()).samples() {
            Some(range) => (*range.start(), *range.end()),
            None => (0, SENSEVOICE_MAX_SAMPLES),
        };
        Ok(Self { id: m.id.clone(), model, languages: m.speech_languages.clone(), min, max })
    }

    /// The code the model takes for a candidate language (fit), None when it does not take it
    pub fn code(&self, table: &Languages, language: &str, country: &str) -> Option<String> {
        fit(&self.languages, &self.model.lock().unwrap_or_else(|e| e.into_inner()).languages(), table, language, country)
    }

    /// One utterance (16 kHz mono): its text ("" when nothing was heard) and the language the
    /// model reported (SenseVoice; the first piece's). `language`: a code to force, None to detect.
    pub fn transcribe(&mut self, audio: &[f32], language: Option<&str>) -> Result<(String, Option<String>)> {
        if audio.len() < self.min {
            crate::ipc::log(format!("[ASR][{}] {:.2} s is too short for the model (at least {:.2} s): nothing heard",
                                    self.id, audio.len() as f64 / 16000.0, self.min as f64 / 16000.0));
            return Ok((String::new(), None));
        }
        let mut texts = vec![];
        let mut heard = None;
        let mut count = 0;
        for piece in pieces(audio.len(), self.max) {
            count += 1;
            // inverse text normalisation: punctuation and digits, as Whisper writes
            let t = self.model.lock().unwrap_or_else(|e| e.into_inner()).transcribe(&audio[piece], language, true)?;
            heard = heard.or(t.language.clone().filter(|l| l != "nospeech"));
            if !nothing_heard(&t) {
                texts.push(t.text);
            }
        }
        if count > 1 {
            crate::ipc::log(format!("[ASR][{}] {:.1} s is longer than the model takes at once ({:.0} s): split in {count} pieces",
                                    self.id, audio.len() as f64 / 16000.0, self.max as f64 / 16000.0));
        }
        Ok((join_words(&texts.join(" ")), heard))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transcript(text: &str, language: Option<&str>, logprobs: &[f32]) -> vrct_onnx_asr::Transcript {
        vrct_onnx_asr::Transcript { text: text.into(), language: language.map(String::from), tokens: vec![], logprobs: logprobs.to_vec() }
    }

    /// The outputs of native/testdata/whisper/audio's noise, silence, tone and short clips are
    /// nothing heard; the speech clips' least sure one is not
    #[test]
    fn noise_and_punctuation_are_nothing_heard() {
        for (text, language, logprobs) in [
            ("그.", Some("ko"), &[-0.157, -1.661][..]), // SenseVoice int8, noise
            ("I.", Some("en"), &[-0.42, -2.789]),        // tone
            ("こ。", Some("ja"), &[-0.417, -2.744]),     // noise, Japanese forced
            ("。", Some("ja"), &[-0.316]),               // silence, Japanese forced
            ("？", Some("ja"), &[-0.175]),               // short
            ("え", None, &[-1.761]),                     // Kanaria, noise
            ("", None, &[]),                             // Kanaria, silence
            ("はい", Some("nospeech"), &[-0.1]),
        ] {
            assert!(nothing_heard(&transcript(text, language, logprobs)), "{text}");
        }
        // Kanaria on English speech (the least sure speech clip, en02) and SenseVoice's ja05
        assert!(!nothing_heard(&transcript("ウェクトイントですユニセン。", None, &[-0.646; 14])));
        assert!(!nothing_heard(&transcript("それ、本当に面白いね笑ら。", Some("ja"), &[-0.239; 17])));
    }

    #[test]
    fn a_model_takes_the_candidate_languages_its_entry_lists_and_it_knows() {
        let table = Languages::new(crate::weights::transcription_languages().clone());
        let names = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // Kanaria: Japanese only, whatever the region table says
        let kanaria = names(&["Japanese"]);
        assert_eq!(fit(&kanaria, &[], &table, "Japanese", "Japan").as_deref(), Some("ja"));
        assert_eq!(fit(&kanaria, &[], &table, "English", "United States"), None);
        // SenseVoice: the region decides the code (Cantonese is Chinese Traditional of Hong Kong)
        let codes = ["zh", "en", "yue", "ja", "ko"];
        let sensevoice = names(&["Japanese", "English", "Chinese Traditional", "French"]);
        assert_eq!(fit(&sensevoice, &codes, &table, "Chinese Traditional", "Hong Kong").as_deref(), Some("yue"));
        assert_eq!(fit(&sensevoice, &codes, &table, "Chinese Traditional", "Taiwan").as_deref(), Some("zh"));
        assert_eq!(fit(&sensevoice, &codes, &table, "English", "United Kingdom").as_deref(), Some("en"));
        // not in the entry, or listed there but unknown to the model
        assert_eq!(fit(&sensevoice, &codes, &table, "Korean", "South Korea"), None);
        assert_eq!(fit(&sensevoice, &codes, &table, "French", "France"), None);
        // a region the table does not have
        assert_eq!(fit(&kanaria, &[], &table, "Japanese", "Atlantis"), None);
    }

    #[test]
    fn japanese_words_are_joined_and_latin_ones_kept_apart() {
        assert_eq!(join_words("こんにちは、今日はとてもいい 天気 ですね。"), "こんにちは、今日はとてもいい天気ですね。");
        assert_eq!(join_words(" 明日 の 夜 9 時 に "), "明日の夜9時に");
        assert_eq!(join_words("I've been playing VR chat for about two years now."), "I've been playing VR chat for about two years now.");
        assert_eq!(join_words("VRChat で 遊ぶ 2 人"), "VRChat で遊ぶ2人");
        assert_eq!(join_words("안녕하세요 반갑습니다"), "안녕하세요 반갑습니다");
        assert_eq!(join_words("at 3 pm"), "at 3 pm");
    }

    #[test]
    fn long_audio_goes_in_equal_pieces_within_the_limit() {
        let all = |len, max| pieces(len, max).map(|r| (r.start, r.end)).collect::<Vec<_>>();
        assert_eq!(all(10, 10), [(0, 10)]);
        assert_eq!(all(11, 10), [(0, 5), (5, 11)]);
        assert_eq!(all(0, 10), [(0, 0)]);
        // 83 s of SenseVoice: 3 pieces of 27.7 s
        let split = all(83 * 16000, SENSEVOICE_MAX_SAMPLES);
        assert_eq!(split.len(), 3);
        assert!(split.iter().all(|(a, b)| b - a <= SENSEVOICE_MAX_SAMPLES) && split.last().unwrap().1 == 83 * 16000);
    }
}
