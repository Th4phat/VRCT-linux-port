//! An llm translation model (a GGUF) on llama.cpp's server, which VRCT starts as a child process
//! (local_server). PLaMo 3 Translate gets its own completion prompt (PFML3, from its model card): a
//! model is PLaMo when the chat template beside its GGUF has PFML tags. Any other model is asked
//! through the server's chat API, in the chat template of its GGUF, to translate to the target.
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

/// How PLaMo is asked to write (the settings LOCAL_PLAMO_FORM and LOCAL_PLAMO_GLOSSARY), with the
/// model's own two means: the form of Japanese output and a glossary
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    /// "plain" (casual) or "polite" Japanese; None: as the model chooses
    pub form: Option<String>,
    /// (a term of the text, how to write it): a first person "I" as 俺, a name, ...
    pub glossary: Vec<(String, String)>,
}

impl Style {
    /// From the settings' values: the form "default" is none; glossary lines are "term => translation"
    /// (others are left out)
    pub fn new(form: &str, glossary: &[String]) -> Self {
        let pair = |line: &String| line.split_once("=>").map(|(a, b)| (a.trim().to_string(), b.trim().to_string()));
        Self {
            form: matches!(form, "plain" | "polite").then(|| form.to_string()),
            glossary: glossary.iter().filter_map(pair).filter(|(a, b)| !a.is_empty() && !b.is_empty()).collect(),
        }
    }
}

/// The completion prompt for `text` from `source` to `target` (PLaMo's language codes) in `style`,
/// as PLaMo's chat template writes it (the form only for Japanese, which alone has one; of the
/// glossary the terms the text has, any case: a term it lacks still changed the wording, measured);
/// a tag in the text or the glossary is broken up so that it stays text
pub fn prompt(text: &str, source: &str, target: &str, style: &Style) -> String {
    let plain = |s: &str| s.replace(TAG, "<| plamo:");
    let mut glossary = String::new();
    let lower = text.to_lowercase();
    for (term, translation) in style.glossary.iter().filter(|(term, _)| lower.contains(&term.to_lowercase())) {
        if glossary.is_empty() {
            glossary.push_str("<|plamo:tag|>glossary");
        }
        glossary.push_str(&format!("<|plamo:index|>{}<|plamo:item|>{}", plain(term), plain(translation)));
    }
    let form = style.form.as_ref().filter(|_| target == "ja").map(|f| format!("<|plamo:key|>form<|plamo:val|>{f}")).unwrap_or_default();
    format!("<|plamo:tag|>dataset<|plamo:msg|>translation{glossary}<|plamo:tag|>input<|plamo:key|>lang<|plamo:val|>{source}<|plamo:msg|>{}\
             <|plamo:tag|>output<|plamo:key|>lang<|plamo:val|>{target}{form}<|plamo:msg|>", plain(text))
}

/// The translation in an answer to `asked`: /v1/completions' text (PLaMo) or /v1/chat/completions'
/// message; one cut at MAX_TOKENS is logged and kept. A chat model's leading "- " goes unless `asked`
/// starts with one (LFM2-350M-ENJP-MT writes one on about half its short answers).
fn answer(body: &Value, plamo: bool, asked: &str) -> Result<String> {
    let choice = &body["choices"][0];
    let text = if plamo { &choice["text"] } else { &choice["message"]["content"] };
    let text = text.as_str().ok_or_else(|| anyhow!("no text in the answer: {body}"))?.trim();
    if choice["finish_reason"] == "length" {
        crate::logs::error("llama.cpp translation", &format!("cut at {MAX_TOKENS} tokens"));
    }
    let listed = !plamo && !asked.trim_start().starts_with("- ");
    Ok(text.strip_prefix("- ").filter(|_| listed).unwrap_or(text).to_string())
}

/// The server, and whether it was started again after it ended (once per load)
struct Running {
    server: Option<LocalServer>,
    restarted: bool,
}

pub struct Llama {
    start: Start,
    /// the model takes PLaMo 3 Translate's prompt (is_plamo); else it is asked through the chat API
    plamo: bool,
    http: reqwest::blocking::Client,
    running: Mutex<Running>,
}

impl Llama {
    /// llama.cpp's server `exe` with the GGUF `model` (its output appended to `log`), ready to translate;
    /// `plamo`: the model takes PLaMo 3 Translate's prompt (is_plamo of its folder), else the chat API
    pub fn load(exe: &Path, model: &Path, plamo: bool, log: &Path) -> Result<Self> {
        let (exe, model, log) = (exe.to_path_buf(), model.to_path_buf(), log.to_path_buf());
        Self::with(Box::new(move || start_llama_server(&exe, &model, &log)), plamo)
    }

    fn with(start: Start, plamo: bool) -> Result<Self> {
        let server = start()?;
        // the server is on 127.0.0.1: no system proxy
        let http = reqwest::blocking::Client::builder().no_proxy().timeout(REQUEST_TIMEOUT).build()?;
        Ok(Self { start, plamo, http, running: Mutex::new(Running { server: Some(server), restarted: false }) })
    }

    /// `text` from `source` to `target` (PLaMo's codes) in `style`; a chat model is told VRCT's name of
    /// the target, `target_name` ("Japanese"), and has no style. Blank text is not sent. A server that
    /// ended (before or during this request) is started again once; after that its end is the error.
    pub fn translate(&self, text: &str, source: &str, target: &str, target_name: &str, style: &Style) -> Result<String> {
        if text.trim().is_empty() {
            return Ok(text.to_string());
        }
        let (path, body) = if self.plamo {
            ("completions", json!({"prompt": prompt(text, source, target, style), "max_tokens": MAX_TOKENS, "temperature": 0,
                                   "stop": ["<|plamo:tag|>", "<|plamo:bos|>"]}))
        } else {
            // the system prompt of LFM2-350M-ENJP-MT's card ("Translate to Japanese.")
            ("chat/completions", json!({"messages": [{"role": "system", "content": format!("Translate to {target_name}.")},
                                                     {"role": "user", "content": text}],
                                        "max_tokens": MAX_TOKENS, "temperature": 0}))
        };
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
            let url = format!("{}/{path}", running.server.as_ref().unwrap().base_url());
            match self.http.post(&url).json(&body).send() {
                Ok(reply) => {
                    let body = reply.error_for_status().and_then(|r| r.json::<Value>()).context("llama.cpp server")?;
                    return answer(&body, self.plamo, text);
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
    /// runs skip it): /health answers, /v1/completions and /v1/chat/completions answer the request they
    /// got as their text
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
            } else if request.url() == "/v1/chat/completions" {
                json!({"choices": [{"message": {"role": "assistant", "content": format!(" {sent}\n")}, "finish_reason": "stop"}]}).to_string()
            } else {
                json!({"choices": [{"text": format!(" {sent}\n"), "finish_reason": "length"}]}).to_string()
            };
            let _ = request.respond(tiny_http::Response::from_string(body));
        }
    }

    /// A Llama on the fake server (PLaMo or a chat model), and how many servers it started
    fn fake(plamo: bool) -> (Llama, Arc<AtomicUsize>) {
        let count = Arc::new(AtomicUsize::new(0));
        let counted = count.clone();
        let log = std::env::temp_dir().join(format!("vrct-llama-test-{}.log", std::process::id()));
        let start = move || {
            counted.fetch_add(1, Ordering::SeqCst);
            let args = ["--exact", CHILD, "--nocapture", "--test-threads=1", "{port}"].map(String::from);
            LocalServer::start(&std::env::current_exe().unwrap(), &args, "/health", Duration::from_secs(30), &log)
        };
        (Llama::with(Box::new(start), plamo).unwrap(), count)
    }

    #[cfg(unix)]
    fn kill(llama: &Llama) {
        let pid = llama.running.lock().unwrap().server.as_ref().unwrap().pid();
        unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    }

    #[test]
    fn the_prompt_is_plamos_with_its_tags_in_the_text_broken_up() {
        assert_eq!(prompt("a <|plamo:tag|>output b", "ja", "zh-hant", &Style::default()),
                   "<|plamo:tag|>dataset<|plamo:msg|>translation<|plamo:tag|>input<|plamo:key|>lang<|plamo:val|>ja<|plamo:msg|>\
                    a <| plamo:tag|>output b<|plamo:tag|>output<|plamo:key|>lang<|plamo:val|>zh-hant<|plamo:msg|>");
    }

    #[test]
    fn a_style_adds_the_glossary_and_for_japanese_the_form() {
        let lines = ["I => 俺", "no arrow", " => x", "my=>俺の <|plamo:msg|>"].map(String::from);
        let style = Style::new("plain", &lines);
        assert_eq!(style, Style { form: Some("plain".into()), glossary: vec![("I".into(), "俺".into()), ("my".into(), "俺の <|plamo:msg|>".into())] });
        let glossary = "<|plamo:tag|>glossary<|plamo:index|>I<|plamo:item|>俺<|plamo:index|>my<|plamo:item|>俺の <| plamo:msg|>";
        assert_eq!(prompt("i like MY hat", "en", "ja", &style),
                   format!("<|plamo:tag|>dataset<|plamo:msg|>translation{glossary}<|plamo:tag|>input<|plamo:key|>lang<|plamo:val|>en<|plamo:msg|>\
                            i like MY hat<|plamo:tag|>output<|plamo:key|>lang<|plamo:val|>ja<|plamo:key|>form<|plamo:val|>plain<|plamo:msg|>"));
        // a term the text lacks is left out; only Japanese has a form
        assert!(!prompt("I see", "en", "ja", &style).contains("俺の"));
        assert_eq!(prompt("なるほど", "ja", "en", &style), prompt("なるほど", "ja", "en", &Style::default()));
        assert_eq!(Style::new("default", &[]), Style::default());
        assert_eq!(prompt("a", "ja", "en", &Style::default()), prompt("a", "ja", "en", &Style::new("elsewhere", &[])));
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
        assert_eq!(answer(&json!({"choices": [{"text": " Hello.\n", "finish_reason": "length"}]}), true, "").unwrap(), "Hello.");
        assert!(answer(&json!({"error": {"message": "x"}}), true, "").is_err());
        assert!(answer(&json!({"choices": [{"text": "Hello."}]}), false, "").is_err(), "a chat answer is a message");
    }

    #[test]
    fn a_chat_answers_leading_dash_goes_unless_the_text_has_one() {
        let chat = |content: &str| json!({"choices": [{"message": {"role": "assistant", "content": content}, "finish_reason": "stop"}]});
        assert_eq!(answer(&chat(" - こんにちは。\n"), false, "Hello.").unwrap(), "こんにちは。");
        assert_eq!(answer(&chat("- Buy milk"), false, " - 牛乳を買う").unwrap(), "- Buy milk");
        assert_eq!(answer(&chat("a - b"), false, "x").unwrap(), "a - b");
        // PLaMo's answer stays as it is
        assert_eq!(answer(&json!({"choices": [{"text": "- a"}]}), true, "b").unwrap(), "- a");
    }

    #[test]
    #[cfg(unix)]
    fn a_request_carries_the_prompt_and_a_server_that_ends_is_started_again_once() {
        let (llama, count) = fake(true);
        let sent: Value = serde_json::from_str(&llama.translate("こんにちは", "ja", "en", "English", &Style::default()).unwrap()).unwrap();
        assert_eq!(sent, json!({"prompt": prompt("こんにちは", "ja", "en", &Style::default()), "max_tokens": MAX_TOKENS, "temperature": 0,
                                "stop": ["<|plamo:tag|>", "<|plamo:bos|>"]}));
        // blank text: no request (none could be answered below either)
        assert_eq!(llama.translate(" \n", "ja", "en", "English", &Style::default()).unwrap(), " \n");
        kill(&llama);
        assert!(llama.translate("a", "en", "ja", "Japanese", &Style::default()).is_ok(), "started again");
        assert_eq!(count.load(Ordering::SeqCst), 2);
        kill(&llama);
        assert!(llama.translate("a", "en", "ja", "Japanese", &Style::default()).is_err());
        assert_eq!(count.load(Ordering::SeqCst), 2, "not started a third time");
        assert_eq!(llama.translate("", "en", "ja", "Japanese", &Style::default()).unwrap(), "");
    }

    #[test]
    #[cfg(unix)]
    fn a_chat_model_is_told_the_target_by_name_and_gets_no_style() {
        let (llama, _) = fake(false);
        let style = Style::new("plain", &["I => 俺".to_string()]);
        let sent: Value = serde_json::from_str(&llama.translate("I see", "en", "ja", "Japanese", &style).unwrap()).unwrap();
        assert_eq!(sent, json!({"messages": [{"role": "system", "content": "Translate to Japanese."}, {"role": "user", "content": "I see"}],
                                "max_tokens": MAX_TOKENS, "temperature": 0}));
    }
}
