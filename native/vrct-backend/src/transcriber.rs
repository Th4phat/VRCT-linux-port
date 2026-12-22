//! The transcriber (transcription_transcriber.py + transcription_providers.py): phrases from the
//! recorder are gathered until a phrase is complete, then sent to the engine (Google, Whisper or an
//! ONNX model on this PC, a Whisper API, Deepgram) once per candidate language, the most confident kept.
use crate::asr::{self, ApiError, AsrError, Deepgram, Languages, WhisperApi};
use crate::net::Http;
use crate::onnx_asr::OnnxAsr;
use crate::recorder::{Failure, Recorder};
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use vrct_audio::audioop;
use vrct_whisper::{TranscribeOptions, WhisperModel};

const MAX_PHRASE_DURATION_SECONDS: f64 = 15.0;
/// Phrases skipped in a row for a transient failure before the session stops as for any other
const MAX_TRANSIENT_FAILURES: u32 = 5;

// one per recorder: the size of the larger variant does not matter
#[allow(clippy::large_enum_variant)]
pub enum Engine {
    Google,
    Whisper(WhisperModel),
    /// a transducer or SenseVoice model of the catalog (onnx_asr.rs)
    Onnx(OnnxAsr),
    Api(WhisperApi),
    Deepgram(Deepgram),
}

impl Engine {
    fn name(&self) -> &str {
        match self {
            Engine::Google => "Google",
            Engine::Whisper(_) => "Whisper",
            Engine::Onnx(asr) => &asr.id,
            Engine::Api(api) => &api.engine_name,
            Engine::Deepgram(_) => "Deepgram",
        }
    }
}

/// Speech in a language that goes to a speech.cpp model (app/speech.rs) instead of the selected engine,
/// while its server is ready
pub trait SpeechRoute: Send {
    /// The API of the server of the model for `language`, None when the selected engine takes the utterance
    fn api(&self, language: &str) -> Option<WhisperApi>;
    /// What came of a request to `api`: None when it worked
    fn done(&self, api: &WhisperApi, failure: Option<&ApiError>);
}

/// A transcript: the text, the candidate language it was heard in, how long the engine took
#[derive(Clone, Debug)]
pub struct Transcript {
    pub text: String,
    pub language: Option<String>,
    pub confidence: f64,
    pub asr_ms: u128,
}

pub struct Transcriber {
    pub label: &'static str,
    speaker: bool,
    phrase_timeout: f64,
    max_phrases: usize,
    vad: bool,
    engine: Engine,
    /// set by the app: one-language utterances may go to speech.cpp
    pub speech: Option<Box<dyn SpeechRoute>>,
    /// the last transcribe_one was answered by speech.cpp: its engine name, "speech.cpp:<model id>" (told in the [ASR-stats] line)
    via_speech: Option<String>,
    http: Http,
    sample_rate: u32,
    channels: u16,
    last_sample: Vec<u8>,
    last_spoken: Option<Instant>,
    phrase_started: Option<Instant>,
    transcripts: VecDeque<Transcript>,
    pub last_recognition_error: bool,
    attempts: u64,
    successes: u64,
    transient_failures: u32,
    /// The phrase (its `phrase_started`) the last transient failure was counted for: the sends of
    /// one phrase as it grows count once
    failed_phrase: Option<Instant>,
    /// What Whisper heard for an earlier candidate language of the utterance being sent: (initial
    /// prompt, text, language probability, detected language). Whisper detects the language itself,
    /// so the next candidate would run the same model on the same audio for the same answer.
    whisper_heard: Option<(Option<String>, String, f64, String)>,
    /// What an ONNX model heard for an earlier candidate language of the utterance: (text, the
    /// language it reported), as whisper_heard
    onnx_heard: Option<(String, Option<String>)>,
}

/// What a candidate language gave: (text, confidence, no need to try the others)
type Heard = (String, f64, bool);

/// TRANSCRIPTION_HINT_WORDS as Whisper's initial prompt, joined the way the language writes lists
fn whisper_initial_prompt(words: &[&str], language: &str) -> Option<String> {
    let separator = if matches!(language, "ja" | "zh" | "yue") { "、" } else { ", " };
    let words: Vec<&str> = words.iter().map(|w| w.trim()).filter(|w| !w.is_empty()).collect();
    (!words.is_empty()).then(|| words.join(separator))
}

impl Transcriber {
    #[allow(clippy::too_many_arguments)]
    pub fn new(label: &'static str, speaker: bool, recorder: &Recorder, phrase_timeout: f64, max_phrases: usize, vad: bool,
               engine: Engine, http: Http) -> Self {
        Self {
            label,
            speaker,
            phrase_timeout,
            max_phrases,
            vad,
            engine,
            speech: None,
            via_speech: None,
            whisper_heard: None,
            onnx_heard: None,
            http,
            sample_rate: recorder.sample_rate,
            channels: recorder.channels,
            last_sample: vec![],
            last_spoken: None,
            phrase_started: None,
            transcripts: VecDeque::new(),
            last_recognition_error: false,
            attempts: 0,
            successes: 0,
            transient_failures: 0,
            failed_phrase: None,
        }
    }

    /// _bufferedSeconds
    fn buffered_seconds(&self) -> f64 {
        let per_second = self.sample_rate as f64 * 2.0 * self.channels as f64;
        if per_second == 0.0 { 0.0 } else { self.last_sample.len() as f64 / per_second }
    }

    /// The gathered audio as 16-bit mono at the recording's rate (processMicData / processSpeakerData)
    fn mono(&self) -> Result<Vec<u8>, String> {
        let raw = &self.last_sample;
        let channels = self.channels as usize;
        if !self.speaker || channels == 1 {
            return Ok(raw.clone());
        }
        if !raw.len().is_multiple_of(2 * channels) {
            return Err("invalid speaker PCM frame".into());
        }
        if channels == 2 {
            Ok(audioop::tomono(raw, 2))
        } else {
            vrct_audio::speaker_downmix_pcm16(raw, channels).map_err(String::from)
        }
    }

    /// One candidate language
    #[allow(clippy::too_many_arguments)]
    fn transcribe_one(&mut self, languages: &Languages, pcm: &[u8], language: &str, country: &str, avg_logprob: f64,
                      no_speech_prob: f64, no_repeat_ngram_size: usize, hint_words: &[&str], force: bool) -> Result<Heard, AsrError> {
        let at_16k = || audioop::convert(pcm, self.sample_rate, 2, 16000, 2).map_err(String::from);
        let code = |engine: &str| languages.code(language, country, engine).map(String::from)
            .ok_or_else(|| format!("KeyError: {language}/{country}/{engine}"));
        // one candidate language (`force`: the only one) that has a speech.cpp model: that when it is ready.
        // A failed request is not lost: the selected engine takes the utterance below
        self.via_speech = None;
        if force && !pcm.is_empty() {
            if let Some(api) = self.speech.as_ref().and_then(|s| s.api(language)) {
                let wav = audioop::wav(&at_16k()?, 16000, 2);
                match api.transcribe(languages, &wav, language, country, avg_logprob, no_speech_prob, false) {
                    Ok(heard) => {
                        self.via_speech = Some(api.engine_name.clone());
                        self.speech.iter().for_each(|s| s.done(&api, None));
                        return Ok(heard);
                    }
                    Err(e) => {
                        crate::logs::error("transcribe (speech.cpp)", &e);
                        self.speech.iter().for_each(|s| s.done(&api, Some(&e)));
                    }
                }
            }
        }
        match &mut self.engine {
            Engine::Google => {
                if pcm.is_empty() {
                    return Ok((String::new(), 0.0, false));
                }
                let code = code("Google")?;
                let rate = self.sample_rate.max(8000);
                let raw = audioop::convert(pcm, self.sample_rate, 2, rate, 2).map_err(String::from)?;
                let flac = vrct_audio::encode_flac(&raw, rate).map_err(|_| "Google recognition request failed".to_string())?;
                let (text, confidence) = asr::google_recognize(&self.http, &flac, rate, &code)?;
                Ok((text, confidence, false))
            }
            Engine::Whisper(model) => {
                let audio: Vec<f32> = at_16k()?.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
                let wanted = code("Whisper")?;
                let initial_prompt = whisper_initial_prompt(hint_words, &wanted);
                if let Some((_, text, probability, detected)) = self.whisper_heard.as_ref().filter(|h| !force && h.0 == initial_prompt) {
                    return Ok((text.clone(), *probability, wanted == *detected));
                }
                let options = TranscribeOptions {
                    language: force.then(|| wanted.clone()),
                    initial_prompt: initial_prompt.clone(),
                    log_prob_threshold: Some(avg_logprob),
                    no_speech_threshold: Some(no_speech_prob),
                    without_timestamps: true,
                    no_repeat_ngram_size,
                    ..Default::default()
                };
                let (segments, info) = model.transcribe(&audio, &options).map_err(|e| format!("{e:#}"))?;
                let text: String = segments.iter()
                    .filter(|s| !(s.avg_logprob < avg_logprob || f64::from(s.no_speech_prob) > no_speech_prob))
                    .map(|s| s.text.as_str()).collect();
                let definitive = force || wanted == info.language;
                if !force {
                    self.whisper_heard = Some((initial_prompt, text.clone(), f64::from(info.language_probability), info.language));
                }
                Ok((text, f64::from(info.language_probability), definitive))
            }
            Engine::Onnx(asr) => {
                // a language the model does not know: nothing from it (told once none is known, finalize_and_transcribe)
                let Some(wanted) = asr.code(languages, language, country) else { return Ok((String::new(), 0.0, false)) };
                // several candidates: the model detects the language once for all (a transducer has one)
                if self.onnx_heard.is_none() || force {
                    let audio: Vec<f32> = at_16k()?.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
                    self.onnx_heard = Some(asr.transcribe(&audio, force.then_some(wanted.as_str())).map_err(|e| format!("{e:#}"))?);
                }
                let (text, heard) = self.onnx_heard.clone().unwrap_or_default();
                // the text is this candidate's when the model heard its language (or reports none)
                Ok(match force || heard.as_ref().is_none_or(|h| *h == wanted) {
                    true => (text, 1.0, true),
                    false => (String::new(), 0.0, false),
                })
            }
            Engine::Api(api) => {
                let wav = audioop::wav(&at_16k()?, 16000, 2);
                api.transcribe(languages, &wav, language, country, avg_logprob, no_speech_prob, force).map_err(api_error)
            }
            Engine::Deepgram(dg) => {
                let wav = audioop::wav(&at_16k()?, 16000, 2);
                dg.transcribe(languages, &wav, language, country, force).map_err(api_error)
            }
        }
    }

    /// _finalizeAndTranscribe: Err is the ASR failure that stops the session (an engine failed and
    /// nothing was heard). A send that failed only for transient reasons is skipped instead,
    /// until MAX_TRANSIENT_FAILURES phrases in a row had one.
    #[allow(clippy::too_many_arguments)]
    fn finalize_and_transcribe(&mut self, languages: &Languages, candidates: &[(String, String)], avg_logprob: f64,
                               no_speech_prob: f64, no_repeat_ngram_size: usize, hint_words: &[&str],
                               log: &dyn Fn(String)) -> Result<bool, Failure> {
        if !matches!(self.engine, Engine::Whisper(_)) {
            self.last_recognition_error = false;
        }
        let mut best = Transcript { text: String::new(), language: None, confidence: 0.0, asr_ms: 0 };
        let mut provider_error: Option<String> = None;
        let mut fatal = false;
        let started = Instant::now();
        let mut calls: Vec<String> = vec![];
        match self.mono() {
            Err(e) => {
                provider_error = Some(e);
                fatal = true;
            }
            Ok(pcm) => {
                let force = candidates.len() == 1;
                self.whisper_heard = None;
                self.onnx_heard = None;
                for (language, country) in candidates {
                    let t = Instant::now();
                    match self.transcribe_one(languages, &pcm, language, country, avg_logprob, no_speech_prob, no_repeat_ngram_size, hint_words, force) {
                        Err(e) => {
                            let e = match e {
                                AsrError::Transient(e) => e,
                                AsrError::Fatal(e) => {
                                    fatal = true;
                                    e
                                }
                            };
                            self.last_recognition_error = true;
                            crate::logs::error(&format!("transcribe ({})", self.engine.name()), &e);
                            provider_error.get_or_insert(e);
                            calls.push(format!("{language}=error"));
                        }
                        Ok((text, confidence, definitive)) => {
                            let ms = t.elapsed().as_millis();
                            let via = self.via_speech.as_ref().map(|n| format!("@{n}")).unwrap_or_default();
                            calls.push(if text.is_empty() { format!("{language}=nomatch({ms}ms){via}") } else { format!("{language}={ms}ms{via}") });
                            if confidence > best.confidence {
                                best = Transcript { text, language: Some(language.clone()), confidence, asr_ms: 0 };
                            }
                            if definitive {
                                break;
                            }
                        }
                    }
                }
            }
        }
        let asr_ms = started.elapsed().as_millis();
        let succeeded = !best.text.is_empty();
        // an ONNX model that knows none of the candidate languages: one clear stop, never text in another language
        if let Engine::Onnx(asr) = &self.engine {
            let known = candidates.iter().any(|(l, c)| asr.code(languages, l, c).is_some());
            if !known && !succeeded && provider_error.is_none() && self.via_speech.is_none() {
                let names: Vec<&str> = candidates.iter().map(|(l, _)| l.as_str()).collect();
                log(format!("[ASR-error][{}][{}] the model does not recognize {}", self.label, self.engine.name(), names.join(", ")));
                return Err(Failure { code: "TRANSCRIPTION_LANGUAGE_UNSUPPORTED", stage: "asr" });
            }
        }
        self.attempts += 1;
        let calls_text = format!("calls={}/{} [{}]", calls.len(), candidates.len(), calls.join(" "));
        if provider_error.is_some() && !succeeded {
            if !fatal {
                if self.phrase_started.is_none() || self.failed_phrase != self.phrase_started {
                    self.transient_failures += 1;
                    self.failed_phrase = self.phrase_started;
                }
                if self.transient_failures < MAX_TRANSIENT_FAILURES {
                    log(format!("[ASR-error][{}][{}] skipped (transient error {}/{MAX_TRANSIENT_FAILURES}) asr={asr_ms}ms {calls_text}",
                                self.label, self.engine.name(), self.transient_failures));
                    return Ok(true);
                }
            }
            log(format!("[ASR-error][{}][{}] asr={asr_ms}ms {calls_text}", self.label, self.engine.name()));
            return Err(Failure { code: "ASR_ERROR", stage: "asr" });
        }
        self.transient_failures = 0;
        self.failed_phrase = None;
        if succeeded {
            self.last_recognition_error = false;
            self.successes += 1;
            best.asr_ms = asr_ms;
            // updateTranscript: the newest first, at most max_phrases + 1 kept
            if self.transcripts.len() > self.max_phrases {
                self.transcripts.pop_back();
            }
            self.transcripts.push_front(best);
        }
        log(format!("[ASR-stats][{}][{}] this_call={} attempts={} successes={} rate={:.1}% asr={asr_ms}ms {calls_text}",
                    if self.speaker { "speaker" } else { "mic" }, self.engine.name(), if succeeded { "success" } else { "failure" },
                    self.attempts, self.successes, self.successes as f64 / self.attempts as f64 * 100.0));
        Ok(true)
    }

    /// Send each complete VAD region once. Energy phrases are sent as they grow and finalized
    /// after a pause or the duration limit. Returns true when something was sent.
    #[allow(clippy::too_many_arguments)]
    pub fn transcribe_queue(&mut self, recorder: &Recorder, languages: &Languages, candidates: &[(String, String)],
                            avg_logprob: f64, no_speech_prob: f64, no_repeat_ngram_size: usize, hint_words: &[&str],
                            log: &dyn Fn(String)) -> Result<bool, Failure> {
        let mut transcribed = false;
        let kind = if self.speaker { "speaker" } else { "mic" };
        macro_rules! send_current {
            () => {{
                !self.last_sample.is_empty()
                    && self.finalize_and_transcribe(languages, candidates, avg_logprob, no_speech_prob, no_repeat_ngram_size, hint_words, log)?
            }};
        }
        macro_rules! finalize {
            () => {{
                if send_current!() {
                    transcribed = true;
                }
                self.last_sample.clear();
                self.phrase_started = None;
            }};
        }
        if self.vad {
            while let Some(phrase) = recorder.take_phrase() {
                self.phrase_started = Some(phrase.at);
                self.last_sample = phrase.pcm;
                let seconds = self.buffered_seconds();
                let reason = phrase.reason.unwrap_or("None");
                log(format!("[VAD][{kind}] finalize reason={reason} seconds={seconds:.2}"));
                finalize!();
                if transcribed {
                    return Ok(true);
                }
            }
            std::thread::sleep(Duration::from_millis(10));
            return Ok(false);
        }
        let mut unsent = false;
        let timeout = Duration::from_secs_f64(self.phrase_timeout.max(0.0));
        while let Some(phrase) = recorder.take_phrase() {
            // The pause is from the end of the last speech to the start of this one, not between
            // deliveries: a piece cut at the record timeout arrives that long after the last, so
            // speech going on would otherwise be split at every piece. The quiet the pieces keep
            // around the speech counts as pause.
            let (voice_start, voice_end) = phrase.voice.unwrap_or((phrase.at, phrase.at));
            if self.last_spoken.is_some_and(|last| voice_start.saturating_duration_since(last) > timeout) {
                if !unsent {
                    self.last_sample.clear();
                    self.phrase_started = None;
                } else {
                    finalize!();
                }
            }
            self.phrase_started.get_or_insert(phrase.at);
            self.last_sample.extend_from_slice(&phrase.pcm);
            self.last_spoken = Some(voice_end);
            unsent = true;
            if self.buffered_seconds() >= MAX_PHRASE_DURATION_SECONDS {
                finalize!();
                unsent = false;
            } else if !recorder.has_phrase() {
                if send_current!() {
                    transcribed = true;
                }
                unsent = false;
            }
            if transcribed {
                return Ok(true);
            }
        }
        // not while the next piece is being recorded or waits: that is speech, not a pause
        if !self.last_sample.is_empty() && self.last_spoken.is_some_and(|last| last.elapsed() > timeout)
            && !recorder.is_recording() && !recorder.has_phrase() {
            if !unsent {
                self.last_sample.clear();
                self.phrase_started = None;
            } else {
                finalize!();
            }
        }
        if !transcribed {
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(transcribed)
    }

    /// No audio is gathered: nothing to do until the recorder's next phrase (gathered audio is also
    /// ended by time, so it is looked at again every 10 ms)
    pub fn idle(&self) -> bool {
        self.last_sample.is_empty()
    }

    /// clearTranscriptData: the gathered audio and the waiting transcripts go
    pub fn clear(&mut self) {
        self.transcripts.clear();
        self.last_sample.clear();
        self.last_spoken = None;
        self.phrase_started = None;
        self.transient_failures = 0;
        self.failed_phrase = None;
    }

    /// getTranscript: the oldest waiting
    pub fn take_transcript(&mut self) -> Option<Transcript> {
        self.transcripts.pop_back()
    }
}

fn api_error(e: ApiError) -> AsrError {
    if e.1 { AsrError::Transient(e.0.to_string()) } else { AsrError::Fatal(e.0.to_string()) }
}

/// getWhisperModel: a CUDA allocation failure is told apart (VRAM_OUT_OF_MEMORY)
pub fn load_whisper(path: &std::path::Path, device: &str, index: i32, compute_type: &str) -> anyhow::Result<WhisperModel> {
    WhisperModel::new(path, device, index, compute_type)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    #[test]
    fn whisper_hint_words_use_the_candidate_language_separator() {
        let words = ["A", "B"];
        for language in ["ja", "zh", "yue"] {
            assert_eq!(whisper_initial_prompt(&words, language).as_deref(), Some("A、B"));
        }
        assert_eq!(whisper_initial_prompt(&words, "en").as_deref(), Some("A, B"));
        assert_eq!(whisper_initial_prompt(&[], "ja"), None);
        // blank words are not hints
        assert_eq!(whisper_initial_prompt(&["", " "], "ja"), None);
        assert_eq!(whisper_initial_prompt(&["", " A "], "en").as_deref(), Some("A"));
    }

    /// A server answering the requests with `statuses` in order (200 has Google's "nothing heard")
    fn server(statuses: &[u16]) -> String {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let root = format!("http://{}", server.server_addr());
        let statuses = statuses.to_vec();
        std::thread::spawn(move || {
            for status in statuses {
                let Ok(request) = server.recv() else { return };
                let _ = request.respond(tiny_http::Response::from_string("{\"result\":[]}\n").with_status_code(status));
            }
        });
        root
    }

    fn google(root: &str) -> Transcriber {
        Transcriber {
            label: "mic",
            speaker: false,
            phrase_timeout: 3.0,
            max_phrases: 10,
            vad: false,
            engine: Engine::Google,
            speech: None,
            via_speech: None,
            whisper_heard: None,
            onnx_heard: None,
            http: Http::redirected(root).unwrap(),
            sample_rate: 16000,
            channels: 1,
            last_sample: vec![0; 3200],
            last_spoken: None,
            phrase_started: None,
            transcripts: VecDeque::new(),
            last_recognition_error: false,
            attempts: 0,
            successes: 0,
            transient_failures: 0,
            failed_phrase: None,
        }
    }

    /// The phrase as it is sent once more: the result and what was logged
    fn send(t: &mut Transcriber, candidates: &[&str]) -> (Result<bool, Failure>, Vec<String>) {
        let languages = Languages::new(serde_json::json!({"Japanese": {"Japan": {"Google": "ja-JP"}},
                                                          "English": {"United States": {"Google": "en-US"}}}));
        let candidates: Vec<(String, String)> = candidates.iter()
            .map(|l| (l.to_string(), if *l == "Japanese" { "Japan" } else { "United States" }.to_string())).collect();
        let lines = RefCell::new(vec![]);
        let result = t.finalize_and_transcribe(&languages, &candidates, -0.8, 0.6, 0, &[], &|l| lines.borrow_mut().push(l));
        (result, lines.into_inner())
    }

    /// A new phrase sent
    fn phrase(t: &mut Transcriber) -> (Result<bool, Failure>, Vec<String>) {
        t.phrase_started = Some(Instant::now());
        send(t, &["Japanese"])
    }

    /// With several candidate languages Whisper runs once: the later candidates take its answer, which
    /// is what the model's own next run on the same audio gives. Needs weights/whisper/base under one
    /// of VRCT_WEIGHTS_ROOTS (';'-separated); skipped, and says so, without.
    #[test]
    fn whisper_runs_once_for_the_candidates_of_an_utterance() {
        let Some(dir) = std::env::var("VRCT_WEIGHTS_ROOTS").ok().and_then(|roots| roots.split(';')
            .map(|r| std::path::Path::new(r).join("weights/whisper/base")).find(|d| d.join("model.bin").is_file())) else {
            eprintln!("SKIPPED: no weights/whisper/base in VRCT_WEIGHTS_ROOTS");
            return;
        };
        let wav = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../testdata/whisper/audio/en00.wav")).unwrap();
        let pcm = &wav[wav.windows(4).position(|w| w == b"data").unwrap() + 8..];
        let languages = Languages::new(serde_json::json!({"Japanese": {"Japan": {"Whisper": "ja"}},
                                                          "English": {"United States": {"Whisper": "en"}}}));
        let japanese = ("Japanese".to_string(), "Japan".to_string());
        let english = ("English".to_string(), "United States".to_string());
        let run = |candidates: &[(String, String)]| {
            let mut t = google("http://127.0.0.1:9");
            t.engine = Engine::Whisper(load_whisper(&dir, "cpu", 0, "float32").unwrap());
            t.last_sample = pcm.to_vec();
            let lines = RefCell::new(vec![]);
            assert_eq!(t.finalize_and_transcribe(&languages, candidates, -0.8, 0.6, 0, &[], &|l| lines.borrow_mut().push(l)), Ok(true));
            (t.transcripts[0].text.clone(), lines.into_inner().pop().unwrap())
        };
        // English speech, Japanese tried first: not definitive, so English is tried too
        let (text, line) = run(&[japanese, english.clone()]);
        eprintln!("{line}");
        assert!(line.contains("calls=2/2"), "{line}");
        let ms = |line: &str, language: &str| -> u64 {
            let at = line.find(&format!("{language}=")).unwrap() + language.len() + 1;
            line[at..].split("ms").next().unwrap().parse().unwrap()
        };
        assert!(ms(&line, "English") * 10 < ms(&line, "Japanese"), "the second candidate ran the model again: {line}");
        // the same words as English alone (forced to the language Whisper detected above)
        assert!(!text.is_empty());
        assert_eq!(text, run(&[english]).0);
    }

    /// Utterances through the transcriber with each ONNX family, as the catalog entries the Models
    /// page adds name their files: Kanaria (q8) and SenseVoice (int8). Needs
    /// weights/transducer/kanaria/onnx/v1_0 and weights/sensevoice/sensevoice-small under one of
    /// VRCT_WEIGHTS_ROOTS (';'-separated); skipped, and says so, without.
    #[test]
    fn onnx_models_take_their_languages_and_hear_nothing_in_noise() {
        let entry = |id: &str, family: &str, files: &[&str], languages: &str| {
            let files: Vec<String> = files.iter().map(|p| format!(r#"{{"path": "{p}", "size": 1, "sha256": "{}"}}"#, "0".repeat(64))).collect();
            let text = format!(r#"{{"version": 1, "models": [{{"id": "{id}", "family": "{family}", "license": "", "repo": "a/b", "revision": "{}",
                                  "files": [{}], "languages": {languages}}}]}}"#, "0".repeat(40), files.join(", "));
            crate::weights::parse_catalog(&text).unwrap().pop().unwrap()
        };
        let kanaria = entry("kanaria", "transducer", &["onnx/v1_0/encoder.q8.onnx", "onnx/v1_0/decoder.onnx", "onnx/v1_0/joiner.onnx",
                                                       "onnx/v1_0/model.json", "onnx/v1_0/tokens.txt"], r#"["Japanese"]"#);
        let sensevoice = entry("sensevoice-small", "sensevoice", &["model.int8.onnx", "tokens.txt"],
                               r#"["Japanese", "English", "Chinese Simplified", "Korean", "Chinese Traditional"]"#);
        let root = std::env::var("VRCT_WEIGHTS_ROOTS").ok().and_then(|roots| roots.split(';').map(std::path::PathBuf::from)
            .find(|r| [&kanaria, &sensevoice].iter().all(|m| m.dir(r).is_dir())));
        let Some(root) = root else {
            eprintln!("SKIPPED: no weights/transducer/kanaria and weights/sensevoice/sensevoice-small in VRCT_WEIGHTS_ROOTS");
            return;
        };
        let languages = Languages::new(crate::weights::transcription_languages().clone());
        let candidate = |l: &str| (l.to_string(), match l { "Japanese" => "Japan", "English" => "United States", "Korean" => "South Korea", _ => "France" }.to_string());
        // (the result, the transcript: its text and candidate language)
        let run = |m: &crate::weights::CatalogModel, clip: &str, candidates: &[&str]| {
            let wav = std::fs::read(format!("{}/../testdata/whisper/audio/{clip}.wav", env!("CARGO_MANIFEST_DIR"))).unwrap();
            let mut t = google("http://127.0.0.1:9");
            t.engine = Engine::Onnx(OnnxAsr::load(m, &m.dir(&root), crate::onnx_asr::THREADS).unwrap());
            t.last_sample = wav[wav.windows(4).position(|w| w == b"data").unwrap() + 8..].to_vec();
            let candidates: Vec<_> = candidates.iter().map(|l| candidate(l)).collect();
            let lines = RefCell::new(vec![]);
            let result = t.finalize_and_transcribe(&languages, &candidates, -0.8, 0.6, 0, &[], &|l| lines.borrow_mut().push(l));
            eprintln!("{clip} {candidates:?}: {:?}", lines.borrow().last());
            (result, t.take_transcript().map(|t| (t.text, t.language.unwrap())))
        };
        // two sessions (microphone, speaker) hold one loaded model
        let load = || match OnnxAsr::load(&kanaria, &kanaria.dir(&root), crate::onnx_asr::THREADS).unwrap() { OnnxAsr { model, .. } => model };
        assert!(std::sync::Arc::ptr_eq(&load(), &load()), "a second load of a loaded model");
        let heard = |text: &str, language: &str| (Ok(true), Some((text.to_string(), language.to_string())));
        let nothing = (Ok(true), None);
        let unsupported = (Err(Failure { code: "TRANSCRIPTION_LANGUAGE_UNSUPPORTED", stage: "asr" }), None);

        // Kanaria: Japanese only; a second candidate it does not know is passed over
        assert_eq!(run(&kanaria, "ja00", &["Japanese"]), heard("こんにちは今日はとてもいい天気ですね", "Japanese"));
        assert_eq!(run(&kanaria, "ja01", &["English", "Japanese"]), heard("このワールド夜景がすごくきれい", "Japanese"));
        assert_eq!(run(&kanaria, "en00", &["English"]), unsupported);
        // too short for it (0.05 s), noise, silence: nothing heard
        for clip in ["short", "noise", "silence", "tone"] {
            assert_eq!(run(&kanaria, clip, &["Japanese"]), nothing, "{clip}");
        }

        // SenseVoice: one candidate forces its language; several let it detect, and the language it
        // heard decides; Japanese written as the app shows Whisper's (no spaces between its words)
        assert_eq!(run(&sensevoice, "ja01", &["Japanese"]), heard("このワールド夜景がすごく綺麗。", "Japanese"));
        assert_eq!(run(&sensevoice, "en00", &["Japanese", "English"]), heard("Hello, how are you today?", "English"));
        assert_eq!(run(&sensevoice, "ja03", &["English", "Japanese"]), heard("明日の夜9時にまた集まりましょう。", "Japanese"));
        // English speech, only Japanese and Korean candidates: not text in another language
        assert_eq!(run(&sensevoice, "en06", &["Japanese", "Korean"]), nothing);
        // noise it reports as Korean ('그.'), silence, a tone, 0.05 s: nothing heard, forced or not
        for clip in ["noise", "silence", "tone", "short"] {
            for candidates in [&["Japanese"][..], &["Japanese", "English"], &["Korean", "English"]] {
                assert_eq!(run(&sensevoice, clip, candidates), nothing, "{clip} {candidates:?}");
            }
        }
        assert_eq!(run(&sensevoice, "en00", &["French"]), unsupported);
    }

    #[test]
    fn the_sends_of_one_phrase_count_once() {
        let mut t = google(&server(&[503; 8]));
        assert_eq!(phrase(&mut t).0, Ok(true));
        // the phrase grows and is sent again, more often than the limit
        for _ in 0..6 {
            let (result, lines) = send(&mut t, &["Japanese"]);
            assert_eq!(result, Ok(true));
            assert!(lines[0].contains("skipped (transient error 1/5)"), "{lines:?}");
        }
        assert_eq!(phrase(&mut t).0, Ok(true));
        assert_eq!(t.transient_failures, 2);
        // a mute starts the count again
        t.clear();
        assert_eq!((t.transient_failures, t.failed_phrase), (0, None));
    }

    #[test]
    fn candidates_with_mixed_results() {
        // transient and fatal: stopped at once
        let mut t = google(&server(&[503, 401]));
        t.phrase_started = Some(Instant::now());
        assert_eq!(send(&mut t, &["Japanese", "English"]).0, STOPPED);
        // transient and nothing heard: skipped and counted
        let mut t = google(&server(&[503, 200]));
        t.phrase_started = Some(Instant::now());
        assert_eq!(send(&mut t, &["Japanese", "English"]).0, Ok(true));
        assert_eq!(t.transient_failures, 1);
    }

    /// A server answering every request with `body`, and the number of requests it got
    fn counting(body: &'static str) -> (String, Arc<AtomicUsize>) {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let root = format!("http://{}", server.server_addr().to_ip().unwrap());
        let hits = Arc::new(AtomicUsize::new(0));
        let counted = hits.clone();
        std::thread::spawn(move || {
            for request in server.incoming_requests() {
                counted.fetch_add(1, Ordering::SeqCst);
                let _ = request.respond(tiny_http::Response::from_string(body));
            }
        });
        (root, hits)
    }

    /// speech.cpp's API at `root`, as app/speech.rs makes it
    fn speech_api(root: &str) -> WhisperApi {
        WhisperApi { http: Http::local().unwrap(), api_key: String::new(), base_url: format!("{root}/v1"), model: "Fake-model".into(),
                     engine_name: "speech.cpp:fake".into(), minimal_request: true, takes_language: false }
    }

    /// Answers with the API at `root` for the `languages` that have a model, keeps the languages it was
    /// asked for and what `done` was told (true: failed)
    struct Fake {
        root: String,
        languages: &'static [&'static str],
        asked: Arc<Mutex<Vec<String>>>,
        told: Arc<Mutex<Vec<bool>>>,
    }

    impl SpeechRoute for Fake {
        fn api(&self, language: &str) -> Option<WhisperApi> {
            self.asked.lock().unwrap().push(language.into());
            self.languages.contains(&language).then(|| speech_api(&self.root))
        }

        fn done(&self, _: &WhisperApi, failure: Option<&ApiError>) {
            self.told.lock().unwrap().push(failure.is_some());
        }
    }

    const GOOGLE_SILENCE: &str = "{\"result\":[]}
";

    /// One candidate language goes to its speech.cpp model when it has one and is ready; the selected
    /// engine takes everything else (a language without a model, several candidates, not ready, no
    /// route), unchanged
    #[test]
    fn one_language_goes_to_its_speech_cpp_model() {
        let (google_root, google_hits) = counting(GOOGLE_SILENCE);
        let (speech_root, speech_hits) = counting(r#"{"text": "こんにちは"}"#);
        let (asked, told) = (Arc::new(Mutex::new(vec![])), Arc::new(Mutex::new(vec![])));
        let route = |languages| Box::new(Fake { root: speech_root.clone(), languages, asked: asked.clone(), told: told.clone() });
        let hits = |h: &Arc<AtomicUsize>| h.load(Ordering::SeqCst);

        let mut t = google(&google_root);
        t.speech = Some(route(&["Japanese"]));
        let (result, lines) = send(&mut t, &["Japanese"]);
        assert_eq!(result, Ok(true));
        assert!(lines.iter().any(|l| l.contains("[ASR-stats]") && l.contains("ms@speech.cpp:fake")), "{lines:?}");
        assert_eq!((hits(&google_hits), hits(&speech_hits)), (0, 1));
        assert_eq!(t.take_transcript().unwrap().text, "こんにちは");
        assert_eq!(*told.lock().unwrap(), [false]);
        // the same one with a second language, or a language without a model: the selected engine
        for candidates in [&["Japanese", "English"][..], &["English"]] {
            assert_eq!(send(&mut t, candidates).0, Ok(true));
        }
        assert_eq!((hits(&google_hits), hits(&speech_hits)), (3, 1));
        // the other language with a model of its own
        t.speech = Some(route(&["English"]));
        assert_eq!(send(&mut t, &["English"]).0, Ok(true));
        assert_eq!((hits(&google_hits), hits(&speech_hits)), (3, 2));
        // a model that is not ready (the route answers none): the selected engine
        t.speech = Some(route(&[]));
        assert_eq!(send(&mut t, &["Japanese"]).0, Ok(true));
        assert_eq!((hits(&google_hits), hits(&speech_hits)), (4, 2));
        // no route at all: as before
        t.speech = None;
        assert_eq!(send(&mut t, &["Japanese"]).0, Ok(true));
        assert_eq!((hits(&google_hits), hits(&speech_hits)), (5, 2));
        // the route is asked for one-language utterances only
        assert_eq!(*asked.lock().unwrap(), ["Japanese", "English", "English", "Japanese"]);
    }

    /// A request to speech.cpp that fails is told to the route, and the utterance is not lost: the
    /// selected engine takes it
    #[test]
    fn a_failed_speech_request_goes_to_the_selected_engine() {
        let (google_root, google_hits) = counting(GOOGLE_SILENCE);
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let told = Arc::new(Mutex::new(vec![]));
        let mut t = google(&google_root);
        t.speech = Some(Box::new(Fake { root: format!("http://127.0.0.1:{closed}"), languages: &["Japanese"], asked: Arc::default(), told: told.clone() }));
        assert_eq!(send(&mut t, &["Japanese"]).0, Ok(true));
        assert_eq!((google_hits.load(Ordering::SeqCst), told.lock().unwrap().clone()), (1, vec![true]));
    }

    /// Through the app: the server of the model for Japanese starts on the first need (that utterance
    /// goes to the selected engine), then Japanese goes to it; a language without a model never does; a
    /// server that keeps dying is started once more, then given up with one error pushed, and the
    /// selected engine takes every utterance meanwhile
    #[test]
    fn the_app_routes_a_language_to_a_server_it_starts_and_gives_up_on_a_dying_one() {
        use crate::app::speech::{fake, set_speech_language_models, Route};
        const HAAS: &str = "haas-ja-v1.0";
        let hits = |h: &Arc<AtomicUsize>| h.load(Ordering::SeqCst);
        let (google_root, google_hits) = counting(GOOGLE_SILENCE);

        let app = crate::app::test_app(9);
        let _model = fake::Model::install(&app);
        let (start, started) = fake::starter(&["ok"]);
        app.speech.set_start(start);
        set_speech_language_models(&app, Some(serde_json::json!({"Japanese": HAAS}))).unwrap();
        let mut t = google(&google_root);
        t.speech = Some(Box::new(Route(app.me())));
        assert_eq!(send(&mut t, &["Japanese"]).0, Ok(true));
        assert_eq!(hits(&google_hits), 1);
        while app.speech.pid(HAAS).is_none() {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(send(&mut t, &["Japanese"]).0, Ok(true));
        assert_eq!((hits(&google_hits), t.take_transcript().unwrap().text.as_str()), (1, "こんにちは"));
        // English has no model: the selected engine, and no server
        assert_eq!(send(&mut t, &["English"]).0, Ok(true));
        assert_eq!((hits(&google_hits), hits(&started)), (2, 1));
        app.speech.stop(&app);
        app.speech.take_pushed();

        let (start, started) = fake::starter(&["die"]);
        app.speech.set_start(start);
        // a server that is up, then past its end (it ends 500 ms after it is ready)
        let up_and_gone = |first: Option<u32>| {
            let end = Instant::now() + Duration::from_secs(30);
            while app.speech.pid(HAAS).is_none() || (first.is_some() && app.speech.pid(HAAS) == first) {
                assert!(Instant::now() < end);
                std::thread::sleep(Duration::from_millis(50));
            }
            std::thread::sleep(Duration::from_millis(1200));
            app.speech.pid(HAAS)
        };
        let google_before = hits(&google_hits);
        assert_eq!(send(&mut t, &["Japanese"]).0, Ok(true));
        let first = up_and_gone(None);
        // gone: started once more
        assert_eq!(send(&mut t, &["Japanese"]).0, Ok(true));
        up_and_gone(first);
        assert_eq!(hits(&started), 2);
        // gone again before it served anything: given up
        for _ in 0..4 {
            assert_eq!(send(&mut t, &["Japanese"]).0, Ok(true));
        }
        assert_eq!(hits(&started), 2);
        assert_eq!(hits(&google_hits) - google_before, 6);
        let told = app.speech.take_pushed().1;
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!(told[0]["error_code"], serde_json::json!("TRANSCRIPTION_SPEECH_UNAVAILABLE"));
        assert_eq!(told[0]["details"], serde_json::json!({"reason": "crashed"}));
        app.speech.stop(&app);
    }

    /// The real speech.exe and model through the app's route: a Japanese WAV comes out as text from
    /// speech.cpp, the selected engine (Google here) not asked once the server is ready. The request
    /// carries the catalog's speech_name, the name the real server knows the model by. VRCT_SPEECH_EXE,
    /// VRCT_SPEECH_MODEL and optionally VRCT_SPEECH_WAV (a 16 kHz mono 16-bit WAV, default
    /// native/testdata/whisper/audio/ja00.wav):
    ///   cargo test --release -p vrct-backend --lib japanese_wav_through_the_app -- --ignored --nocapture
    #[test]
    #[ignore = "needs VRCT_SPEECH_EXE and VRCT_SPEECH_MODEL"]
    fn japanese_wav_through_the_app_to_speech_cpp() {
        use crate::app::speech::{fake, set_speech_language_models, Route};
        let (Some(exe), Some(model)) = (std::env::var_os("VRCT_SPEECH_EXE"), std::env::var_os("VRCT_SPEECH_MODEL")) else {
            panic!("set VRCT_SPEECH_EXE and VRCT_SPEECH_MODEL");
        };
        let wav = std::env::var_os("VRCT_SPEECH_WAV").map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../testdata/whisper/audio/ja00.wav"));
        let wav = std::fs::read(&wav).unwrap_or_else(|e| panic!("{}: {e}", wav.display()));
        let data = wav.windows(4).position(|w| w == b"data").unwrap() + 8;
        let (google_root, google_hits) = counting(GOOGLE_SILENCE);
        let app = crate::app::test_app(9);
        // the model is "installed" for the check; the server is started on the real one
        let _model = fake::Model::install(&app);
        app.speech.set_start(Arc::new(move |_, _, device, log| {
            crate::local_server::start_speech_server(std::path::Path::new(&exe), std::path::Path::new(&model), device, log)
        }));
        set_speech_language_models(&app, Some(serde_json::json!({"Japanese": "haas-ja-v1.0"}))).unwrap();
        let mut t = google(&google_root);
        t.last_sample = wav[data..].to_vec();
        t.speech = Some(Box::new(Route(app.me())));
        // the first need starts the server (a GPU's first run compiles its kernels): meanwhile Google
        assert_eq!(send(&mut t, &["Japanese"]).0, Ok(true));
        assert_eq!(google_hits.load(Ordering::SeqCst), 1);
        let end = Instant::now() + Duration::from_secs(150);
        while app.speech.pid("haas-ja-v1.0").is_none() {
            assert!(Instant::now() < end, "the server did not start");
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(app.speech.state_json(&app), serde_json::json!({"state": "ready", "reason": null, "models": {"haas-ja-v1.0": {"state": "ready", "reason": null}}}));
        assert_eq!(send(&mut t, &["Japanese"]).0, Ok(true));
        let text = t.take_transcript().expect("a transcript from speech.cpp").text;
        println!("speech.cpp: {text}");
        assert!(!text.trim().is_empty());
        assert_eq!(google_hits.load(Ordering::SeqCst), 1);
        app.speech.stop(&app);
    }

    const STOPPED: Result<bool, Failure> = Err(Failure { code: "ASR_ERROR", stage: "asr" });

    #[test]
    fn transient_failure_skips_the_phrase() {
        let mut t = google(&server(&[503, 200]));
        let (result, lines) = phrase(&mut t);
        assert_eq!(result, Ok(true));
        assert_eq!(lines.len(), 1);
        assert!(lines[0].starts_with("[ASR-error][mic][Google] skipped (transient error 1/5)"), "{lines:?}");
        // the next phrase is sent
        let (result, lines) = phrase(&mut t);
        assert_eq!(result, Ok(true));
        assert!(lines[0].starts_with("[ASR-stats]"), "{lines:?}");
    }

    #[test]
    fn timeout_is_transient() {
        // a server that accepts and never answers
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let http = Http::redirected(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let e = http.get("http://example.invalid/", &[], Some(Duration::from_millis(200))).unwrap_err();
        assert!(e.downcast_ref::<reqwest::Error>().unwrap().is_timeout());
        assert!(asr::transient_send(&e));
    }

    #[test]
    fn connection_failure_is_transient_and_local_failure_is_not() {
        // nothing listens on the port once the listener is gone
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut t = google(&format!("http://127.0.0.1:{port}"));
        assert_eq!(phrase(&mut t).0, Ok(true));
        assert_eq!(t.transient_failures, 1);
        // a URL that cannot be requested is not a failure of the connection
        let e = Http::new().unwrap().get("not a url", &[], None).unwrap_err();
        assert!(!asr::transient_send(&e));
    }

    #[test]
    fn statuses_are_classified() {
        for status in [500, 502, 503, 504] {
            assert!(asr::transient_status(status), "{status}");
        }
        for status in [400, 401, 403, 404, 408, 429] {
            assert!(!asr::transient_status(status), "{status}");
        }
        assert_eq!(api_error(asr::TIMEOUT), AsrError::Transient("TRANSCRIPTION_API_TIMEOUT".into()));
        assert_eq!(api_error(asr::SERVER_UNAVAILABLE), AsrError::Transient("TRANSCRIPTION_API_SERVER_ERROR".into()));
        assert_eq!(api_error(asr::SERVER_ERROR), AsrError::Fatal("TRANSCRIPTION_API_SERVER_ERROR".into()));
        assert_eq!(api_error(asr::AUTH_FAILED), AsrError::Fatal("TRANSCRIPTION_API_AUTH_FAILED".into()));
        assert_eq!(api_error(asr::RATE_LIMITED), AsrError::Fatal("TRANSCRIPTION_API_RATE_LIMITED".into()));
    }

    #[test]
    fn fatal_failure_stops_at_once() {
        for status in [401, 403, 429, 400] {
            let mut t = google(&server(&[status]));
            let (result, lines) = phrase(&mut t);
            assert_eq!(result, STOPPED, "{status}");
            assert!(lines[0].starts_with("[ASR-error][mic][Google] asr="), "{lines:?}");
        }
        // a failure on this PC (a candidate language the engine does not have)
        let mut t = google(&server(&[]));
        let languages = Languages::new(serde_json::json!({}));
        assert_eq!(t.finalize_and_transcribe(&languages, &[("Japanese".into(), "Japan".into())], -0.8, 0.6, 0, &[], &|_| ()), STOPPED);
    }

    #[test]
    fn five_transient_failures_in_a_row_stop() {
        let mut t = google(&server(&[503; 5]));
        for n in 1..MAX_TRANSIENT_FAILURES {
            assert_eq!(phrase(&mut t).0, Ok(true), "{n}");
        }
        let (result, lines) = phrase(&mut t);
        assert_eq!(result, STOPPED);
        assert!(lines[0].starts_with("[ASR-error][mic][Google] asr="), "{lines:?}");
    }

    #[test]
    fn a_phrase_without_failure_starts_the_count_again() {
        // four skipped, one with nothing heard, four skipped: never five in a row
        let mut t = google(&server(&[503, 503, 503, 503, 200, 503, 503, 503, 503, 503]));
        for n in 0..9 {
            assert_eq!(phrase(&mut t).0, Ok(true), "{n}");
        }
        assert_eq!(t.transient_failures, 4);
        assert_eq!(phrase(&mut t).0, STOPPED);
    }
}
