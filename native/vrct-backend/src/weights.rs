//! Weight files: the models of the catalog (native/data/model_catalog.json), their download from
//! Hugging Face (or a mirror, HF_ENDPOINT) checked file by file against the catalog's SHA-256 and
//! resumed from a `.part`, and the verified marker (utils.py isWeightVerifiedCache /
//! writeWeightVerifiedCache), whose format v3.6.x already wrote.
//!
//! No Hugging Face token is sent (the Python backend's huggingface_hub sent a stored one implicitly;
//! these repos are public).
use crate::net::{DownloadError, Http};
use anyhow::{bail, Result};
use serde_json::{json, Map, Value};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, UNIX_EPOCH};

pub const MARKER: &str = ".weight_verified.json";
const ATTEMPTS: u32 = 3;
/// Multiplied by the attempt number (2 s, 4 s)
const BACKOFF: Duration = Duration::from_secs(2);

// --------------------------------------------------------------------------------- the catalog

/// The models VRCT has checked (native/data/model_catalog.json, `cargo xtask model-catalog-files`):
/// each at a fixed commit, with every file's size and SHA-256. Nothing else is downloaded but the
/// user's own entries (USER_CATALOG), held to the same rules.
const CATALOG: &str = include_str!("../../data/model_catalog.json");

/// What a model is: the settings and folder it belongs to and the tokenizer it is read with
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Family {
    Whisper,
    M2m100,
    Nllb,
    /// speech.cpp's GGUF models
    Speech,
    /// ONNX RNN-T transducers (an encoder, a decoder, a joiner and tokens.txt)
    Transducer,
    /// llama.cpp's GGUF models (translation)
    Llm,
    /// SenseVoice in ONNX (one .onnx and tokens.txt), or as one transcribe.cpp .gguf
    SenseVoice,
}

impl Family {
    /// The weights folder (`weights/<kind>/<id>`) and the download's routes (`download_<kind>_weight`)
    pub fn kind(self) -> &'static str {
        match self {
            Family::Whisper => "whisper",
            Family::Speech => "speech",
            Family::M2m100 | Family::Nllb => "ctranslate2",
            Family::Transducer => "transducer",
            Family::Llm => "llm",
            Family::SenseVoice => "sensevoice",
        }
    }

    /// The family of a catalog entry's `family`
    pub fn parse(name: &str) -> Option<Family> {
        [Family::Whisper, Family::M2m100, Family::Nllb, Family::Speech, Family::Transducer, Family::Llm, Family::SenseVoice]
            .into_iter().find(|f| f.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Family::Whisper => "whisper",
            Family::M2m100 => "m2m100",
            Family::Nllb => "nllb",
            Family::Speech => "speech",
            Family::Transducer => "transducer",
            Family::Llm => "llm",
            Family::SenseVoice => "sensevoice",
        }
    }

    /// The settings' kind (`<KIND>_WEIGHT_TYPE`, SELECTABLE_<KIND>_WEIGHT_TYPE_LIST/DICT): the ONNX
    /// speech models are local recognition models as Whisper's are, selected by WHISPER_WEIGHT_TYPE;
    /// the llm models local translation models as CTranslate2's are, selected by CTRANSLATE2_WEIGHT_TYPE
    pub fn setting(self) -> &'static str {
        match self {
            Family::Transducer | Family::SenseVoice => "whisper",
            Family::Llm => "ctranslate2",
            _ => self.kind(),
        }
    }
}

#[derive(Debug)]
pub struct CatalogFile {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug)]
pub struct CatalogRepo {
    pub repo: String,
    /// a commit (40 hex digits)
    pub revision: String,
    pub files: Vec<CatalogFile>,
}

#[derive(Debug)]
pub struct CatalogModel {
    /// the weight type: the settings' value, the folder's name and the push's weight_type
    pub id: String,
    pub family: Family,
    /// CTranslate2: the key of languages.yml["CTranslate2"]
    pub languages: Option<String>,
    /// speech.cpp, transducer, llm: the VRCT languages (names of transcription_languages.json) it handles
    pub speech_languages: Vec<String>,
    /// speech.cpp: the name its server knows the model by (GGUF's own: a request must carry it, /v1/models lists it)
    pub speech_name: Option<String>,
    /// speech.cpp: the model takes a `language` (the Whisper column's code of the one candidate language); Haas-ja refuses it
    pub takes_language: bool,
    pub license: String,
    /// never downloaded: the user puts its folder (or a link to it) at `weights/<kind>/<id>`; no
    /// revision, the repos optional but the tokenizer's (its folder's name), the SHA-256s optional
    pub local: bool,
    pub weights: CatalogRepo,
    /// CTranslate2: the tokenizer, kept in the Hugging Face cache layout under `tokenizer/`
    pub tokenizer: Option<CatalogRepo>,
}

impl CatalogModel {
    /// The bytes of every file, the tokenizer's too
    pub fn size(&self) -> u64 {
        self.weights.files.iter().chain(self.tokenizer.iter().flat_map(|t| &t.files)).map(|f| f.size).sum()
    }

    /// `<root>/weights/<kind>/<id>`
    pub fn dir(&self, root: &Path) -> PathBuf {
        root.join("weights").join(self.family.kind()).join(&self.id)
    }
}

/// A file path of the catalog: plain names under the folder only, no pickles (only model.bin of the
/// .bin files, which is CTranslate2's own format)
fn safe_path(path: &str) -> bool {
    let p = Path::new(path);
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let pickle = ["pt", "pth", "pkl", "pickle", "ckpt"].contains(&ext.as_str()) || (ext == "bin" && path != "model.bin");
    !path.is_empty() && !path.contains([':', '\\']) && !pickle && p.components().all(|c| matches!(c, Component::Normal(_)))
}

fn hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `local`: not downloaded, so no revision (one given is not used) and the repo and SHA-256s optional
fn parse_repo(v: &Value, local: bool) -> Result<CatalogRepo> {
    let str_of = |key: &str| v[key].as_str().map(String::from).ok_or_else(|| anyhow::anyhow!("no {key}"));
    let repo = if local && v["repo"].is_null() { String::new() } else { str_of("repo")? };
    let revision = if local { String::new() } else { str_of("revision")? };
    let name_ok = |s: &str| !s.is_empty() && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    if !(local && repo.is_empty()) && (repo.split('/').count() != 2 || !repo.split('/').all(name_ok)) {
        bail!("bad repo {repo}");
    }
    if !local && !hex(&revision, 40) {
        bail!("{repo}: revision {revision} is not a commit");
    }
    let name = if repo.is_empty() { "files" } else { repo.as_str() };
    let mut files = vec![];
    for f in v["files"].as_array().into_iter().flatten() {
        let file = CatalogFile {
            path: f["path"].as_str().unwrap_or("").to_string(),
            size: f["size"].as_u64().unwrap_or(0),
            sha256: f["sha256"].as_str().unwrap_or("").to_string(),
        };
        if !safe_path(&file.path) || file.size == 0 || !(hex(&file.sha256, 64) || local && file.sha256.is_empty()) {
            bail!("{name}: bad file {f}");
        }
        if files.iter().any(|g: &CatalogFile| g.path == file.path) {
            bail!("{name}: {} twice", file.path);
        }
        files.push(file);
    }
    if files.is_empty() {
        bail!("{name}: no files");
    }
    Ok(CatalogRepo { repo, revision, files })
}

/// transcription_languages.json: {VRCT language: {region: {engine: code}}}
pub fn transcription_languages() -> &'static Value {
    static LANGUAGES: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    LANGUAGES.get_or_init(|| serde_json::from_str(include_str!("../../data/transcription_languages.json")).expect("transcription_languages.json"))
}

/// A name of transcription_languages.json
fn known_language(name: &str) -> bool {
    transcription_languages().get(name).is_some()
}

/// A key of languages.yml["CTranslate2"] (the languages a CTranslate2 model translates)
fn known_languages_key(key: &str) -> bool {
    static LANGUAGES: std::sync::OnceLock<serde_yaml::Value> = std::sync::OnceLock::new();
    LANGUAGES.get_or_init(|| serde_yaml::from_str(include_str!("../../data/translation_settings/languages/languages.yml")).expect("languages.yml"))
        ["CTranslate2"][key]["source"].is_mapping()
}

/// One entry of a catalog, checked: only what the loaders read (faster-whisper's and CTranslate2's
/// model.bin with their tokenizers, speech.cpp's GGUF), files under its folder only
fn parse_model(m: &Value) -> Result<CatalogModel> {
    let id = m["id"].as_str().unwrap_or("").to_string();
    let id_ok = !id.is_empty() && !id.starts_with('.') && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    if !id_ok {
        bail!("bad id {id:?}");
    }
    let Some(family) = m["family"].as_str().and_then(Family::parse) else {
        bail!("{id}: unknown family {:?} (whisper, m2m100, nllb, speech, transducer, llm or sensevoice)", m["family"].as_str().unwrap_or_default());
    };
    let listed = matches!(family, Family::Speech | Family::Transducer | Family::Llm | Family::SenseVoice);
    let local = match &m["local"] {
        Value::Null => false,
        Value::Bool(b) => *b,
        _ => bail!("{id}: local is a boolean"),
    };
    let languages = m["languages"].as_str().map(String::from);
    let takes_language = match &m["takes_language"] {
        Value::Null => false,
        Value::Bool(b) if family == Family::Speech => *b,
        _ => bail!("{id}: takes_language is a boolean of speech.cpp models"),
    };
    let (speech_languages, speech_name) = if listed {
        let list = m["languages"].as_array().filter(|a| !a.is_empty());
        let names: Option<Vec<String>> = list.and_then(|a| a.iter().map(|n| n.as_str().filter(|n| known_language(n)).map(String::from)).collect());
        let name = m["speech_name"].as_str().filter(|n| !n.is_empty()).map(String::from);
        match (names, name) {
            (Some(names), name) if name.is_some() == (family == Family::Speech) => (names, name),
            _ => bail!("{id}: {} models have languages (names of transcription_languages.json){}", family.name(),
                       if family == Family::Speech { " and a speech_name" } else { ", no speech_name" }),
        }
    } else {
        (vec![], None)
    };
    let tokenizer = if m["tokenizer"].is_null() { None } else { Some(parse_repo(&m["tokenizer"], local).map_err(|e| e.context(id.clone()))?) };
    let ct2 = family.kind() == "ctranslate2";
    if (languages.is_some(), tokenizer.is_some()) != (ct2, ct2) {
        bail!("{id}: CTranslate2 models (only) have languages and a tokenizer");
    }
    if let Some(key) = languages.as_deref().filter(|k| !known_languages_key(k)) {
        bail!("{id}: languages {key:?} is not a CTranslate2 key of languages.yml");
    }
    // the files Ct2Translator's tokenizers read, in the snapshot named by the repo
    let needs: &[&str] = if family == Family::M2m100 { &["sentencepiece.bpe.model", "vocab.json"] } else { &["tokenizer.json"] };
    if let Some(t) = &tokenizer {
        if t.repo.is_empty() || !needs.iter().all(|n| t.files.iter().any(|f| f.path == *n)) {
            bail!("{id}: the tokenizer of a {} model names its repo and has {}", family.name(), needs.join(" and "));
        }
    }
    let weights = parse_repo(m, local).map_err(|e| e.context(id.clone()))?;
    let named = |end: &str| weights.files.iter().filter(|f| f.path.ends_with(end)).count();
    match family {
        Family::Speech if !weights.files[0].path.ends_with(".gguf") => bail!("{id}: the first file of a speech.cpp model is its .gguf"),
        Family::Llm if !weights.files[0].path.ends_with(".gguf") || named(".gguf") != 1 => {
            bail!("{id}: an llm model has one .gguf, its first file")
        }
        Family::Transducer | Family::SenseVoice => {
            // by file name (the files keep the repo's folders)
            let part = |kind: &str| weights.files.iter().filter(|f| {
                let name = f.path.rsplit('/').next().unwrap_or("");
                name.ends_with(".onnx") && name.contains(kind)
            }).count();
            let tokens = weights.files.iter().filter(|f| f.path == "tokens.txt" || f.path.ends_with("/tokens.txt")).count();
            if family == Family::SenseVoice && (named(".onnx"), tokens) != (1, 1) && (named(".gguf"), weights.files.len()) != (1, 1) {
                bail!("{id}: a sensevoice model has one .onnx and one tokens.txt, or one .gguf alone");
            }
            if family == Family::Transducer && (part("encoder"), part("decoder"), part("joiner"), tokens, named(".onnx")) != (1, 1, 1, 1, 3) {
                bail!("{id}: a transducer has one encoder, decoder and joiner .onnx and one tokens.txt");
            }
        }
        Family::Whisper | Family::M2m100 | Family::Nllb if !weights.files.iter().any(|f| f.path == "model.bin") => {
            bail!("{id}: a {} model is in CTranslate2's format (model.bin)", family.name())
        }
        _ => {}
    }
    Ok(CatalogModel {
        license: m["license"].as_str().unwrap_or("").to_string(),
        id,
        family,
        languages,
        speech_languages,
        speech_name,
        takes_language,
        local,
        weights,
        tokenizer,
    })
}

/// model_catalog.json, every entry checked (a bad one is refused, not skipped)
pub fn parse_catalog(text: &str) -> Result<Vec<CatalogModel>> {
    let v: Value = serde_json::from_str(text)?;
    if v["version"] != 1 {
        bail!("catalog version {}", v["version"]);
    }
    let mut models: Vec<CatalogModel> = vec![];
    for m in v["models"].as_array().into_iter().flatten() {
        let model = parse_model(m)?;
        if models.iter().any(|o| o.id == model.id) {
            bail!("repeated id {:?}", model.id);
        }
        models.push(model);
    }
    Ok(models)
}

/// The user's catalog, beside config.json (see docs/custom_models.md)
pub const USER_CATALOG: &str = "model_catalog.user.json";

/// `models` (the built-in catalog) then the entries of a user's catalog `text` that pass
/// parse_model and take an id not there yet. A file that does not parse adds nothing; each
/// problem is told (the entry's id and why), none stops anything.
pub fn with_user_models(mut models: Vec<CatalogModel>, text: &str) -> (Vec<CatalogModel>, Vec<String>) {
    let v: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => return (models, vec![format!("ignored, not JSON: {e}")]),
    };
    let Some(entries) = v["models"].as_array().filter(|_| v["version"] == 1) else {
        return (models, vec![r#"ignored, not {"version": 1, "models": [...]}"#.to_string()]);
    };
    let built_in = models.len();
    let mut problems = vec![];
    for entry in entries {
        let id = entry["id"].as_str().unwrap_or("");
        match parse_model(entry) {
            Ok(m) if models[..built_in].iter().any(|o| o.id == m.id) => problems.push(format!("entry {id:?} skipped: a built-in model has this id")),
            Ok(m) if models.iter().any(|o| o.id == m.id) => problems.push(format!("entry {id:?} skipped: an earlier entry has this id")),
            Ok(m) => models.push(m),
            Err(e) => problems.push(format!("entry {id:?} skipped: {e:#}")),
        }
    }
    (models, problems)
}

/// The catalog as last read. shortcut: each reload leaks the catalog before it (a few KB per added
/// or removed model), so every `&'static` handed out stays good; an Arc if reloads ever get frequent.
static MODELS: std::sync::RwLock<Option<&'static [CatalogModel]>> = std::sync::RwLock::new(None);

/// (Re)reads the user's models (`root`/model_catalog.user.json) into the catalog: at start, before
/// the catalog is read, and after the Models page adds or removes one. No file: the built-in models
/// only; a problem is logged (error.log and the log stream) and the built-in models stay.
pub fn load_user_catalog(root: &Path) {
    let path = root.join(USER_CATALOG);
    let tell = |problem: &str| {
        let message = format!("{}: {problem}", path.display());
        crate::logs::error("custom models", &message);
        crate::ipc::print_log("Custom model catalog", &json!(message));
    };
    let built_in = parse_catalog(CATALOG).expect("model_catalog.json");
    let n = built_in.len();
    let models = match std::fs::read_to_string(&path) {
        Ok(text) => {
            let (models, problems) = with_user_models(built_in, &text);
            problems.iter().for_each(|p| tell(p));
            let added: Vec<&str> = models[n..].iter().map(|m| m.id.as_str()).collect();
            crate::ipc::print_log("Custom model catalog", &json!(format!("{}: added {added:?}", path.display())));
            models
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => built_in,
        Err(e) => {
            tell(&format!("ignored, not read: {e}"));
            built_in
        }
    };
    *MODELS.write().unwrap() = Some(Box::leak(models.into_boxed_slice()));
}

pub fn catalog() -> &'static [CatalogModel] {
    if let Some(models) = *MODELS.read().unwrap() {
        return models;
    }
    MODELS.write().unwrap().get_or_insert_with(|| Box::leak(parse_catalog(CATALOG).expect("model_catalog.json").into_boxed_slice()))
}

/// The user's catalog as JSON, `{"version": 1, "models": []}` when there is none; a file that is not
/// one is an error (never written over)
fn read_user_catalog(path: &Path) -> Result<Value> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(json!({"version": 1, "models": []})),
        Err(e) => bail!("{}: {e}", path.display()),
    };
    let v: Value = serde_json::from_str(&text).map_err(|e| anyhow::anyhow!("{}: not JSON: {e}", path.display()))?;
    if v["version"] != 1 || !v["models"].is_array() {
        bail!(r#"{}: not {{"version": 1, "models": [...]}}"#, path.display());
    }
    Ok(v)
}

/// Held while the user's catalog is read, changed and written (two adds at once keep both)
static EDIT: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// `v` into the user's catalog through a file beside it (a failed write leaves the old one), then reloaded
fn write_user_catalog(root: &Path, v: &Value) -> Result<()> {
    let path = root.join(USER_CATALOG);
    let temp = root.join(format!("{USER_CATALOG}.tmp"));
    std::fs::write(&temp, serde_json::to_string_pretty(v)? + "\n")?;
    std::fs::rename(&temp, &path)?;
    load_user_catalog(root);
    Ok(())
}

/// Adds `entry` to the user's catalog (`root`) and reloads it: only an entry parse_model takes,
/// with an id no model has. Any error leaves the file as it was.
pub fn add_user_model(root: &Path, entry: Value) -> Result<()> {
    let _edit = EDIT.lock().unwrap_or_else(|e| e.into_inner());
    let m = parse_model(&entry)?;
    if model(&m.id).is_some() {
        bail!("a model has the id {:?}", m.id);
    }
    let mut v = read_user_catalog(&root.join(USER_CATALOG))?;
    v["models"].as_array_mut().unwrap().push(entry);
    write_user_catalog(root, &v)
}

/// Takes the entries `id` out of the user's catalog (`root`) and reloads it: false when it has none
pub fn remove_user_model(root: &Path, id: &str) -> Result<bool> {
    let _edit = EDIT.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = read_user_catalog(&root.join(USER_CATALOG))?;
    let models = v["models"].as_array_mut().unwrap();
    let before = models.len();
    models.retain(|m| m["id"] != id);
    if models.len() == before {
        return Ok(false);
    }
    write_user_catalog(root, &v)?;
    Ok(true)
}

/// A model of the user's catalog (not a built-in one)
pub fn is_user_model(id: &str) -> bool {
    static BUILT_IN: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    let built_in = BUILT_IN.get_or_init(|| parse_catalog(CATALOG).expect("model_catalog.json").into_iter().map(|m| m.id).collect());
    model(id).is_some() && !built_in.iter().any(|b| b == id)
}

/// The catalog's model `id`
pub fn model(id: &str) -> Option<&'static CatalogModel> {
    catalog().iter().find(|m| m.id == id)
}

/// The catalog's speech.cpp model `id`
pub fn speech_model(id: &str) -> Option<&'static CatalogModel> {
    model(id).filter(|m| m.family == Family::Speech)
}

/// The catalog's CTranslate2 model `id`
pub fn ctranslate2_model(id: &str) -> Result<&'static CatalogModel> {
    model(id).filter(|m| m.family.kind() == "ctranslate2").ok_or_else(|| anyhow::anyhow!("unknown weight type {id}"))
}

/// The key of languages.yml["CTranslate2"] for a weight type (a name not in the catalog as it is);
/// an llm model's is "plamo": PLaMo's codes serve every llm model (a chat model is told the target by
/// VRCT's name, translate::llama, and has only the languages its entry lists, app::model)
pub fn languages_key(weight_type: &str) -> &str {
    match model(weight_type) {
        Some(m) if m.family == Family::Llm => "plamo",
        m => m.and_then(|m| m.languages.as_deref()).unwrap_or(weight_type),
    }
}

// ------------------------------------------------------------------------ the verified marker

/// {relative path: {size, mtime}} of the files under `root`, mtime as Python's round(st_mtime, 3)
fn file_stats(root: &Path) -> Map<String, Value> {
    fn walk(root: &Path, dir: &Path, out: &mut Map<String, Value>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut dirs = vec![];
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { continue };
            // os.walk lists a linked directory but does not go into it
            if kind.is_dir() || (kind.is_symlink() && path.is_dir()) {
                if kind.is_dir() {
                    dirs.push(path);
                }
                continue;
            }
            if entry.file_name() == MARKER {
                continue;
            }
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            let Some(mtime) = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()) else { continue };
            // st_mtime is sec + nsec * 1e-9; "{:.3}" rounds the exact value half to even, as round() does
            let mtime = mtime.as_secs() as f64 + mtime.subsec_nanos() as f64 * 1e-9;
            let mtime: f64 = format!("{mtime:.3}").parse().unwrap();
            let rel = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            out.insert(rel, json!({"size": meta.len(), "mtime": mtime}));
        }
        for d in dirs {
            walk(root, &d, out);
        }
    }
    let mut out = Map::new();
    walk(root, root, &mut out);
    out
}

/// The files under `root` are the ones recorded when they last loaded (same set, sizes and mtimes)
pub fn is_verified(root: &Path) -> bool {
    let Ok(text) = std::fs::read(root.join(MARKER)) else { return false };
    let Ok(marker) = serde_json::from_slice::<Value>(&text) else { return false };
    let Some(recorded) = marker.get("verified_files").and_then(Value::as_object).filter(|r| !r.is_empty()) else {
        return false;
    };
    let current = file_stats(root);
    // compared as numbers: Python reads 1700000000.0 and 1700000000 as equal
    let same = |a: &Value, b: &Value| ["size", "mtime"].iter().all(|k| {
        a.get(k).and_then(Value::as_f64).is_some_and(|x| b.get(k).and_then(Value::as_f64) == Some(x))
    }) && a.as_object().map(|o| o.len()) == b.as_object().map(|o| o.len());
    current.len() == recorded.len() && current.iter().all(|(k, v)| recorded.get(k).is_some_and(|r| same(v, r)))
}

pub fn write_verified(root: &Path) {
    let stats = file_stats(root);
    if !stats.is_empty() {
        let _ = std::fs::write(root.join(MARKER), serde_json::to_vec(&json!({"verified_files": stats})).unwrap());
    }
}

/// A speech.cpp model is there: every file of the catalog at its size (a download cut short is not
/// one; the SHA-256 is checked when it comes) and each .gguf starting with "GGUF"
pub fn speech_loads(m: &CatalogModel, dir: &Path) -> bool {
    m.weights.files.iter().all(|f| {
        let path = f.path.split('/').fold(dir.to_path_buf(), |p, part| p.join(part));
        let mut magic = [0u8; 4];
        size_of(&path) == f.size
            && (!f.path.ends_with(".gguf") || std::fs::File::open(&path).and_then(|mut file| file.read_exact(&mut magic)).is_ok() && &magic == b"GGUF")
    })
}

/// A local model's files are there (nothing downloaded and checked them): each of its entry at its
/// size and SHA-256 (when given), the tokenizer's in its snapshot. Any other model: true.
pub fn local_files_ok(m: &CatalogModel, dir: &Path) -> bool {
    if !m.local {
        return true;
    }
    let mut sets = vec![(&m.weights, dir.to_path_buf())];
    if let Some(t) = &m.tokenizer {
        let Ok(snapshot) = crate::hf_cache::snapshot_dir(&dir.join("tokenizer"), &t.repo) else { return false };
        sets.push((t, snapshot));
    }
    sets.iter().all(|(repo, base)| repo.files.iter().all(|f| {
        let path = f.path.split('/').fold(base.clone(), |p, part| p.join(part));
        size_of(&path) == f.size && (f.sha256.is_empty() || sha256_of(&path).is_ok_and(|h| h == f.sha256))
    }))
}

/// checkWhisperWeight / checkCTranslate2Weight: the marker, else whether the model loads (then the marker is written)
pub fn check(path: &Path, loads: &dyn Fn(&Path) -> bool) -> bool {
    if is_verified(path) {
        return true;
    }
    let ok = loads(path);
    if ok {
        write_verified(path);
    }
    ok
}

/// `{endpoint}/{repo}/resolve/{revision}/{path}`, the path quoted as huggingface_hub.hf_hub_url does
/// (urllib.parse.quote: letters, digits and "_.-~/" kept)
pub fn resolve_url(endpoint: &str, repo: &str, revision: &str, path: &str) -> String {
    use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
    const QUOTE: &percent_encoding::AsciiSet = &NON_ALPHANUMERIC.remove(b'_').remove(b'.').remove(b'-').remove(b'~').remove(b'/');
    format!("{endpoint}/{repo}/resolve/{revision}/{}", utf8_percent_encode(path, QUOTE))
}

/// downloadFile: up to 3 attempts, none more after a 4xx other than 429; a failed attempt's file is removed.
/// `expected`: the size to count `progress` against when the server does not tell it (GitHub's
/// archives come chunked); up to 0.99 then, as it is only about
pub(crate) fn download_file(http: &Http, url: &str, path: &Path, progress: Option<&dyn Fn(f64)>, expected: Option<u64>,
                 what: &str, log: &dyn Fn(&str, &str)) -> bool {
    for attempt in 1..=ATTEMPTS {
        let result = (|| {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut file = std::fs::File::create(path)?;
            let mut total = 0u64;
            http.download(url, &mut |chunk, length| {
                file.write_all(chunk)?;
                total += chunk.len() as u64;
                match (progress, length, expected) {
                    (Some(f), Some(length @ 1..), _) => f(total as f64 / length as f64),
                    (Some(f), _, Some(expected @ 1..)) => f((total as f64 / expected as f64).min(0.99)),
                    _ => {}
                }
                Ok(())
            })
        })();
        match result {
            Ok(()) => return true,
            Err(e) => {
                let _ = std::fs::remove_file(path);
                if let DownloadError::Status(status @ 400..=499) = e {
                    if status != 429 {
                        return false;
                    }
                }
                if attempt < ATTEMPTS {
                    log(&format!("{what} file download failed, retrying ({attempt}/{})", ATTEMPTS - 1), url);
                    std::thread::sleep(BACKOFF * attempt);
                }
            }
        }
    }
    false
}

/// How a model's download ended
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    Done,
    /// why, for the UI: "network" (not got: the connection, the server or writing the file),
    /// "sha256" (got, but not the catalog's file) or "disk_space" (not started)
    Failed(&'static str),
    /// stopped (`cancel`): the `.part` files are kept for the next time
    Cancelled,
}

/// left free on the drive beside the files
const DISK_MARGIN: u64 = 64 << 20;

/// `path` + ".part": the file while it comes
fn part_of(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".part");
    name.into()
}

fn size_of(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

fn sha256_of(path: &Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(format!("{:x}", hash.finalize()));
        }
        hash.update(&buf[..n]);
    }
}

/// The rest of `url` into `part` (`size` bytes in all): from the bytes it has, or from the start
/// when the server cannot resume. `on_bytes` gets the bytes the part has. Ok(true): the part keeps
/// bytes from before this call (resumed), Ok(false): all of it came now. `stopped` is set when it
/// stopped for `cancel` (whatever the flag says afterwards).
fn get_part(http: &Http, url: &str, part: &Path, size: u64, cancel: &AtomicBool, stopped: &std::cell::Cell<bool>,
            on_bytes: &dyn Fn(u64)) -> std::result::Result<bool, DownloadError> {
    if let Some(parent) = part.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let have = size_of(part);
    if have == size {
        return Ok(true);
    }
    let mut file = std::fs::File::options().create(true).write(true).truncate(false).open(part)?;
    let mut get = |from: u64| {
        file.set_len(from)?;
        file.seek(SeekFrom::Start(from))?;
        let mut got = from;
        http.download_from(url, from, &mut |chunk, _| {
            if cancel.load(Ordering::SeqCst) {
                stopped.set(true);
                return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
            }
            file.write_all(chunk)?;
            got += chunk.len() as u64;
            on_bytes(got);
            Ok(())
        })
    };
    let from = if have > size { 0 } else { have };
    match get(from) {
        Err(DownloadError::RangeIgnored | DownloadError::Status(416)) if from > 0 => get(0).map(|()| false),
        result => result.map(|()| from > 0),
    }
}

/// The complete `part`: its SHA-256 checked, then named `path` (an older file there is replaced).
/// false: not the file (the part is removed)
fn finish(part: &Path, path: &Path, sha256: &str) -> std::io::Result<bool> {
    if sha256_of(part)? != sha256 {
        let _ = std::fs::remove_file(part);
        return Ok(false);
    }
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    std::fs::rename(part, path)?;
    Ok(true)
}

/// downloadWhisperWeight / downloadCTranslate2Weight for a model of the catalog, unless it already
/// loads: its files at the catalog's commit from `endpoint` (no "/" at the end), then the
/// tokenizer's in the Hugging Face cache layout v3.6.x's transformers wrote
/// (`tokenizer/models--org--name/snapshots/<commit>/`, `refs/main` once they are all there). A file
/// of the catalog's size is not fetched again. Up to 3 attempts a file, each resuming its `.part`;
/// none more after a 4xx other than 429, nor after a file got whole in one attempt that is not the
/// catalog's. `progress`: the bytes of the whole model there, 0 to 1.
#[allow(clippy::too_many_arguments)]
pub fn download_model(http: &Http, endpoint: &str, root: &Path, m: &CatalogModel, loads: &dyn Fn(&Path) -> bool,
                      cancel: &AtomicBool, progress: &dyn Fn(f64), log: &dyn Fn(&str, &str)) -> Outcome {
    let dir = m.dir(root);
    // nothing to get: the caller checks the folder the user put there
    if m.local {
        log("local model, not downloaded", &dir.display().to_string());
        return Outcome::Done;
    }
    let tokenizer = m.tokenizer.as_ref().map(|t| (t, dir.join("tokenizer").join(format!("models--{}", t.repo.replace('/', "--")))));
    let tokenizer_there = m.tokenizer.as_ref().is_none_or(|t| {
        crate::hf_cache::snapshot_dir(&dir.join("tokenizer"), &t.repo).is_ok_and(|s| t.files.iter().all(|f| s.join(&f.path).is_file()))
    });
    if tokenizer_there && check(&dir, loads) {
        progress(1.0);
        return Outcome::Done;
    }
    let mut files: Vec<(String, PathBuf, &CatalogFile)> = vec![];
    for (repo, base) in std::iter::once((&m.weights, dir.clone()))
        .chain(tokenizer.iter().map(|(t, cache)| (*t, cache.join("snapshots").join(&t.revision)))) {
        for f in &repo.files {
            let path = f.path.split('/').fold(base.clone(), |p, part| p.join(part));
            files.push((resolve_url(endpoint, &repo.repo, &repo.revision, &f.path), path, f));
        }
    }
    let there = |path: &Path, f: &CatalogFile| path.is_file() && size_of(path) == f.size;
    let todo: Vec<_> = files.iter().filter(|(_, path, f)| !there(path, f)).collect();
    let mut done: u64 = files.iter().filter(|(_, path, f)| there(path, f)).map(|(_, _, f)| f.size).sum();
    if !todo.is_empty() {
        if let Err(e) = std::fs::create_dir_all(&dir) {
            log(&format!("cannot make the weights folder: {e}"), &m.id);
            return Outcome::Failed("network");
        }
        let need = todo.iter().map(|(_, path, f)| f.size.saturating_sub(size_of(&part_of(path)))).sum::<u64>() + DISK_MARGIN;
        if let Some(free) = crate::platform::free_space(&dir) {
            if free < need {
                log(&format!("not enough disk space ({free} bytes free, {need} needed)"), &m.id);
                return Outcome::Failed("disk_space");
            }
        }
    }
    let total = m.size().max(1) as f64;
    for (url, path, f) in todo {
        let part = part_of(path);
        let mut reason = None;
        for attempt in 1..=ATTEMPTS {
            if cancel.load(Ordering::SeqCst) {
                return Outcome::Cancelled;
            }
            let stopped = std::cell::Cell::new(false);
            let result = get_part(http, url, &part, f.size, cancel, &stopped, &|got| progress(((done + got) as f64 / total).min(1.0)));
            // stopped for the cancel: not an attempt that failed, even when the cancel was taken back
            // meanwhile (the caller sees the flag and goes on from the part)
            if stopped.get() || cancel.load(Ordering::SeqCst) {
                return Outcome::Cancelled;
            }
            reason = match result {
                Ok(resumed) => match finish(&part, path, &f.sha256) {
                    Ok(true) => None,
                    // the bytes from an earlier attempt may be the wrong ones: once more from the start
                    Ok(false) if resumed => Some("sha256"),
                    // all of it came now and is not the catalog's file: getting it again gives the same
                    Ok(false) => {
                        log("weight file is not the catalog's (sha256)", url);
                        return Outcome::Failed("sha256");
                    }
                    Err(e) => {
                        log(&format!("cannot keep the downloaded file: {e}"), url);
                        Some("network")
                    }
                },
                Err(DownloadError::Status(status @ 400..=499)) if status != 429 => {
                    log(&format!("weight file download failed ({status})"), url);
                    return Outcome::Failed("network");
                }
                Err(_) => Some("network"),
            };
            let Some(why) = reason else { break };
            if attempt < ATTEMPTS {
                log(&format!("weight file download failed ({why}), retrying ({attempt}/{})", ATTEMPTS - 1), url);
                std::thread::sleep(BACKOFF * attempt);
            }
        }
        if let Some(reason) = reason {
            return Outcome::Failed(reason);
        }
        done += f.size;
    }
    // the snapshot is named only once it is complete
    if let Some((t, cache)) = &tokenizer {
        let named = std::fs::create_dir_all(cache.join("refs")).and_then(|()| std::fs::write(cache.join("refs").join("main"), &t.revision));
        if let Err(e) = named {
            log(&format!("cannot name the tokenizer snapshot: {e}"), &t.repo);
            return Outcome::Failed("network");
        }
    }
    progress(1.0);
    Outcome::Done
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(list: &Value) -> Vec<&str> {
        list.as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect()
    }

    /// A stop for the cancel is told as such, apart from the flag (which may be taken back before
    /// download_model looks at it: then it is Cancelled, not a failed attempt)
    #[test]
    fn a_stop_for_the_cancel_is_told_whatever_the_flag_says_after() {
        let root = crate::app::test_server(|_| (200, vec![b'x'; 100]));
        let http = Http::redirected(&root).unwrap();
        let dir = std::env::temp_dir().join(format!("vrct-weights-stop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let part = dir.join("model.bin.part");
        let (cancel, stopped) = (AtomicBool::new(true), std::cell::Cell::new(false));
        assert!(get_part(&http, "https://huggingface.co/a/b/resolve/x/model.bin", &part, 100, &cancel, &stopped, &|_| {}).is_err());
        assert!(stopped.get());
        // not cancelled: not stopped
        cancel.store(false, Ordering::SeqCst);
        let stopped = std::cell::Cell::new(false);
        assert!(get_part(&http, "https://huggingface.co/a/b/resolve/x/model.bin", &part, 100, &cancel, &stopped, &|_| {}).is_ok());
        assert!(!stopped.get());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_catalog_is_the_selectable_weight_types_in_their_order() {
        for kind in ["whisper", "ctranslate2", "speech"] {
            let upper = kind.to_uppercase();
            let catalog: Vec<&str> = catalog().iter().filter(|m| m.family.kind() == kind).map(|m| m.id.as_str()).collect();
            let list = crate::config::default_of(&format!("SELECTABLE_{upper}_WEIGHT_TYPE_LIST")).unwrap();
            let dict = crate::config::default_of(&format!("SELECTABLE_{upper}_WEIGHT_TYPE_DICT")).unwrap();
            assert_eq!(catalog, ids(list), "{kind}");
            assert_eq!(catalog, dict.as_object().unwrap().keys().map(String::as_str).collect::<Vec<_>>(), "{kind}");
        }
    }

    #[test]
    fn every_ctranslate2_model_has_a_language_table_and_its_tokenizer() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../data/translation_settings/languages/languages.yml");
        let yaml: serde_yaml::Value = serde_yaml::from_slice(&std::fs::read(path).unwrap()).unwrap();
        for m in catalog().iter().filter(|m| m.family.kind() == "ctranslate2") {
            let key = m.languages.as_deref().unwrap();
            assert!(yaml["CTranslate2"][key]["source"].is_mapping(), "{}: {key}", m.id);
            let files: Vec<&str> = m.tokenizer.as_ref().unwrap().files.iter().map(|f| f.path.as_str()).collect();
            let expected: &[&str] = if m.family == Family::M2m100 { &["sentencepiece.bpe.model", "vocab.json"] } else { &["tokenizer.json"] };
            assert_eq!(files, expected, "{}", m.id);
        }
        assert_eq!(languages_key("nllb-200-3.3B-ct2-int8"), "nllb-200-3.3B-ct2-int8");
        assert_eq!(languages_key("not-in-the-catalog"), "not-in-the-catalog");
    }

    /// A speech.cpp model is there when its files are whole: the catalog's size, and "GGUF" first
    #[test]
    fn a_speech_model_loads_only_when_its_files_are_whole() {
        let m = model("haas-ja-v1.0").unwrap();
        assert_eq!((m.family, m.family.kind(), m.languages.is_none(), m.tokenizer.is_none()), (Family::Speech, "speech", true, true));
        assert_eq!((m.speech_languages.clone(), m.speech_name.as_deref()), (vec!["Japanese".to_string()], Some("Haas-ja-v1.0")));
        assert!(speech_model("haas-ja-v1.0").is_some() && speech_model("base").is_none());
        // only Qwen3-ASR takes a language
        assert!(!m.takes_language && speech_model("qwen3-asr-1.7b").unwrap().takes_language);
        assert!(ctranslate2_model("haas-ja-v1.0").is_err() && ctranslate2_model("base").is_err());
        let (path, size) = (&m.weights.files[0].path, m.weights.files[0].size);
        let dir = std::env::temp_dir().join(format!("vrct-speech-loads-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!speech_loads(m, &dir), "no file");
        let write = |len: u64, head: &[u8]| {
            let mut file = std::fs::File::create(dir.join(path)).unwrap();
            file.write_all(head).unwrap();
            file.set_len(len).unwrap();
        };
        write(size - 1, b"GGUF");
        assert!(!speech_loads(m, &dir), "cut short");
        write(size, b"NOPE");
        assert!(!speech_loads(m, &dir), "not a GGUF");
        write(size, b"GGUF");
        assert!(speech_loads(m, &dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_onnx_and_llm_families_keep_to_their_files_and_languages() {
        let entry = |family: &str, paths: &[&str], extra: &str| {
            let files: Vec<String> = paths.iter().map(|p| format!(r#"{{"path": "{p}", "size": 1, "sha256": "{}"}}"#, "0".repeat(64))).collect();
            parse_catalog(&format!(r#"{{"version": 1, "models": [{{"id": "x", "family": "{family}", "license": "", "repo": "a/b",
                "revision": "{}", "files": [{}], "languages": ["Japanese"]{extra}}}]}}"#, "0".repeat(40), files.join(", ")))
        };
        let transducer = ["onnx/v1/encoder.q8.onnx", "onnx/v1/decoder.onnx", "onnx/v1/joiner.onnx", "onnx/v1/tokens.txt", "onnx/v1/model.json"];
        let m = entry("transducer", &transducer, "").unwrap();
        assert_eq!((m[0].family.kind(), m[0].family.setting(), m[0].speech_languages.clone()),
                   ("transducer", "whisper", vec!["Japanese".to_string()]));
        assert!(entry("transducer", &transducer[1..], "").is_err(), "no encoder");
        assert!(entry("transducer", &[&transducer[..], &["onnx/v1/encoder.onnx"]].concat(), "").is_err(), "two encoders");
        assert!(entry("transducer", &transducer[..3], "").is_err(), "no tokens.txt");
        assert!(entry("transducer", &transducer, r#", "speech_name": "X""#).is_err(), "speech_name");
        assert!(entry("llm", &["m-Q4_K_M.gguf", "chat_template.jinja"], "").is_ok());
        assert!(entry("llm", &["chat_template.jinja", "m-Q4_K_M.gguf"], "").is_err(), "the .gguf first");
        assert!(entry("llm", &["m-Q4_K_M.gguf", "m-Q2_K.gguf"], "").is_err(), "two .gguf");
        assert!(entry("sensevoice", &["model.int8.onnx", "tokens.txt", "am.mvn"], "").is_ok());
        assert!(entry("sensevoice", &["model.int8.onnx", "model.onnx", "tokens.txt"], "").is_err(), "two .onnx");
        assert!(entry("sensevoice", &["model.int8.onnx"], "").is_err(), "no tokens.txt");
        assert!(entry("sensevoice", &["SenseVoiceSmall-Q4_K_M.gguf"], "").is_ok());
        assert!(entry("sensevoice", &["a-Q4_K_M.gguf", "a-Q8_0.gguf"], "").is_err(), "two .gguf");
        assert!(entry("llm", &["m.gguf"], "").unwrap()[0].dir(Path::new("r")).ends_with("weights/llm/x"));
        assert!(entry("sensevoice", &["m.onnx", "tokens.txt"], "").map(|m| (m[0].family.kind(), m[0].family.setting())).unwrap() == ("sensevoice", "whisper"));
        assert_eq!(entry("llm", &["m.gguf"], "").unwrap()[0].family.setting(), "ctranslate2");
    }

    #[test]
    fn a_bad_catalog_entry_is_refused() {
        let file = r#"{"path": "model.bin", "size": 1, "sha256": "0000000000000000000000000000000000000000000000000000000000000000"}"#;
        let rev = "0123456789abcdef0123456789abcdef01234567";
        let catalog = |model: &str| format!(r#"{{"version": 1, "models": [{model}]}}"#);
        let whisper = |id: &str, rev: &str, file: &str| catalog(&format!(
            r#"{{"id": "{id}", "family": "whisper", "license": "MIT", "repo": "a/b", "revision": "{rev}", "files": [{file}]}}"#));
        assert_eq!(parse_catalog(&whisper("tiny", rev, file)).unwrap()[0].size(), 1);
        for bad_id in ["", ".x", "a/b", "a b", "..", r"a\\b"] {
            assert!(parse_catalog(&whisper(bad_id, rev, file)).is_err(), "{bad_id}");
        }
        assert!(parse_catalog(&whisper("tiny", "main", file)).is_err());
        assert!(parse_catalog(&whisper("tiny", &rev.to_uppercase(), file)).is_err());
        for path in ["../model.bin", "/model.bin", "C:/model.bin", "C:model.bin", "a/../../b", "model.bin:x", r"a\\b", "",
                     "pytorch_model.bin", "x.pt", "x.PTH", "x.pkl", "x.pickle", "x.ckpt", "./config.json"] {
            let f = file.replace("model.bin", path);
            assert!(parse_catalog(&whisper("tiny", rev, &f)).is_err(), "{path}");
        }
        assert!(parse_catalog(&whisper("tiny", rev, "")).is_err(), "no files");
        assert!(parse_catalog(&whisper("tiny", rev, &file.replace("\"size\": 1", "\"size\": 0"))).is_err());
        assert!(parse_catalog(&whisper("tiny", rev, &file.replace("000\"", "00\""))).is_err(), "short sha256");
        assert!(parse_catalog(&whisper("tiny", rev, &format!("{file}, {file}"))).is_err(), "the same file twice");
        let one = whisper("tiny", rev, file);
        let inner = &one[r#"{"version": 1, "models": ["#.len()..one.len() - 2];
        assert!(parse_catalog(&catalog(&format!("{inner}, {inner}"))).is_err(), "the same id twice");
        assert!(parse_catalog(&one.replace("\"whisper\"", "\"gguf\"")).is_err(), "unknown family");
        assert!(parse_catalog(&one.replace("\"whisper\"", "\"nllb\"")).is_err(), "CTranslate2 without languages");
        // a speech.cpp model has a non-empty array of known languages and the name its server knows it by
        let speech = |extra: &str| one.replace("\"whisper\"", "\"speech\"").replace("model.bin", "m.gguf").replace("\"license\"", &format!("{extra}, \"license\""));
        let name = "\"speech_name\": \"X\"";
        assert!(parse_catalog(&speech(&format!("\"languages\": [\"Japanese\"], {name}"))).is_ok());
        for extra in [name.to_string(), format!("\"languages\": \"Japanese\", {name}"), format!("\"languages\": [], {name}"),
                      format!("\"languages\": [\"Klingon\"], {name}"), format!("\"languages\": [1], {name}"),
                      "\"languages\": [\"Japanese\"]".to_string(), "\"languages\": [\"Japanese\"], \"speech_name\": \"\"".to_string()] {
            assert!(parse_catalog(&speech(&extra)).is_err(), "{extra}");
        }
        // takes_language: a boolean of speech.cpp models, false when absent
        let base = format!("\"languages\": [\"Japanese\"], {name}");
        assert!(parse_catalog(&speech(&format!("{base}, \"takes_language\": true"))).unwrap()[0].takes_language);
        assert!(!parse_catalog(&speech(&format!("{base}, \"takes_language\": false"))).unwrap()[0].takes_language);
        assert!(parse_catalog(&speech(&format!("{base}, \"takes_language\": \"yes\""))).is_err());
        assert!(parse_catalog(&one.replace("\"license\"", "\"takes_language\": true, \"license\"")).is_err(), "not a speech.cpp model");
        assert!(parse_catalog(&one.replace("\"a/b\"", "\"../b\"")).is_err());
        assert!(parse_catalog(&one.replace("\"version\": 1", "\"version\": 2")).is_err());
        // only what the loaders read: CTranslate2's model.bin, a speech.cpp model's .gguf first
        assert!(parse_catalog(&one.replace("model.bin", "config.json")).is_err(), "no model.bin");
        assert!(parse_catalog(&speech(&base).replace("m.gguf", "m.onnx")).is_err(), "not a GGUF");
    }

    /// A local entry: no revision nor download, SHA-256 optional, the same paths refused
    fn local(id: &str, extra: &str) -> String {
        format!(r#"{{"id": "{id}", "family": "whisper", "license": "MIT", "local": true{extra}, "files": [{{"path": "model.bin", "size": 3}}, {{"path": "a/config.json", "size": 2}}]}}"#)
    }

    #[test]
    fn a_local_entry_has_no_revision_and_keeps_to_its_folder() {
        let m = parse_model(&serde_json::from_str(&local("mine", "")).unwrap()).unwrap();
        assert!(m.local && m.weights.repo.is_empty() && m.weights.files.iter().all(|f| f.sha256.is_empty()));
        assert_eq!(m.dir(Path::new("r")), Path::new("r/weights/whisper/mine"));
        assert!(parse_model(&serde_json::from_str(&local("mine", r#", "repo": "org/name""#)).unwrap()).is_ok());
        let not_bool = local("mine", "").replace(r#""local": true"#, r#""local": "yes""#);
        assert!(parse_model(&serde_json::from_str(&not_bool).unwrap()).is_err(), "local is a boolean");
        assert!(parse_model(&serde_json::from_str(&local("mine", r#", "repo": "../x""#)).unwrap()).is_err(), "bad repo");
        for path in ["../model.bin", "/etc/passwd", "C:/x", r"a\\b", "a/../../b", "x.pt", "pytorch_model.bin"] {
            let entry = local("mine", "").replace("a/config.json", path);
            assert!(parse_model(&serde_json::from_str(&entry).unwrap()).is_err(), "{path}");
        }
        // a downloadable entry still needs its commit and every SHA-256
        assert!(parse_model(&serde_json::from_str(&local("mine", "").replace("true", "false")).unwrap()).is_err());
        // a local CTranslate2 model: its tokenizer names its repo (the folder tokenizer/models--org--name)
        let nllb = |tokenizer: &str| local("mine", &format!(r#", "languages": "nllb-200-distilled-600M-ct2-int8", "tokenizer": {tokenizer}"#)).replace("whisper", "nllb");
        let file = r#"[{"path": "tokenizer.json", "size": 1}]"#;
        assert!(parse_model(&serde_json::from_str(&nllb(&format!(r#"{{"repo": "org/tok", "files": {file}}}"#))).unwrap()).is_ok());
        for tokenizer in [format!(r#"{{"files": {file}}}"#), format!(r#"{{"repo": "../tok", "files": {file}}}"#),
                          r#"{"repo": "org/tok", "files": [{"path": "vocab.json", "size": 1}]}"#.to_string()] {
            assert!(parse_model(&serde_json::from_str(&nllb(&tokenizer)).unwrap()).is_err(), "{tokenizer}");
        }
        let unknown = nllb(&format!(r#"{{"repo": "org/tok", "files": {file}}}"#)).replace("nllb-200-distilled-600M-ct2-int8", "nope");
        assert!(parse_model(&serde_json::from_str(&unknown).unwrap()).is_err(), "languages not in languages.yml");
    }

    #[test]
    fn the_users_models_come_after_the_built_in_ones_and_a_bad_one_is_skipped() {
        let built_in = || parse_catalog(CATALOG).unwrap();
        let n = built_in().len();
        let user = |entries: &[String]| format!(r#"{{"version": 1, "models": [{}]}}"#, entries.join(", "));
        let (models, problems) = with_user_models(built_in(), &user(&[local("a", ""), local("base", ""), local("b", "").replace("model.bin", "../x"),
                                                                          local("a", ""), local("c", "")]));
        assert_eq!(models[n..].iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["a", "c"]);
        assert_eq!(models[..n].iter().map(|m| &m.id).collect::<Vec<_>>(), built_in().iter().map(|m| &m.id).collect::<Vec<_>>());
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(problems[0].starts_with(r#"entry "base" skipped: a built-in model"#), "{}", problems[0]);
        assert!(problems[1].starts_with(r#"entry "b" skipped: "#), "{}", problems[1]);
        assert!(problems[2].starts_with(r#"entry "a" skipped: an earlier entry"#), "{}", problems[2]);
        // a file that does not parse, or not a version 1 catalog: the built-in models only
        for text in ["{", "[]", r#"{"version": 2, "models": []}"#, r#"{"version": 1}"#] {
            let (models, problems) = with_user_models(built_in(), text);
            assert_eq!((models.len(), problems.len()), (n, 1), "{text}");
            assert!(problems[0].starts_with("ignored"), "{text}");
        }
    }

    #[test]
    fn a_local_models_files_are_checked_by_size_and_their_sha256_when_given() {
        let dir = std::env::temp_dir().join(format!("vrct-local-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("a")).unwrap();
        let m = parse_model(&serde_json::from_str(&local("mine", "")).unwrap()).unwrap();
        assert!(!local_files_ok(&m, &dir), "no files");
        std::fs::write(dir.join("model.bin"), b"abc").unwrap();
        std::fs::write(dir.join("a/config.json"), b"{}").unwrap();
        assert!(local_files_ok(&m, &dir));
        std::fs::write(dir.join("model.bin"), b"abcd").unwrap();
        assert!(!local_files_ok(&m, &dir), "another size");
        std::fs::write(dir.join("model.bin"), b"abc").unwrap();
        let sha = |s: &str| format!(r#", "sha256": "{s}""#);
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let with = |s: &str| parse_model(&serde_json::from_str(&local("mine", "").replace(r#""size": 3"#, &format!(r#""size": 3{}"#, sha(s)))).unwrap()).unwrap();
        assert!(local_files_ok(&with(abc), &dir));
        assert!(!local_files_ok(&with(&"0".repeat(64)), &dir), "another SHA-256");
        // a downloaded model's files were checked as they came
        assert!(local_files_ok(model("base").unwrap(), Path::new("/nowhere")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_snapshot_is_one_folder_of_snapshots() {
        let dir = std::env::temp_dir().join(format!("vrct-snapshot-{}", std::process::id()));
        let refs = dir.join("models--org--tok/refs");
        std::fs::create_dir_all(&refs).unwrap();
        for (commit, ok) in [("abc123\n", true), ("../../x", false), ("a/b", false), ("", false)] {
            std::fs::write(refs.join("main"), commit).unwrap();
            assert_eq!(crate::hf_cache::snapshot_dir(&dir, "org/tok").is_ok(), ok, "{commit:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
