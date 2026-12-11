//! Adding a model from Hugging Face (hf_models.rs) against recorded API answers (tests/hf: the
//! model info trimmed to the fields read, the trees and config.json files as Hugging Face sent them)
//! served by the mock; the small files' bodies are stand-ins of the recorded sizes.
mod support;

use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use support::Mock;
use vrct_backend::config::{Config, DeviceLists, Env};
use vrct_backend::hf_models::{add, gguf_keys, inspect, parse_input};
use vrct_backend::net::Http;
use vrct_backend::weights;

const HF: &str = "https://huggingface.co";

fn fixture(name: &str) -> Option<Vec<u8>> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/hf").join(name)).ok()
}

/// A GGUF header with these string, string-list and u32 keys
fn gguf(keys: &[(&str, Value)]) -> Vec<u8> {
    let string = |b: &mut Vec<u8>, s: &str| {
        b.extend((s.len() as u64).to_le_bytes());
        b.extend(s.as_bytes());
    };
    let mut b = b"GGUF".to_vec();
    b.extend(3u32.to_le_bytes());
    b.extend(0u64.to_le_bytes());
    b.extend((keys.len() as u64).to_le_bytes());
    for (key, value) in keys {
        string(&mut b, key);
        match value {
            Value::String(s) => {
                b.extend(8u32.to_le_bytes());
                string(&mut b, s);
            }
            Value::Array(items) => {
                b.extend(9u32.to_le_bytes());
                b.extend(8u32.to_le_bytes());
                b.extend((items.len() as u64).to_le_bytes());
                items.iter().for_each(|i| string(&mut b, i.as_str().unwrap()));
            }
            other => {
                b.extend(4u32.to_le_bytes());
                b.extend((other.as_u64().unwrap() as u32).to_le_bytes());
            }
        }
    }
    b
}

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
const OID: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// The repos made up here: (info, tree)
fn made_up(repo: &str) -> Option<(Value, Value)> {
    let lfs = |path: &str, size: u64| json!({"type": "file", "path": path, "size": size, "oid": "x", "lfs": {"oid": OID, "size": size}});
    let small = |path: &str, size: u64| json!({"type": "file", "path": path, "size": size, "oid": "x"});
    let onnx = json!([small("README.md", 10), lfs("model.onnx", 900_000_000), lfs("model.int8.onnx", 230_000_000), small("tokens.txt", 300)]);
    match repo {
        "example_SenseVoiceSmall-onnx" => Some((json!({"sha": SHA, "gated": false, "tags": ["onnx", "ja"], "cardData": {"language": ["ja", "en"]}}), onnx)),
        "example_asr-onnx" => Some((json!({"sha": SHA, "gated": false, "tags": ["onnx"]}), onnx)),
        "example_asr-GGUF" => Some((json!({"sha": SHA, "gated": false, "pipeline_tag": "automatic-speech-recognition", "cardData": {"language": "ja"}}),
                                    json!([lfs("asr-Q8_0.gguf", 600_000_000)]))),
        // transcribe.cpp's SenseVoice (ghostwriter-app's) and CrispASR's, which transcribe.cpp does not read
        "example_SenseVoiceSmall-gguf" => Some((json!({"sha": SHA, "gated": false, "tags": ["transcribe.cpp", "gguf", "sensevoice"],
                                                       "cardData": {"library_name": "transcribe.cpp", "language": ["ja", "en"]}}),
                                                json!([small("README.md", 10), lfs("SenseVoiceSmall-Q4_K_M.gguf", 146_000_000), lfs("SenseVoiceSmall-Q8_0.gguf", 253_000_000)]))),
        "example_sensevoice-small-GGUF" => Some((json!({"sha": SHA, "gated": false, "pipeline_tag": "automatic-speech-recognition",
                                                        "tags": ["ggml", "gguf", "sensevoice"], "cardData": {"library_name": "ggml"}}),
                                                 json!([lfs("sensevoice-small-q4_k.gguf", 129_000_000)]))),
        _ => None,
    }
}

fn gguf_header() -> Vec<u8> {
    gguf(&[("general.architecture", json!("fastconformer")), ("general.name", json!("Asr-ja")), ("general.languages", json!(["ja"])),
           ("speech.layout", json!(4)), ("speech.requires", json!("0.9.4")), ("speech.task", json!("recognition")),
           ("speech.language_use", json!("checked"))])
}

/// The mock Hub (every request of `Http::redirected` comes here); `offline`: the files fail with 500
fn hub(offline: Arc<AtomicBool>) -> Mock {
    Mock::start(Box::new(move |entry: &Value| {
        let url = entry["url"].as_str().unwrap();
        let path = url.strip_prefix(HF).unwrap().trim_start_matches('/');
        let ok = |body: Vec<u8>| (200, vec![], body);
        if let Some(rest) = path.strip_prefix("api/models/") {
            let parts: Vec<&str> = rest.splitn(4, '/').collect();
            let key = format!("{}_{}", parts[0], parts[1]);
            let field = if parts[2] == "revision" { 0 } else { 1 };
            if let Some(both) = made_up(&key) {
                return ok(serde_json::to_vec(if field == 0 { &both.0 } else { &both.1 }).unwrap());
            }
            return match fixture(&format!("{key}.{}.json", ["info", "tree"][field])) {
                Some(body) => ok(body),
                None => (401, vec![("x-error-message", "Invalid username or password.".into())], br#"{"error":"Invalid username or password."}"#.to_vec()),
            };
        }
        let parts: Vec<&str> = path.splitn(5, '/').collect();
        let (key, file) = (format!("{}_{}", parts[0], parts[1]), parts[4]);
        if offline.load(Ordering::SeqCst) {
            return (500, vec![], b"down".to_vec());
        }
        if file.ends_with(".gguf") {
            return ok(gguf_header());
        }
        if let Some(body) = fixture(&format!("{key}.{file}")) {
            return ok(body);
        }
        let tree: Value = serde_json::from_slice(&fixture(&format!("{key}.tree.json")).unwrap()).unwrap();
        let size = tree.as_array().unwrap().iter().find(|e| e["path"] == file).unwrap()["size"].as_u64().unwrap();
        ok(vec![b'x'; size as usize])
    }))
}

fn kinds(found: &Value) -> Vec<&str> {
    found["kinds"].as_array().unwrap().iter().map(|k| k["kind"].as_str().unwrap()).collect()
}

fn option_files(found: &Value, kind: usize, option: usize) -> Vec<&str> {
    found["kinds"][kind]["options"][option]["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect()
}

#[test]
fn repo_ids_and_urls_are_read_strictly() {
    let ok = |text: &str| parse_input(text, HF).map(|(repo, revision)| format!("{repo}@{revision}")).map_err(|r| r.reason);
    assert_eq!(ok("Systran/faster-whisper-tiny.en"), Ok("Systran/faster-whisper-tiny.en@main".into()));
    assert_eq!(ok(" https://huggingface.co/Parakeet-Inc/kanaria/ "), Ok("Parakeet-Inc/kanaria@main".into()));
    assert_eq!(ok("https://huggingface.co/pfnet/plamo-3-translate-0.8b-GGUF/tree/v1.0"), Ok("pfnet/plamo-3-translate-0.8b-GGUF@v1.0".into()));
    assert_eq!(parse_input("https://hf-mirror.com/a/b", "https://hf-mirror.com").unwrap().0, "a/b");
    for bad in ["", "kanaria", "a/b/c", "../b", "a/..", "a/b c", "a/-b", "a/b--c", "http://huggingface.co/a/b", "https://example.com/a/b",
                "a/b/tree/../main", "a/b/blob/main/x", "a/b?x=1", "a%2Fb/c", "a/b/tree/refs/pr/1"] {
        assert_eq!(ok(bad), Err("invalid_id"), "{bad:?}");
    }
}

#[test]
fn a_ctranslate2_whisper_repo_is_found_with_its_files_and_commit() {
    let mock = hub(Arc::default());
    let found = inspect(&Http::redirected(&mock.root).unwrap(), HF, "https://huggingface.co/Systran/faster-whisper-tiny.en").unwrap();
    assert_eq!(found["revision"], "0d3d19a32d3338f10357c0889762bd8d64bbdeba");
    assert_eq!(kinds(&found), ["whisper"]);
    assert_eq!(option_files(&found, 0, 0), ["config.json", "model.bin", "tokenizer.json", "vocabulary.txt"]);
    assert_eq!(found["kinds"][0]["options"][0]["size"], 2317 + 75537502 + 2128466 + 422309);
    assert_eq!((found["license"].as_str(), found["languages"].clone(), found["id"].as_str()), (Some("mit"), json!(["English"]), Some("faster-whisper-tiny.en")));
}

#[test]
fn a_translator_asks_for_the_built_in_model_whose_languages_and_tokenizer_it_shares() {
    let mock = hub(Arc::default());
    let found = inspect(&Http::redirected(&mock.root).unwrap(), HF, "JustFrederik/m2m_100_418m_ct2_int8").unwrap();
    assert_eq!(kinds(&found), ["ctranslate2"]);
    let translators: Vec<&str> = found["translators"].as_array().unwrap().iter().map(|t| t.as_str().unwrap()).collect();
    assert!(translators.contains(&"m2m100_418M-ct2-int8") && translators.contains(&"nllb-200-distilled-600M-ct2-int8"), "{translators:?}");
}

#[test]
fn a_gguf_repo_is_an_llm_or_speech_model_one_file_each_its_pipeline_first() {
    let mock = hub(Arc::default());
    let http = Http::redirected(&mock.root).unwrap();
    let plamo = inspect(&http, HF, "pfnet/plamo-3-translate-0.8b-GGUF").unwrap();
    assert_eq!((kinds(&plamo), plamo["license"].as_str(), plamo["license_name"].as_str()), (vec!["llm", "speech"], Some("other"), Some("plamo-community-license")));
    let options: Vec<&str> = plamo["kinds"][0]["options"].as_array().unwrap().iter().map(|o| o["key"].as_str().unwrap()).collect();
    assert_eq!(options, ["plamo-3-translate-0.8b-Q2_K.gguf", "plamo-3-translate-0.8b-Q3_K_M.gguf", "plamo-3-translate-0.8b-Q4_0.gguf",
                         "plamo-3-translate-0.8b-Q4_K_M.gguf"]);
    assert_eq!(option_files(&plamo, 0, 3), ["plamo-3-translate-0.8b-Q4_K_M.gguf", "chat_template.jinja"]);
    assert_eq!(option_files(&plamo, 1, 3), ["plamo-3-translate-0.8b-Q4_K_M.gguf"]);
    assert!(plamo["languages"].as_array().unwrap().len() > 30 && plamo["languages"][0] == "Arabic");
    assert_eq!(kinds(&inspect(&http, HF, "example/asr-GGUF").unwrap()), ["speech", "llm"]);
}

#[test]
fn an_onnx_repo_is_a_transducer_or_sensevoice_when_it_says_so() {
    let mock = hub(Arc::default());
    let http = Http::redirected(&mock.root).unwrap();
    let kanaria = inspect(&http, HF, "Parakeet-Inc/kanaria").unwrap();
    assert_eq!((kinds(&kanaria), kanaria["languages"].clone()), (vec!["transducer"], json!(["Japanese"])));
    assert_eq!(kanaria["kinds"][0]["options"].as_array().unwrap().len(), 2);
    assert_eq!(option_files(&kanaria, 0, 1), ["onnx/v1_0/encoder.q8.onnx", "onnx/v1_0/decoder.onnx", "onnx/v1_0/joiner.onnx",
                                              "onnx/v1_0/model.json", "onnx/v1_0/tokens.txt"]);
    let sensevoice = inspect(&http, HF, "example/SenseVoiceSmall-onnx").unwrap();
    assert_eq!(kinds(&sensevoice), ["sensevoice"]);
    assert_eq!(option_files(&sensevoice, 0, 1), ["model.int8.onnx", "tokens.txt"]);
    let gguf = inspect(&http, HF, "example/SenseVoiceSmall-gguf").unwrap();
    assert_eq!((kinds(&gguf), option_files(&gguf, 0, 0)), (vec!["sensevoice"], vec!["SenseVoiceSmall-Q4_K_M.gguf"]));
    assert_eq!(kinds(&inspect(&http, HF, "example/sensevoice-small-GGUF").unwrap()), ["speech", "llm"]);
    let unknown = inspect(&http, HF, "example/asr-onnx").unwrap_err();
    assert_eq!(unknown.reason, "unsupported");
    assert!(unknown.detail.contains("transducer") && unknown.detail.contains("SenseVoice"), "{}", unknown.detail);
}

#[test]
fn pytorch_only_gated_and_missing_repos_are_refused_with_their_reason() {
    let mock = hub(Arc::default());
    let http = Http::redirected(&mock.root).unwrap();
    let refused = |text: &str| inspect(&http, HF, text).unwrap_err();
    let sensevoice = refused("FunAudioLLM/SenseVoiceSmall");
    assert_eq!(sensevoice.reason, "pytorch_only");
    assert!(sensevoice.detail.contains("does not convert"), "{}", sensevoice.detail);
    assert_eq!(refused("meta-llama/Llama-3.2-1B").reason, "gated");
    assert_eq!(refused("nobody-zz9/nothing").reason, "not_found");
    assert_eq!(refused("not a repo").reason, "invalid_id");
}

#[test]
fn a_gguf_header_gives_its_string_keys_up_to_where_it_was_cut() {
    let header = gguf_header();
    let keys = gguf_keys(&header);
    assert_eq!((keys["general.name"].as_str(), keys["speech.requires"].as_str(), &keys["general.languages"]), (Some("Asr-ja"), Some("0.9.4"), &json!(["ja"])));
    assert!(!keys.contains_key("speech.layout"));
    let cut = gguf_keys(&header[..header.len() - 3]);
    assert!(cut.contains_key("speech.task") && !cut.contains_key("speech.language_use"));
    assert!(gguf_keys(b"PK\x03\x04").is_empty());
}

fn new_config(root: &std::path::Path) -> Config {
    let config = Config::new(Env {
        path_local: root.to_path_buf(),
        compute_devices: vec![json!({"device": "cpu", "device_index": 0, "device_name": "cpu"})],
        default_mic: ("NoHost".into(), "NoDevice".into()),
        default_speaker: "NoDevice".into(),
        devices: Arc::new(DeviceLists::default),
        transcription_lang: serde_json::from_str(include_str!("../../data/transcription_languages.json")).unwrap(),
        new_token: || "token".into(),
    });
    config.load();
    config
}

/// One test: the catalog is one for the process
#[test]
fn an_added_model_is_selectable_at_once_a_failed_add_changes_nothing_and_a_removed_one_falls_back() {
    let offline = Arc::new(AtomicBool::new(false));
    let mock = hub(offline.clone());
    let http = Http::redirected(&mock.root).unwrap();
    let root = std::env::temp_dir().join(format!("vrct-hf-models-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let user = root.join(weights::USER_CATALOG);
    weights::load_user_catalog(&root);
    let config = new_config(&root);
    let tiny = json!({"repo": "Systran/faster-whisper-tiny.en", "revision": "0d3d19a32d3338f10357c0889762bd8d64bbdeba", "kind": "whisper",
                      "option": "", "id": "tiny.en-custom"});

    // a failed add: a file not fetched, an id taken, an option not offered, the user's file not JSON
    offline.store(true, Ordering::SeqCst);
    assert_eq!(add(&http, HF, &root, &tiny).unwrap_err().reason, "network");
    offline.store(false, Ordering::SeqCst);
    let mut taken = tiny.clone();
    taken["id"] = json!("base");
    assert_eq!(add(&http, HF, &root, &taken).unwrap_err().reason, "invalid");
    let mut other = tiny.clone();
    other["option"] = json!("model.bin");
    assert_eq!(add(&http, HF, &root, &other).unwrap_err().reason, "invalid");
    assert!(!user.exists() && weights::model("tiny.en-custom").is_none());
    std::fs::write(&user, "{ not json").unwrap();
    assert_eq!(add(&http, HF, &root, &tiny).unwrap_err().reason, "invalid");
    assert_eq!(std::fs::read_to_string(&user).unwrap(), "{ not json");
    std::fs::remove_file(&user).unwrap();

    // added: in the catalog and selectable without a restart
    assert_eq!(add(&http, HF, &root, &tiny).unwrap(), ("tiny.en-custom".into(), "whisper"));
    let m = weights::model("tiny.en-custom").unwrap();
    assert_eq!((m.weights.revision.as_str(), m.weights.files.len(), m.local), ("0d3d19a32d3338f10357c0889762bd8d64bbdeba", 4, false));
    assert_eq!(m.weights.files[1].sha256, "1a5afae06a4db91c975c9a9d78be5cc110ee4ea022ad57d55492e4550e936b2a", "model.bin's LFS oid");
    config.refresh_models();
    config.set("WHISPER_WEIGHT_TYPE", json!("tiny.en-custom")).unwrap();
    assert_eq!(config.get("SELECTABLE_WHISPER_WEIGHT_TYPE_DICT")["tiny.en-custom"], false);

    // the new families: added and downloadable; the ONNX transducer selectable as the local
    // recognition model (Whisper's list), the llm as the local translation model (CTranslate2's)
    let kanaria = json!({"repo": "Parakeet-Inc/kanaria", "revision": "f3a3e7d8d36931e281bebc41764d705b64895339", "kind": "transducer",
                         "option": "onnx/v1_0/encoder.q8.onnx", "id": "kanaria-q8", "languages": ["Japanese"]});
    assert_eq!(add(&http, HF, &root, &kanaria).unwrap(), ("kanaria-q8".into(), "transducer"));
    let plamo = json!({"repo": "pfnet/plamo-3-translate-0.8b-GGUF", "revision": "437115d67f543bcf630eac1cdc0735f8cdee4b2e", "kind": "llm",
                       "option": "plamo-3-translate-0.8b-Q4_K_M.gguf", "id": "plamo-3-translate-q4km", "languages": ["Japanese", "English"]});
    assert_eq!(add(&http, HF, &root, &plamo).unwrap(), ("plamo-3-translate-q4km".into(), "llm"));
    let speech = json!({"repo": "example/asr-GGUF", "revision": SHA, "kind": "speech", "option": "asr-Q8_0.gguf", "id": "asr-ja", "languages": ["Japanese"]});
    assert_eq!(add(&http, HF, &root, &speech).unwrap(), ("asr-ja".into(), "speech"));
    let asr = weights::speech_model("asr-ja").unwrap();
    assert_eq!((asr.speech_name.as_deref(), asr.takes_language), (Some("Asr-ja"), false));
    config.refresh_models();
    assert_eq!(weights::model("kanaria-q8").unwrap().family.setting(), "whisper");
    config.set("WHISPER_WEIGHT_TYPE", json!("kanaria-q8")).unwrap();
    assert_eq!(config.get("SELECTABLE_WHISPER_WEIGHT_TYPE_DICT")["kanaria-q8"], false);
    let id = "plamo-3-translate-q4km";
    // its languages are PLaMo 3 Translate's (languages.yml), not its entry's
    assert_eq!(weights::languages_key(id), "plamo");
    config.set("CTRANSLATE2_WEIGHT_TYPE", json!(id)).unwrap();
    assert_eq!(config.get("SELECTABLE_CTRANSLATE2_WEIGHT_TYPE_DICT")[id], false);
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&user).unwrap()).unwrap();
    assert_eq!(saved["models"].as_array().unwrap().len(), 4);

    // removed: gone from the catalog, not selectable, a saved selection falls back
    config.set("WHISPER_WEIGHT_TYPE", json!("base")).unwrap();
    assert!(weights::remove_user_model(&root, "tiny.en-custom").unwrap());
    assert!(!weights::remove_user_model(&root, "tiny.en-custom").unwrap());
    config.refresh_models();
    assert!(weights::model("tiny.en-custom").is_none() && config.set("WHISPER_WEIGHT_TYPE", json!("tiny.en-custom")).is_err());
    std::fs::write(root.join("config.json"), r#"{"WHISPER_WEIGHT_TYPE": "tiny.en-custom"}"#).unwrap();
    assert_ne!(new_config(&root).get_str("WHISPER_WEIGHT_TYPE"), "tiny.en-custom");
    let _ = std::fs::remove_dir_all(&root);
}
