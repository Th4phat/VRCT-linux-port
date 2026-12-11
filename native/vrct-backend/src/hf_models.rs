//! A model added from Hugging Face on the Models page: a repo id or URL is inspected (its revision
//! pinned to a commit, what VRCT can take of it found, the rest asked), then added to the user's
//! catalog (model_catalog.user.json) as a downloadable entry, every file with its SHA-256.
//!
//! Requests go to the Models page's source only (HF_ENDPOINT: huggingface.co or a mirror, https),
//! with no token. Nothing of a repo is run, nothing is converted: VRCT takes CTranslate2's Whisper
//! and M2M100/NLLB models, speech.cpp's GGUF, ONNX transducers and SenseVoice, and llama.cpp's GGUF
//! (downloaded only until its runtime is wired in, see weights::Family::runs).
use crate::hf_repo::{self, Hub as _, TreeEntry};
use crate::net::Http;
use crate::weights;
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::io::Read;
use std::path::Path;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(30);
/// The most an API answer or a small (non-LFS) file may be
const LIMIT: u64 = 32 << 20;
/// The speech.cpp VRCT runs (native/third_party.toml): a GGUF that requires a later one is refused
const SPEECH_CPP: [u64; 3] = [0, 11, 3];
/// The bytes of a GGUF read for its header's keys (general.* and speech.* come first)
const GGUF_HEAD: u64 = 1 << 20;

/// Why an inspect or add was refused: `reason` for the UI's message, `detail` for the person
#[derive(Debug)]
pub struct Refused {
    pub reason: &'static str,
    pub detail: String,
}

fn refused(reason: &'static str, detail: impl Into<String>) -> Refused {
    Refused { reason, detail: detail.into() }
}

/// A request answered with an HTTP error: its status and Hugging Face's X-Error-Code
#[derive(Debug)]
struct Status(u16, String);

impl std::fmt::Display for Status {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "HTTP {} {}", self.0, self.1)
    }
}

impl std::error::Error for Status {}

fn get(http: &Http, url: &str, headers: &[(&str, String)], limit: u64) -> Result<Vec<u8>> {
    let response = http.get(url, headers, Some(TIMEOUT))?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        let code = response.headers().get("x-error-code").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        return Err(Status(status, code).into());
    }
    let mut body = vec![];
    response.take(limit + 1).read_to_end(&mut body)?;
    if body.len() as u64 > limit && headers.is_empty() {
        bail!("{url}: more than {limit} bytes");
    }
    body.truncate(limit as usize);
    Ok(body)
}

struct Hub<'a>(&'a Http);

impl Hub<'_> {
    fn json(&self, url: &str) -> Result<Value> {
        Ok(serde_json::from_slice(&self.bytes(url)?)?)
    }
}

impl hf_repo::Hub for Hub<'_> {
    fn tree(&self, url: &str) -> Result<Vec<TreeEntry>> {
        let entry = |e: &Value| Some(TreeEntry {
            kind: e["type"].as_str()?.to_string(), path: e["path"].as_str()?.to_string(), size: e["size"].as_u64()?,
            lfs_oid: e["lfs"]["oid"].as_str().map(String::from),
        });
        let tree = self.json(url)?;
        tree.as_array().and_then(|a| a.iter().map(entry).collect()).ok_or_else(|| anyhow::anyhow!("{url}: not a tree listing"))
    }

    fn bytes(&self, url: &str) -> Result<Vec<u8>> {
        get(self.0, url, &[], LIMIT)
    }
}

/// A failed request as the person is told it
fn failed(e: anyhow::Error, repo: &str) -> Refused {
    match e.downcast_ref::<Status>() {
        Some(Status(_, code)) if code == "GatedRepo" => gated(repo),
        Some(Status(401 | 403 | 404, _)) => refused("not_found", format!("{repo}: not found, or private (VRCT sends no token)")),
        Some(status) => refused("network", format!("{repo}: {status}")),
        None => refused("network", format!("{repo}: {e:#}")),
    }
}

fn gated(repo: &str) -> Refused {
    refused("gated", format!("{repo}: gated, it needs an account's access (VRCT sends no token)"))
}

/// A repo's name part, as the Hub takes it (letters, digits, "._-", not at the ends, no "--" or "..")
fn name_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 96 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && !s.starts_with(['.', '-']) && !s.ends_with(['.', '-']) && !s.contains("--") && !s.contains("..")
}

/// (repo, revision) of `org/name`, `https://huggingface.co/org/name` (or the source's `hf`) and
/// `.../tree/<revision>` (a branch, tag or commit; else "main")
pub fn parse_input(text: &str, hf: &str) -> Result<(String, String), Refused> {
    let text = text.trim().trim_end_matches('/');
    let rest = [hf, "https://huggingface.co"].iter()
        .find_map(|origin| text.strip_prefix(origin.trim_end_matches('/')).and_then(|r| r.strip_prefix('/')))
        .unwrap_or(text);
    let parts: Vec<&str> = rest.split('/').collect();
    let (org, name, revision) = match parts[..] {
        [org, name] => (org, name, "main"),
        [org, name, "tree", revision] => (org, name, revision),
        _ => return Err(refused("invalid_id", format!("{text:?}: not org/name or a model's URL"))),
    };
    let revision_ok = revision.len() <= 100 && name_ok(revision);
    if !name_ok(org) || !name_ok(name) || !revision_ok {
        return Err(refused("invalid_id", format!("{text:?}: not org/name or a model's URL")));
    }
    Ok((format!("{org}/{name}"), revision.to_string()))
}

/// The model's info at `revision` (gated and private ones refused) and its commit
fn info(hub: &Hub, hf: &str, repo: &str, revision: &str) -> Result<(Value, String), Refused> {
    let info = hub.json(&hf_repo::info_url(hf, repo, revision)).map_err(|e| failed(e, repo))?;
    if !matches!(info["gated"], Value::Null | Value::Bool(false)) {
        return Err(gated(repo));
    }
    if info["private"] == true || info["disabled"] == true {
        return Err(refused("not_found", format!("{repo}: private or disabled")));
    }
    let commit = hf_repo::commit(repo, revision, info["sha"].as_str().unwrap_or("")).map_err(|e| refused("network", format!("{e:#}")))?;
    Ok((info, commit))
}

fn extension(path: &str) -> String {
    Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// A way to take the repo: its kind (a family's name, "ctranslate2" for M2M100/NLLB, asked which)
/// and the file sets to choose from (`key`: the chosen .gguf or encoder; "" when there is one)
struct Kind<'a> {
    kind: &'static str,
    options: Vec<(String, Vec<&'a TreeEntry>)>,
}

/// What VRCT can take of the repo's files (`tree`), from their names and the repo's own config.json:
/// a .gguf is speech.cpp's or llama.cpp's (asked, `pipeline` picks the first), a root model.bin
/// CTranslate2's Whisper or translator (its config.json's keys), .onnx files a transducer or SenseVoice.
fn kinds<'a>(hub: &Hub, hf: &str, repo: &str, commit: &str, tree: &'a [TreeEntry], info: &Value) -> Result<Vec<Kind<'a>>, Refused> {
    let pipeline = info["pipeline_tag"].as_str().unwrap_or("");
    // the repo says it is SenseVoice: its name, tags or card's base_model ("sense-voice" too, as
    // sherpa-onnx's exports are named)
    let sensevoice = [json!(repo), info["tags"].clone(), info["cardData"]["base_model"].clone()].iter()
        .any(|v| says_sensevoice(&v.to_string()));
    let listed: Vec<&TreeEntry> = tree.iter().filter(|e| hf_repo::listed(&e.path)).collect();
    let ggufs: Vec<&TreeEntry> = listed.iter().copied().filter(|e| extension(&e.path) == "gguf").collect();
    // SenseVoice as transcribe.cpp's GGUF (ghostwriter-app's), one file each, run in-process; other
    // SenseVoice GGUFs (CrispASR's) are not in its format
    let transcribe_cpp = [info["tags"].clone(), info["library_name"].clone(), info["cardData"]["library_name"].clone()].iter()
        .any(|v| v.to_string().contains("transcribe.cpp"));
    if !ggufs.is_empty() && sensevoice && transcribe_cpp {
        return Ok(vec![Kind { kind: "sensevoice", options: ggufs.iter().map(|g| (g.path.clone(), vec![*g])).collect() }]);
    }
    if !ggufs.is_empty() {
        let template = listed.iter().copied().find(|e| e.path == "chat_template.jinja");
        let speech = Kind { kind: "speech", options: ggufs.iter().map(|g| (g.path.clone(), vec![*g])).collect() };
        let llm = Kind { kind: "llm", options: ggufs.iter().map(|g| (g.path.clone(), std::iter::once(*g).chain(template).collect())).collect() };
        return Ok(if pipeline == "automatic-speech-recognition" { vec![speech, llm] } else { vec![llm, speech] });
    }
    let root: Vec<&TreeEntry> = listed.iter().copied().filter(|e| !e.path.contains('/')).collect();
    if root.iter().any(|e| e.path == "model.bin") {
        if !root.iter().any(|e| e.path == "config.json") {
            return Err(refused("unsupported", "model.bin without config.json: not a CTranslate2 model VRCT knows"));
        }
        let config = hub.json(&format!("{hf}/{repo}/resolve/{commit}/config.json")).map_err(|e| failed(e, repo))?;
        let kind = if config.get("lang_ids").is_some() || config.get("suppress_ids").is_some() {
            if !root.iter().any(|e| e.path == "tokenizer.json") {
                return Err(refused("unsupported", "a CTranslate2 Whisper model without tokenizer.json"));
            }
            "whisper"
        } else if config.get("decoder_start_token").is_some() {
            "ctranslate2"
        } else {
            return Err(refused("unsupported", "model.bin whose config.json is neither CTranslate2 Whisper's nor a translator's"));
        };
        return Ok(vec![Kind { kind, options: vec![(String::new(), root)] }]);
    }
    let onnx = |e: &&TreeEntry, part: &str| extension(&e.path) == "onnx" && file_name(&e.path).contains(part);
    let mut options = vec![];
    for encoder in listed.iter().filter(|e| onnx(e, "encoder")) {
        let here: Vec<&TreeEntry> = listed.iter().copied().filter(|e| folder(&e.path) == folder(&encoder.path)).collect();
        let decoders: Vec<&TreeEntry> = here.iter().copied().filter(|e| onnx(e, "decoder")).collect();
        let joiners: Vec<&TreeEntry> = here.iter().copied().filter(|e| onnx(e, "joiner")).collect();
        let rest: Vec<&TreeEntry> = here.iter().copied().filter(|e| extension(&e.path) != "onnx").collect();
        if decoders.len() == 1 && joiners.len() == 1 && rest.iter().any(|e| file_name(&e.path) == "tokens.txt") {
            options.push((encoder.path.clone(), [*encoder, decoders[0], joiners[0]].into_iter().chain(rest).collect()));
        }
    }
    if !options.is_empty() {
        return Ok(vec![Kind { kind: "transducer", options }]);
    }
    // one .onnx with tokens.txt beside it, each a choice (a float and a quantized one): SenseVoice when the repo says so
    let single: Vec<(String, Vec<&TreeEntry>)> = listed.iter().filter(|e| extension(&e.path) == "onnx").filter_map(|model| {
        let here: Vec<&TreeEntry> = listed.iter().copied().filter(|e| folder(&e.path) == folder(&model.path) && extension(&e.path) != "onnx").collect();
        here.iter().any(|e| file_name(&e.path) == "tokens.txt").then(|| (model.path.clone(), std::iter::once(*model).chain(here).collect()))
    }).collect();
    if !single.is_empty() && sensevoice {
        return Ok(vec![Kind { kind: "sensevoice", options: single }]);
    }
    if tree.iter().any(|e| extension(&e.path) == "onnx") {
        return Err(refused("unsupported", "ONNX files in a layout VRCT does not take: it takes a transducer (an encoder, decoder and joiner .onnx \
                                           with tokens.txt in one folder) or SenseVoice (one .onnx with tokens.txt, in a repo that says it is SenseVoice)"));
    }
    if tree.iter().any(|e| ["safetensors", "bin", "pt", "pth", "ckpt", "h5", "msgpack"].contains(&extension(&e.path).as_str())) {
        return Err(refused("pytorch_only", "PyTorch or safetensors weights only: VRCT does not convert models"));
    }
    Err(refused("unsupported", "no model files VRCT runs"))
}

fn says_sensevoice(text: &str) -> bool {
    text.to_ascii_lowercase().replace(['-', '_', ' '], "").contains("sensevoice")
}

/// The repo's license id ("other": its own, to be read on its page)
fn license(info: &Value) -> String {
    let tag = info["tags"].as_array().into_iter().flatten().filter_map(Value::as_str).find_map(|t| t.strip_prefix("license:"));
    info["cardData"]["license"].as_str().or(tag).unwrap_or("").to_string()
}

/// The VRCT languages of the repo's language tags (ISO codes, as Whisper's column of
/// transcription_languages.json has them), the first name of each
fn languages(info: &Value) -> Vec<String> {
    let codes: Vec<&str> = match &info["cardData"]["language"] {
        Value::String(code) => vec![code],
        Value::Array(codes) => codes.iter().filter_map(Value::as_str).collect(),
        _ => vec![],
    };
    let table = weights::transcription_languages().as_object().unwrap();
    let mut names = vec![];
    for code in codes {
        let name = table.iter().find(|(_, regions)| regions.as_object().into_iter().flatten().any(|(_, r)| r["Whisper"] == code));
        if let Some((name, _)) = name.filter(|(name, _)| !names.contains(*name)) {
            names.push(name.clone());
        }
    }
    names
}

/// What the Models page shows before anything large is downloaded: the commit, the kinds (each
/// with its file sets and their sizes), the license, an id and languages to start from, and for a
/// translator the built-in models whose languages and tokenizer it may share
pub fn inspect(http: &Http, hf: &str, text: &str) -> Result<Value, Refused> {
    let (repo, revision) = parse_input(text, hf)?;
    let hub = Hub(http);
    let (info, commit) = info(&hub, hf, &repo, &revision)?;
    let tree = hf_repo::files(&hub, hf, &repo, &commit).map_err(|e| failed(e, &repo))?;
    let kinds = kinds(&hub, hf, &repo, &commit, &tree, &info)?;
    let kinds_json: Vec<Value> = kinds.iter().map(|k| json!({"kind": k.kind, "options": k.options.iter().map(|(key, files)| json!({
        "key": key,
        "files": files.iter().map(|f| json!({"path": f.path, "size": f.size})).collect::<Vec<_>>(),
        "size": files.iter().map(|f| f.size).sum::<u64>(),
    })).collect::<Vec<_>>()})).collect();
    let translators: Vec<&str> = weights::catalog().iter()
        .filter(|m| m.family.kind() == "ctranslate2" && !weights::is_user_model(&m.id)).map(|m| m.id.as_str()).collect();
    Ok(json!({
        "repo": repo, "revision": commit, "license": license(&info),
        "license_name": info["cardData"]["license_name"].as_str().unwrap_or(""),
        "id": repo.split('/').nth(1).unwrap(),
        "kinds": kinds_json,
        "languages": languages(&info),
        "translators": if kinds.iter().any(|k| k.kind == "ctranslate2") { json!(translators) } else { json!([]) },
    }))
}

/// The string and string-list keys of a GGUF header in `bytes` (its start: the keys cut off are left out)
pub fn gguf_keys(bytes: &[u8]) -> serde_json::Map<String, Value> {
    struct Reader<'a>(&'a [u8]);
    impl Reader<'_> {
        fn take(&mut self, n: u64) -> Option<&[u8]> {
            let n = usize::try_from(n).ok().filter(|n| *n <= self.0.len())?;
            let (head, rest) = self.0.split_at(n);
            self.0 = rest;
            Some(head)
        }
        fn u32(&mut self) -> Option<u32> { Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?)) }
        fn u64(&mut self) -> Option<u64> { Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?)) }
        fn string(&mut self) -> Option<String> {
            let n = self.u64()?;
            Some(String::from_utf8_lossy(self.take(n)?).into_owned())
        }
        /// A value of GGUF type `t`: a string or a list of strings, else skipped (null)
        fn value(&mut self, t: u32) -> Option<Value> {
            const SIZES: [u64; 13] = [1, 1, 2, 2, 4, 4, 4, 1, 0, 0, 8, 8, 8];
            match t {
                8 => Some(json!(self.string()?)),
                9 => {
                    let (item, n) = (self.u32()?, self.u64()?);
                    if item == 8 {
                        return (0..n).map(|_| self.string().map(Value::from)).collect::<Option<Vec<_>>>().map(Value::Array);
                    }
                    self.take(SIZES.get(item as usize).filter(|s| **s > 0)?.checked_mul(n)?)?;
                    Some(Value::Null)
                }
                _ => {
                    self.take(*SIZES.get(t as usize).filter(|s| **s > 0)?)?;
                    Some(Value::Null)
                }
            }
        }
    }
    let mut keys = serde_json::Map::new();
    let mut r = Reader(bytes);
    if r.take(4) != Some(b"GGUF".as_slice()) || r.u32().is_none() || r.u64().is_none() {
        return keys;
    }
    let Some(count) = r.u64() else { return keys };
    for _ in 0..count {
        let Some((key, t)) = r.string().zip(r.u32()) else { break };
        match r.value(t) {
            Some(Value::Null) => {}
            Some(v) => drop(keys.insert(key, v)),
            None => break,
        }
    }
    keys
}

/// speech.cpp's own keys of the GGUF at `url`: (speech_name, takes_language), or why it is not a
/// recognition model this speech.cpp runs
fn speech_keys(http: &Http, url: &str, repo: &str) -> Result<(String, bool), Refused> {
    let head = get(http, url, &[("range", format!("bytes=0-{}", GGUF_HEAD - 1))], GGUF_HEAD).map_err(|e| failed(e, repo))?;
    let keys = gguf_keys(&head);
    let version = |v: &str| v.split('.').map(|n| n.parse::<u64>().ok()).collect::<Option<Vec<u64>>>();
    let requires = keys.get("speech.requires").and_then(Value::as_str).and_then(version);
    let name = keys.get("general.name").and_then(Value::as_str).filter(|n| !n.is_empty());
    match (keys.get("speech.task").and_then(Value::as_str), requires, name) {
        (Some("recognition"), Some(requires), Some(name)) if requires.as_slice() <= SPEECH_CPP.as_slice() => {
            Ok((name.to_string(), keys.get("speech.language_use").and_then(Value::as_str) == Some("steers")))
        }
        (Some("recognition"), Some(requires), Some(_)) => Err(refused("unsupported", format!(
            "this GGUF needs speech.cpp {}, VRCT has {}", requires.iter().map(u64::to_string).collect::<Vec<_>>().join("."),
            SPEECH_CPP.map(|n| n.to_string()).join(".")))),
        _ => Err(refused("unsupported", "not a speech.cpp recognition model (its GGUF has no speech.task = recognition)")),
    }
}

/// Adds the model the person chose after `inspect` to the user's catalog (`root`): `answers` =
/// {repo, revision (the commit), kind, option (its key), id, languages, translator}. Nothing is
/// written unless every file got its SHA-256 and the entry passed the catalog's checks.
/// Answers (id, the kind to download it as).
pub fn add(http: &Http, hf: &str, root: &Path, answers: &Value) -> Result<(String, &'static str), Refused> {
    let text = |key: &str| answers[key].as_str().unwrap_or("").to_string();
    let (repo, revision) = parse_input(&format!("{}/tree/{}", text("repo"), text("revision")), hf)?;
    if hf_repo::commit(&repo, &revision, &revision).is_err() {
        return Err(refused("invalid_id", format!("{revision}: not a commit")));
    }
    let hub = Hub(http);
    let (info, commit) = info(&hub, hf, &repo, &revision)?;
    let tree = hf_repo::files(&hub, hf, &repo, &commit).map_err(|e| failed(e, &repo))?;
    let kinds = kinds(&hub, hf, &repo, &commit, &tree, &info)?;
    let chosen = kinds.iter().find(|k| k.kind == text("kind"))
        .and_then(|k| k.options.iter().find(|(key, _)| *key == text("option")).map(|(_, files)| (k.kind, files)));
    let Some((kind, files)) = chosen else { return Err(refused("invalid", format!("{repo}: no {} {}", text("kind"), text("option")))) };
    let files = hf_repo::hashed(&hub, hf, &repo, &commit, files).map_err(|e| failed(e, &repo))?;
    let mut entry = json!({
        "id": text("id"), "family": kind, "license": license(&info), "repo": repo, "revision": commit,
        "files": files.iter().map(|f| json!({"path": f.path, "size": f.size, "sha256": f.sha256})).collect::<Vec<_>>(),
        "languages": answers["languages"],
    });
    match kind {
        "ctranslate2" => {
            let base = weights::model(&text("translator")).filter(|m| m.family.kind() == "ctranslate2" && !weights::is_user_model(&m.id));
            let Some((base, tokenizer)) = base.and_then(|m| m.tokenizer.as_ref().map(|t| (m, t))) else {
                return Err(refused("invalid", "choose the built-in model whose languages and tokenizer it shares"));
            };
            entry["family"] = json!(base.family.name());
            entry["languages"] = json!(base.languages);
            entry["tokenizer"] = json!({"repo": tokenizer.repo, "revision": tokenizer.revision,
                "files": tokenizer.files.iter().map(|f| json!({"path": f.path, "size": f.size, "sha256": f.sha256})).collect::<Vec<_>>()});
        }
        "whisper" => drop(entry.as_object_mut().unwrap().remove("languages")),
        "speech" => {
            let url = weights::resolve_url(hf, &repo, &commit, &files[0].path);
            let (name, takes_language) = speech_keys(http, &url, &repo)?;
            entry["speech_name"] = json!(name);
            entry["takes_language"] = json!(takes_language);
        }
        _ => {}
    }
    let family = entry["family"].as_str().and_then(weights::Family::parse).map_or("", |f| f.kind());
    weights::add_user_model(root, entry).map_err(|e| refused("invalid", format!("{e:#}")))?;
    Ok((text("id"), family))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_repo_says_it_is_sensevoice_in_any_spelling() {
        for name in ["csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17", "FunAudioLLM/SenseVoiceSmall", "x/sense_voice", "[\"sensevoice\"]"] {
            assert!(super::says_sensevoice(name), "{name}");
        }
        assert!(!super::says_sensevoice("k2-fsa/sherpa-onnx-zipformer-ja"));
    }

    #[test]
    fn the_speech_cpp_version_is_the_one_fetched() {
        let version = super::SPEECH_CPP.map(|n| n.to_string()).join(".");
        assert!(include_str!("../../third_party.toml").contains(&format!("speech.cpp/releases/download/v{version}/")), "{version}");
    }
}
