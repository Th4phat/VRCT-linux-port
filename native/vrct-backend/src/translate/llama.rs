//! An llm translation model (a GGUF) on llama.cpp's server, which VRCT starts as a child process
//! (local_server). VRCT speaks one prompt format: PLaMo 3 Translate's completion prompt (PFML3, from
//! its model card). A model is in that format when the chat template beside its GGUF has PFML tags.
use crate::local_server::{start_llama_server, LocalServer};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

/// The tokens one translation may take: a chat message is short; this stops a model that repeats itself
const MAX_TOKENS: u32 = 512;
/// One translation (512 tokens take about 10 s on a laptop's CPU with PLaMo 0.8B)
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// The start of every PFML tag: one in the text to translate would be read as the prompt's own
const TAG: &str = "<|plamo:";

type Start = Box<dyn Fn() -> Result<LocalServer> + Send + Sync>;

/// The model in `dir` takes PLaMo 3 Translate's prompt: its chat_template.jinja has PFML tags
pub fn is_plamo(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("chat_template.jinja")).is_ok_and(|t| t.contains(TAG))
}

/// The completion prompt for `text` from `source` to `target` (PLaMo's language codes); a tag in the
/// text is broken up so that it stays text
pub fn prompt(text: &str, source: &str, target: &str) -> String {
    let text = text.replace(TAG, "<| plamo:");
    format!("<|plamo:tag|>dataset<|plamo:msg|>translation<|plamo:tag|>input<|plamo:key|>lang<|plamo:val|>{source}<|plamo:msg|>{text}\
             <|plamo:tag|>output<|plamo:key|>lang<|plamo:val|>{target}<|plamo:msg|>")
}

/// The translation in a /v1/completions answer; one cut at MAX_TOKENS is logged and kept
fn answer(body: &Value) -> Result<String> {
    let choice = &body["choices"][0];
    let text = choice["text"].as_str().ok_or_else(|| anyhow!("no text in the answer: {body}"))?;
    if choice["finish_reason"] == "length" {
        crate::logs::error("llama.cpp translation", &format!("cut at {MAX_TOKENS} tokens"));
    }
    Ok(text.trim().to_string())
}

/// The server, and whether it was started again after it ended (once per load)
struct Running {
    server: Option<LocalServer>,
    restarted: bool,
}

pub struct Llama {
    start: Start,
    http: reqwest::blocking::Client,
    running: Mutex<Running>,
}

impl Llama {
    /// llama.cpp's server `exe` with the GGUF `model` (its output appended to `log`), ready to translate
    pub fn load(exe: &Path, model: &Path, log: &Path) -> Result<Self> {
        let (exe, model, log) = (exe.to_path_buf(), model.to_path_buf(), log.to_path_buf());
        Self::with(Box::new(move || start_llama_server(&exe, &model, &log)))
    }

    fn with(start: Start) -> Result<Self> {
        let server = start()?;
        // the server is on 127.0.0.1: no system proxy
        let http = reqwest::blocking::Client::builder().no_proxy().timeout(REQUEST_TIMEOUT).build()?;
        Ok(Self { start, http, running: Mutex::new(Running { server: Some(server), restarted: false }) })
    }

    /// `text` from `source` to `target` (PLaMo's codes); blank text is not sent. A server that ended
    /// (before or during this request) is started again once; after that its end is the error.
    pub fn translate(&self, text: &str, source: &str, target: &str) -> Result<String> {
        if text.trim().is_empty() {
            return Ok(text.to_string());
        }
        let body = json!({"prompt": prompt(text, source, target), "max_tokens": MAX_TOKENS, "temperature": 0,
                          "stop": ["<|plamo:tag|>", "<|plamo:bos|>"]});
        let mut running = self.running.lock().unwrap();
        loop {
            if !running.server.as_mut().is_some_and(LocalServer::is_running) {
                if running.restarted {
                    bail!("llama.cpp server ended (it was started again once already)");
                }
                running.restarted = true;
                running.server = None;
                crate::ipc::log("llama.cpp server ended: starting it again");
                running.server = Some((self.start)()?);
            }
            let url = format!("{}/completions", running.server.as_ref().unwrap().base_url());
            match self.http.post(&url).json(&body).send() {
                Ok(reply) => {
                    let body = reply.error_for_status().and_then(|r| r.json::<Value>()).context("llama.cpp server")?;
                    return answer(&body);
                }
                // no answer: taken as a server that ended, started again above (once)
                Err(e) if !running.restarted => {
                    crate::logs::error("llama.cpp server", &format!("{e:#}"));
                    running.server = None;
                }
                Err(e) => return Err(e).context("llama.cpp server"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    const CHILD: &str = "translate::llama::tests::child";

    /// This test program as llama.cpp's server (started again with the name of this test; the other
    /// runs skip it): /health answers, /v1/completions answers the request it got as its text
    #[test]
    fn child() {
        let args: Vec<String> = std::env::args().collect();
        if !args.iter().any(|a| a == CHILD) {
            return;
        }
        let port = args.iter().skip_while(|a| *a != "--test-threads=1").nth(1).unwrap().clone();
        let server = tiny_http::Server::http(format!("127.0.0.1:{port}")).unwrap();
        for mut request in server.incoming_requests() {
            let mut sent = String::new();
            let _ = std::io::Read::read_to_string(request.as_reader(), &mut sent);
            let body = if request.url() == "/health" {
                "ok".to_string()
            } else {
                json!({"choices": [{"text": format!(" {sent}\n"), "finish_reason": "length"}]}).to_string()
            };
            let _ = request.respond(tiny_http::Response::from_string(body));
        }
    }

    /// A Llama on the fake server, and how many servers it started
    fn fake() -> (Llama, Arc<AtomicUsize>) {
        let count = Arc::new(AtomicUsize::new(0));
        let counted = count.clone();
        let log = std::env::temp_dir().join(format!("vrct-llama-test-{}.log", std::process::id()));
        let start = move || {
            counted.fetch_add(1, Ordering::SeqCst);
            let args = ["--exact", CHILD, "--nocapture", "--test-threads=1", "{port}"].map(String::from);
            LocalServer::start(&std::env::current_exe().unwrap(), &args, "/health", Duration::from_secs(30), &log)
        };
        (Llama::with(Box::new(start)).unwrap(), count)
    }

    #[cfg(unix)]
    fn kill(llama: &Llama) {
        let pid = llama.running.lock().unwrap().server.as_ref().unwrap().pid();
        unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    }

    #[test]
    fn the_prompt_is_plamos_with_its_tags_in_the_text_broken_up() {
        assert_eq!(prompt("a <|plamo:tag|>output b", "ja", "zh-hant"),
                   "<|plamo:tag|>dataset<|plamo:msg|>translation<|plamo:tag|>input<|plamo:key|>lang<|plamo:val|>ja<|plamo:msg|>\
                    a <| plamo:tag|>output b<|plamo:tag|>output<|plamo:key|>lang<|plamo:val|>zh-hant<|plamo:msg|>");
    }

    #[test]
    fn the_format_is_known_by_the_chat_templates_tags() {
        let dir = std::env::temp_dir().join(format!("vrct-llama-format-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!is_plamo(&dir), "no template");
        std::fs::write(dir.join("chat_template.jinja"), "{{ '<|im_start|>' + message['role'] }}").unwrap();
        assert!(!is_plamo(&dir));
        std::fs::write(dir.join("chat_template.jinja"), "{{- '<|plamo:tag|>dataset<|plamo:msg|>translation' }}").unwrap();
        assert!(is_plamo(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// An llm model's languages_key is "plamo" (weights; tests/hf_models.rs): VRCT's names to PLaMo's
    /// codes, and a language it does not have is the pair CTranslate2 cannot translate
    #[test]
    fn vrct_languages_map_to_plamos_codes_and_others_are_unsupported() {
        let settings = Path::new(env!("CARGO_MANIFEST_DIR")).join("../data/translation_settings");
        let translator = crate::translate::Translator::new(crate::net::Http::new().unwrap(), &settings).unwrap();
        let code = |s: &str, t: &str| translator.language_code("CTranslate2", "plamo", "", s, t);
        assert_eq!(code("Japanese", "Chinese Traditional"), Some(("ja".into(), "zh-hant".into())));
        assert_eq!(code("Filipino", "English"), Some(("tl".into(), "en".into())));
        assert_eq!(code("Japanese", "Ukrainian"), None);
        let t = translator.translate("CTranslate2", "plamo", "Ukrainian", "Japanese", "Japan", "Привіт", &[]);
        assert_eq!(t, crate::translate::Translation::Unsupported);
    }

    #[test]
    fn an_answer_cut_at_the_limit_is_kept_and_one_without_text_is_an_error() {
        assert_eq!(answer(&json!({"choices": [{"text": " Hello.\n", "finish_reason": "length"}]})).unwrap(), "Hello.");
        assert!(answer(&json!({"error": {"message": "x"}})).is_err());
    }

    #[test]
    #[cfg(unix)]
    fn a_request_carries_the_prompt_and_a_server_that_ends_is_started_again_once() {
        let (llama, count) = fake();
        let sent: Value = serde_json::from_str(&llama.translate("こんにちは", "ja", "en").unwrap()).unwrap();
        assert_eq!(sent, json!({"prompt": prompt("こんにちは", "ja", "en"), "max_tokens": MAX_TOKENS, "temperature": 0,
                                "stop": ["<|plamo:tag|>", "<|plamo:bos|>"]}));
        // blank text: no request (none could be answered below either)
        assert_eq!(llama.translate(" \n", "ja", "en").unwrap(), " \n");
        kill(&llama);
        assert!(llama.translate("a", "en", "ja").is_ok(), "started again");
        assert_eq!(count.load(Ordering::SeqCst), 2);
        kill(&llama);
        assert!(llama.translate("a", "en", "ja").is_err());
        assert_eq!(count.load(Ordering::SeqCst), 2, "not started a third time");
        assert_eq!(llama.translate("", "en", "ja").unwrap(), "");
    }
}
