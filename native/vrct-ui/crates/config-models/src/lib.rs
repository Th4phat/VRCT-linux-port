//! Config tabs Translation, Transcription, Models (src-ui/views/app/config_page/setting_section/
//! setting_box/{translation,transcription,models}) and their logic: useModels.js (model rows, downloads,
//! the add form), usedSpeechLanguages.js, transcriptionApis.js, useLLMConnection.js and the
//! awaiting-idle poll of useReceiveRoutes.js.
mod logic;
mod models;
mod transcription;
mod translation;
mod ui;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::time::Duration;
use vrct_ui_core::iced::widget::operation;
use vrct_ui_core::{iced, json, Element, Env, Page, Response, Setting, Subscription, Task, Value};

const DELETE: &str = "/delete/data/model";
const CANCEL: &str = "/run/cancel_weight_download";
const LIST: &str = "/get/data/model_list";
/// The mic model dropdown's "same as above" (an empty MIC_WHISPER_WEIGHT_TYPE).
const SAME_MODEL: &str = "__same__";
/// The speech.cpp row's "the engine selected above" (no assignment).
const NOT_SET: &str = "default";

#[derive(Default)]
pub struct ConfigModels {
    /// The translation service whose settings are shown (chosen when the tab opens: the first ready).
    service: Option<&'static str>,
    /// API keys whose "Edit" cover was pressed (AuthKey is_editable).
    editing: HashSet<&'static str>,
    /// What is typed in the word list editors, by store key.
    list_input: HashMap<&'static str, String>,
    word_filter_open: bool,
    /// The transcription API whose connection panel "Set up" opened.
    setup: Option<&'static str>,
    /// speech.cpp: language -> model id waiting for its download (pendingSpeechAssignmentsAtom).
    speech_pending: BTreeMap<String, String>,
    /// Languages added by hand to the speech.cpp rows.
    speech_added: Vec<String>,
    /// The ids sent to /delete/data/model and /run/cancel_weight_download, one at a time each:
    /// their answers do not name the model.
    queues: [VecDeque<String>; 2],
    /// The download source's error (config_page.models.<key>).
    source_error: Option<&'static str>,
    repo_input: String,
    adding: Adding,
}

/// The add-a-model form (useModels.js addAtom).
#[derive(Default)]
struct Adding {
    state: AddState,
    /// /run/inspect_hf_model's answer.
    found: Value,
    answers: Answers,
    /// (reason, detail) of a refused inspect / add.
    error: Option<(String, Option<String>)>,
}

#[derive(Default, Debug, Clone, Copy, PartialEq)]
enum AddState {
    #[default]
    Idle,
    Inspecting,
    Found,
    Adding,
}

#[derive(Default)]
struct Answers {
    kind: String,
    option: String,
    id: String,
    languages: String,
    translator: String,
}

/// A field of the add form.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Field {
    Kind,
    Option,
    Id,
    Languages,
    Translator,
}

#[derive(Debug, Clone)]
pub enum Message {
    Setting(Setting),
    OpenUrl(&'static str),
    GoToModels,
    EditKey(&'static str),
    /// The connection key ("connected_lmstudio" / "connected_ollama") to check.
    CheckConnection(&'static str),
    ListInput(&'static str, String),
    ListAdd(&'static str),
    ListRemove(&'static str, String),
    ToggleWordFilter,
    Service(&'static str),
    Engine(String),
    Setup(&'static str),
    MicModel(String),
    /// (language, model id or NOT_SET)
    SpeechModel(String, String),
    AddSpeechLanguage(String),
    /// (weight kind, model id)
    Download(&'static str, String),
    Cancel(String),
    Delete(String),
    RemoveCustom(String),
    Poll,
    SaveSource,
    Mirror,
    RepoInput(String),
    Inspect,
    Answer(Field, String),
    AddSubmit,
    AddCancel,
}

impl Page for ConfigModels {
    type Message = Message;
    const TABS: &'static [&'static str] = &["translation", "transcription", "models"];

    fn update(&mut self, message: Message, env: &mut Env) -> Task<Message> {
        match message {
            Message::Setting(setting) => {
                // AuthKey: a key typed into the empty entry stays editable (no "Edit" cover) until the tab reopens
                if let Setting::Draft(key, _) = &setting {
                    if key.ends_with("_auth_key") {
                        self.editing.insert(key);
                    }
                }
                env.setting(setting)
            }
            Message::OpenUrl(url) => env.open_url(url),
            Message::GoToModels => env.open_config(Some("models")),
            Message::EditKey(key) => {
                self.editing.insert(key);
                return operation::focus(ui::auth_key_input(key));
            }
            Message::CheckConnection(key) => {
                env.store.set_state(key, vrct_ui_core::State::Pending);
                let endpoint = if key == "connected_lmstudio" { "/run/lmstudio_connection" } else { "/run/ollama_connection" };
                env.send(endpoint, None);
            }
            Message::ListInput(key, text) => {
                self.list_input.insert(key, text);
            }
            Message::ListAdd(key) => {
                let input = self.list_input.remove(key).unwrap_or_default();
                if let Some(next) = ui::add_words(&env.store.strings(key), &input) {
                    save_list(env, key, next);
                }
                if key == "mic_word_filter" {
                    self.word_filter_open = true;
                }
            }
            Message::ListRemove(key, word) => {
                let next = env.store.strings(key).into_iter().filter(|w| *w != word).collect();
                save_list(env, key, next);
            }
            Message::ToggleWordFilter => self.word_filter_open = !self.word_filter_open,
            Message::Service(id) => self.service = Some(id),
            Message::Engine(id) => {
                self.setup = None;
                env.setting(Setting::Set("selected_transcription_engine", json!(id)));
            }
            Message::Setup(id) => self.setup = if self.setup == Some(id) { None } else { Some(id) },
            Message::MicModel(id) => {
                let id = if id == SAME_MODEL { String::new() } else { id };
                env.setting(Setting::Set("mic_whisper_weight_type", json!(id)));
            }
            Message::SpeechModel(language, id) => self.choose_speech_model(env, language, id),
            Message::AddSpeechLanguage(language) => self.speech_added.push(language),
            Message::Download(kind, id) => download(env, kind, &id),
            Message::Cancel(id) => self.enqueue(env, CANCEL, id),
            Message::Delete(id) => self.enqueue(env, DELETE, id),
            Message::RemoveCustom(id) => {
                patch_weight(env, &id, &[("is_deleting", json!(true)), ("error", Value::Null)]);
                if !sent(env, "/delete/data/custom_model", Some(json!(id))) {
                    patch_weight(env, &id, &[("is_deleting", json!(false)), ("error", json!("error_request"))]);
                }
            }
            Message::Poll => {
                env.send(LIST, None);
            }
            Message::SaveSource => {
                let value = env.store.draft_or_value("hf_endpoint").clone();
                self.source_error = None;
                env.store.set_state("hf_endpoint", vrct_ui_core::State::Pending);
                if !sent(env, "/set/data/hf_endpoint", Some(value)) {
                    env.store.set_state("hf_endpoint", vrct_ui_core::State::Ok);
                    self.source_error = Some("error_request");
                }
            }
            Message::Mirror => env.setting(Setting::Draft("hf_endpoint", json!("https://hf-mirror.com"))),
            Message::RepoInput(text) => self.repo_input = text,
            Message::Inspect => {
                self.adding = Adding { state: AddState::Inspecting, ..Adding::default() };
                if !sent(env, "/run/inspect_hf_model", Some(json!(self.repo_input))) {
                    self.adding = Adding { error: Some(("request".into(), None)), ..Adding::default() };
                }
            }
            Message::Answer(field, value) => self.answer(field, value),
            Message::AddSubmit => {
                let a = &self.adding.answers;
                let answers = json!({
                    "repo": self.adding.found["repo"], "revision": self.adding.found["revision"], "kind": a.kind, "option": a.option,
                    "id": a.id, "languages": logic::parse_languages(&a.languages), "translator": a.translator,
                });
                self.adding.state = AddState::Adding;
                self.adding.error = None;
                if !sent(env, "/run/add_hf_model", Some(answers)) {
                    self.adding.state = AddState::Found;
                    self.adding.error = Some(("request".into(), None));
                }
            }
            Message::AddCancel => self.adding = Adding::default(),
        }
        Task::none()
    }

    fn view<'a>(&'a self, tab: &'a str, env: &'a Env) -> Element<'a, Message> {
        match tab {
            "translation" => self.translation(env),
            "transcription" => self.transcription(env),
            _ => self.models(env),
        }
    }

    fn on_response(&mut self, response: &Response, env: &mut Env) -> Task<Message> {
        let Response { status, endpoint, result } = response;
        if *status == 200 {
            self.receive(env, endpoint, result);
        } else {
            self.receive_error(env, endpoint, result);
        }
        self.resolve_speech(env);
        Task::none()
    }

    fn opened(&mut self, tab: &'static str, env: &mut Env) -> Task<Message> {
        // useRefreshModelListOnOpen (the model selectors and the Models tab)
        env.send(LIST, None);
        match tab {
            "translation" => {
                self.editing.clear();
                self.service = Some(translation::first_ready(env));
            }
            "transcription" => {
                self.editing.clear();
                self.setup = None;
                self.speech_added.clear();
            }
            _ => {}
        }
        Task::none()
    }

    fn subscription(&self, env: &Env) -> Subscription<Message> {
        // A cancel answer or a finished download may come before the worker frees its slot: ask again
        // until model_list says it is idle (useReceiveRoutes.js awaitingIdle).
        let awaiting = logic::KINDS.iter().any(|(kind, _)| {
            env.store.get(kind).as_object().is_some_and(|m| m.values().any(|w| logic::flag(w, "awaiting_idle")))
        });
        if awaiting {
            iced::time::every(Duration::from_secs(1)).map(|_| Message::Poll)
        } else {
            Subscription::none()
        }
    }
}

impl ConfigModels {
    fn receive(&mut self, env: &mut Env, endpoint: &str, result: &Value) {
        match endpoint {
            LIST => receive_list(env, result),
            DELETE => {
                receive_list(env, result);
                self.finish(env, DELETE, None, None);
                env.send(LIST, None);
            }
            CANCEL => {
                self.finish(env, CANCEL, None, None);
                env.send(LIST, None);
            }
            "/delete/data/custom_model" => {
                receive_list(env, result);
                refresh_catalog(env);
            }
            "/get/data/hf_endpoint" | "/set/data/hf_endpoint" => self.source_error = None,
            "/run/inspect_hf_model" => {
                let kind = &result["kinds"][0];
                self.adding = Adding {
                    state: AddState::Found,
                    answers: Answers {
                        kind: kind["kind"].as_str().unwrap_or("").into(),
                        option: kind["options"][0]["key"].as_str().unwrap_or("").into(),
                        id: result["id"].as_str().unwrap_or("").into(),
                        languages: result["languages"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
                        translator: String::new(),
                    },
                    found: result.clone(),
                    error: None,
                };
            }
            "/run/add_hf_model" => {
                self.adding = Adding::default();
                refresh_catalog(env);
            }
            // useLLMConnection: the check's answer is the connection state
            "/run/lmstudio_connection" => env.store.set("connected_lmstudio", result.clone()),
            "/run/ollama_connection" => env.store.set("connected_ollama", result.clone()),
            "/set/data/selected_whisper_weight_type" | "/set/data/selected_ctranslate2_weight_type" | "/set/data/speech_language_models"
                if env.ui.config_open =>
            {
                env.send(LIST, None);
            }
            // a set-up engine that became selectable closes its panel
            "/get/data/selectable_transcription_engines"
                if self.setup.is_some_and(|id| env.store.strings("selectable_transcription_engines").iter().any(|e| e == id)) =>
            {
                self.setup = None;
            }
            _ => {}
        }
    }

    /// useModels.js receiveError (core shows no notice for these: the tab shows them).
    fn receive_error(&mut self, env: &mut Env, endpoint: &str, result: &Value) {
        let code = result["error_code"].as_str().unwrap_or("");
        let delete_error = || match code {
            "WEIGHT_IN_USE" => "error_in_use",
            "WEIGHT_DELETE_FAILED" => "error_delete",
            _ => "error_request",
        };
        match endpoint {
            "/set/data/hf_endpoint" => {
                self.source_error = Some(if code == "VALIDATION_CONFIG_VALUE_INVALID" { "source_invalid" } else { "error_request" });
            }
            "/run/inspect_hf_model" | "/run/add_hf_model" => {
                let reason = result["details"]["reason"].as_str().unwrap_or("request").to_string();
                let detail = result["details"]["detail"].as_str().map(String::from);
                self.adding.state = if endpoint == "/run/add_hf_model" { AddState::Found } else { AddState::Idle };
                self.adding.error = Some((reason, detail));
            }
            "/delete/data/custom_model" => {
                if let Some(id) = result["data"].as_str() {
                    patch_weight(env, id, &[("is_deleting", json!(false)), ("error", json!(delete_error()))]);
                }
                env.send(LIST, None);
            }
            DELETE | CANCEL => {
                self.finish(env, endpoint, Some(delete_error()), result["data"].as_str());
                env.send(LIST, None);
            }
            _ => {}
        }
    }

    fn queue(&mut self, path: &str) -> &mut VecDeque<String> {
        &mut self.queues[usize::from(path == CANCEL)]
    }

    fn enqueue(&mut self, env: &mut Env, path: &'static str, id: String) {
        if self.queue(path).contains(&id) {
            return;
        }
        let patch = if path == DELETE { ("is_deleting", json!(true)) } else { ("awaiting_idle", json!(true)) };
        patch_weight(env, &id, &[patch, ("error", Value::Null)]);
        self.queue(path).push_back(id);
        if self.queue(path).len() == 1 {
            self.dispatch(env, path);
        }
    }

    fn dispatch(&mut self, env: &mut Env, path: &str) {
        if let Some(id) = self.queue(path).front().cloned() {
            if !sent(env, path, Some(json!(id))) {
                self.finish(env, path, Some("error_request"), None);
            }
        }
    }

    /// The request at the head of `path`'s queue got its answer: its row is released, the next is sent.
    fn finish(&mut self, env: &mut Env, path: &str, error: Option<&str>, response_id: Option<&str>) {
        let id = self.queue(path).pop_front().or_else(|| response_id.map(String::from));
        if let Some(id) = id {
            let error = error.map_or(Value::Null, |e| json!(e));
            let patch = if path == DELETE { ("is_deleting", json!(false)) } else { ("awaiting_idle", json!(error.is_null())) };
            patch_weight(env, &id, &[patch, ("error", error)]);
        }
        if !self.queue(path).is_empty() {
            self.dispatch(env, path);
        }
    }

    fn answer(&mut self, field: Field, value: String) {
        let answers = &mut self.adding.answers;
        match field {
            Field::Kind => {
                // a new kind starts at its first file option
                let kinds = self.adding.found["kinds"].as_array().cloned().unwrap_or_default();
                if let Some(kind) = kinds.iter().find(|k| k["kind"] == value.as_str()) {
                    answers.option = kind["options"][0]["key"].as_str().unwrap_or("").into();
                }
                answers.kind = value;
            }
            Field::Option => answers.option = value,
            Field::Id => answers.id = value,
            Field::Languages => answers.languages = value,
            Field::Translator => answers.translator = value,
        }
    }

    /// SpeechLanguageModel_Box selectFunction: assign an installed model, or download it and assign
    /// it when it arrives.
    fn choose_speech_model(&mut self, env: &mut Env, language: String, id: String) {
        let mut others = env.store.get("speech_language_models").as_object().cloned().unwrap_or_default();
        others.remove(&language);
        self.speech_pending.remove(&language);
        if id == NOT_SET {
            return env.setting(Setting::Set("speech_language_models", Value::Object(others)));
        }
        let supported = &env.store.get("selectable_speech_language_models")[&language];
        let status = logic::speech_model_choices(supported, env.store.get("speech_weight")).into_iter().find(|(c, _)| *c == id).map(|(_, s)| s);
        if status == Some("installed") {
            others.insert(language, json!(id));
            return env.setting(Setting::Set("speech_language_models", Value::Object(others)));
        }
        if status == Some("missing") {
            download(env, "speech_weight", &id);
        }
        self.speech_pending.insert(language, id);
    }

    /// Speech_Container's effect: a model chosen before its download is assigned once it is installed.
    fn resolve_speech(&mut self, env: &mut Env) {
        if self.speech_pending.is_empty() {
            return;
        }
        let (assignments, pending) =
            logic::resolve_pending_speech(&self.speech_pending, env.store.get("speech_weight"), env.store.get("speech_language_models"));
        self.speech_pending = pending;
        if let Some(assignments) = assignments {
            env.setting(Setting::Set("speech_language_models", assignments));
        }
    }
}

/// Sends a request whose failure the tab shows ("error_request"). Tests have no backend: there a
/// request counts as sent (it is in `env.unsent`).
fn sent(env: &mut Env, endpoint: &str, data: Option<Value>) -> bool {
    env.send(endpoint, data) || cfg!(test)
}

/// The list shown at once, then saved (WordListEditor updateList + setList).
fn save_list(env: &mut Env, key: &'static str, words: Vec<String>) {
    env.store.set(key, json!(words));
    env.setting(Setting::Set(key, json!(words)));
}

/// Download start: the row shows pending, then `/run/download_<kind>` (useSettingsLogics download).
fn download(env: &mut Env, kind: &'static str, id: &str) {
    patch_weight(env, id, &[("is_pending", json!(true)), ("awaiting_idle", json!(false)), ("error", Value::Null)]);
    if !sent(env, &format!("/run/download_{kind}"), Some(json!(id))) {
        patch_weight(env, id, &[("is_pending", json!(false)), ("error", json!("error_request"))]);
    }
}

/// Sets fields of the weight `id` in whichever list has it.
fn patch_weight(env: &mut Env, id: &str, fields: &[(&str, Value)]) {
    for (kind, _) in logic::KINDS {
        let mut list = env.store.get(kind).clone();
        if let Some(weight) = list.get_mut(id).and_then(Value::as_object_mut) {
            for (key, value) in fields {
                weight.insert((*key).to_string(), value.clone());
            }
            env.store.set(kind, list);
        }
    }
}

/// useModels.js receiveList: the rows, and each weight list reconciled with its rows.
fn receive_list(env: &mut Env, rows: &Value) {
    let Some(list) = rows.as_array() else { return };
    env.store.set("model_list", rows.clone());
    for (kind, _) in logic::KINDS {
        let mine: Vec<&Value> = list.iter().filter(|r| r["family"].as_str().and_then(logic::kind_of_family) == Some(kind)).collect();
        let reconciled = logic::reconcile(env.store.get(kind), &mine);
        env.store.set(kind, reconciled);
    }
}

/// After a model was added or removed: the lists every tab reads.
fn refresh_catalog(env: &mut Env) {
    for endpoint in ["/get/data/model_catalog", "/get/data/selectable_speech_language_models", LIST] {
        env.send(endpoint, None);
    }
}

/// The weights of `kind` in model_list order (then any the list does not name yet).
fn weights<'a>(env: &'a Env, kind: &str) -> ui::Weights<'a> {
    let Some(map) = env.store.get(kind).as_object() else { return Vec::new() };
    let mut out: ui::Weights<'a> = env
        .store
        .get("model_list")
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row["id"].as_str())
        .filter_map(|id| map.get_key_value(id).map(|(k, w)| (k.as_str(), w)))
        .collect();
    for (id, weight) in map {
        if !out.iter().any(|(i, _)| *i == id) {
            out.push((id.as_str(), weight));
        }
    }
    out
}

/// The catalog entry of a model.
fn catalog<'a>(env: &'a Env, id: &str) -> Option<&'a Value> {
    env.store.get("model_catalog").as_array()?.iter().find(|m| m["id"] == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vrct_ui_core::State;

    fn env() -> Env {
        let mut env = Env::new(None);
        env.ui.config_open = true;
        env
    }

    fn ok(page: &mut ConfigModels, env: &mut Env, endpoint: &str, result: Value) {
        let response = Response { status: 200, endpoint: endpoint.into(), result };
        for part in env.receive(response) {
            let _ = page.on_response(&part, env);
        }
    }

    fn err(page: &mut ConfigModels, env: &mut Env, endpoint: &str, result: Value) {
        let response = Response { status: 400, endpoint: endpoint.into(), result };
        for part in env.receive(response) {
            let _ = page.on_response(&part, env);
        }
    }

    fn rows() -> Value {
        json!([
            {"id": "tiny", "family": "whisper", "bytes": 0, "installed": false, "partial": false, "in_use": false, "downloading": false},
            {"id": "base", "family": "whisper", "bytes": 100, "installed": true, "partial": false, "in_use": true, "downloading": false},
            {"id": "haas", "family": "speech", "bytes": 0, "installed": false, "partial": false, "in_use": false, "downloading": false},
            {"id": "kanaria", "family": "transducer", "bytes": 5, "installed": true, "partial": false, "in_use": false, "downloading": false},
        ])
    }

    #[test]
    fn model_list_fills_the_weight_lists_in_its_order() {
        let (mut page, mut env) = (ConfigModels::default(), env());
        ok(&mut page, &mut env, "/get/data/selectable_whisper_weight_type_dict", json!({"tiny": false, "base": true, "old": false}));
        ok(&mut page, &mut env, LIST, rows());
        let ids: Vec<&str> = weights(&env, "whisper_weight").iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, ["tiny", "base"]);
        assert_eq!(weights(&env, "transducer_weight")[0].0, "kanaria");
        assert!(weights(&env, "llm_weight").is_empty());
    }

    #[test]
    fn a_download_shows_progress_then_waits_for_idle() {
        let (mut page, mut env) = (ConfigModels::default(), env());
        ok(&mut page, &mut env, LIST, rows());
        let _ = page.update(Message::Download("whisper_weight", "tiny".into()), &mut env);
        assert_eq!(env.unsent.last().unwrap(), &("/run/download_whisper_weight".to_string(), Some(json!("tiny"))));
        assert!(logic::flag(&env.store.get("whisper_weight")["tiny"], "is_pending"));
        ok(&mut page, &mut env, "/run/download_progress_whisper_weight", json!({"weight_type": "tiny", "progress": 0.42}));
        assert_eq!(logic::progress(&env.store.get("whisper_weight")["tiny"]), Some(42.0));
        ok(&mut page, &mut env, "/run/downloaded_whisper_weight", json!("tiny"));
        assert!(logic::flag(&env.store.get("whisper_weight")["tiny"], "awaiting_idle"));
        // the worker is idle once model_list no longer says downloading
        let mut done = rows();
        done[0]["installed"] = json!(true);
        ok(&mut page, &mut env, LIST, done);
        let tiny = &env.store.get("whisper_weight")["tiny"];
        assert!(logic::flag(tiny, "is_downloaded") && !logic::flag(tiny, "awaiting_idle"));
    }

    #[test]
    fn deletes_go_one_at_a_time_and_errors_land_on_the_row() {
        let (mut page, mut env) = (ConfigModels::default(), env());
        ok(&mut page, &mut env, LIST, rows());
        env.unsent.clear();
        let _ = page.update(Message::Delete("base".into()), &mut env);
        let _ = page.update(Message::Delete("kanaria".into()), &mut env);
        let _ = page.update(Message::Delete("base".into()), &mut env);
        assert_eq!(env.unsent, [(DELETE.to_string(), Some(json!("base")))]);
        assert!(logic::flag(&env.store.get("transducer_weight")["kanaria"], "is_deleting"));
        err(&mut page, &mut env, DELETE, json!({"error_code": "WEIGHT_IN_USE", "data": "base"}));
        assert_eq!(env.store.get("whisper_weight")["base"]["error"], json!("error_in_use"));
        assert!(!logic::flag(&env.store.get("whisper_weight")["base"], "is_deleting"));
        assert!(env.take_notices().is_empty());
        assert_eq!(env.unsent[1], (DELETE.to_string(), Some(json!("kanaria"))));
        let mut after = rows();
        after.as_array_mut().unwrap().pop();
        ok(&mut page, &mut env, DELETE, after);
        assert!(env.store.get("transducer_weight").as_object().unwrap().is_empty());
        assert!(page.queues[0].is_empty());
    }

    #[test]
    fn the_add_form_and_the_source_show_their_errors() {
        let (mut page, mut env) = (ConfigModels::default(), env());
        let _ = page.update(Message::RepoInput("org/x".into()), &mut env);
        let _ = page.update(Message::Inspect, &mut env);
        assert_eq!(page.adding.state, AddState::Inspecting);
        ok(&mut page, &mut env, "/run/inspect_hf_model", json!({
            "repo": "org/x", "revision": "abc", "id": "x", "license": "mit", "languages": ["Japanese", "English"], "translators": [],
            "kinds": [{"kind": "speech", "options": [{"key": "a.gguf", "size": 1, "files": []}]},
                      {"kind": "llm", "options": [{"key": "b.gguf", "size": 2, "files": []}]}]}));
        assert_eq!(page.adding.answers.languages, "Japanese, English");
        let _ = page.update(Message::Answer(Field::Kind, "llm".into()), &mut env);
        assert_eq!(page.adding.answers.option, "b.gguf");
        let _ = page.update(Message::AddSubmit, &mut env);
        let (endpoint, data) = env.unsent.last().unwrap().clone();
        assert_eq!(endpoint, "/run/add_hf_model");
        assert_eq!(data.unwrap()["languages"], json!(["Japanese", "English"]));
        err(&mut page, &mut env, "/run/add_hf_model", json!({"error_code": "WEIGHT_ADD_FAILED", "details": {"reason": "gated", "detail": "x"}}));
        assert_eq!((page.adding.state, page.adding.error.clone()), (AddState::Found, Some(("gated".into(), Some("x".into())))));

        let _ = page.update(Message::SaveSource, &mut env);
        err(&mut page, &mut env, "/set/data/hf_endpoint", json!({"error_code": "VALIDATION_CONFIG_VALUE_INVALID", "data": "http://x"}));
        assert_eq!(page.source_error, Some("source_invalid"));
        assert_eq!(env.store.state("hf_endpoint"), State::Error);
        assert!(env.take_notices().is_empty());
    }

    #[test]
    fn a_speech_model_chosen_before_download_is_assigned_when_it_arrives() {
        let (mut page, mut env) = (ConfigModels::default(), env());
        ok(&mut page, &mut env, "/get/data/selectable_speech_language_models", json!({"Japanese": ["haas"]}));
        ok(&mut page, &mut env, "/get/data/speech_language_models", json!({}));
        ok(&mut page, &mut env, LIST, rows());
        let _ = page.update(Message::SpeechModel("Japanese".into(), "haas".into()), &mut env);
        assert_eq!(env.unsent.last().unwrap().0, "/run/download_speech_weight");
        assert_eq!(page.speech_pending.get("Japanese").map(String::as_str), Some("haas"));
        ok(&mut page, &mut env, "/run/downloaded_speech_weight", json!("haas"));
        assert!(page.speech_pending.is_empty());
        assert!(env.unsent.contains(&("/set/data/speech_language_models".to_string(), Some(json!({"Japanese": "haas"})))));
    }

    #[test]
    fn word_lists_and_connection_checks() {
        let (mut page, mut env) = (ConfigModels::default(), env());
        let _ = page.update(Message::ListInput("mic_word_filter", "a, b".into()), &mut env);
        let _ = page.update(Message::ListAdd("mic_word_filter"), &mut env);
        assert_eq!(env.store.strings("mic_word_filter"), ["a", "b"]);
        assert_eq!(env.unsent.last().unwrap(), &("/set/data/mic_word_filter".to_string(), Some(json!(["a", "b"]))));
        assert!(page.word_filter_open);
        let _ = page.update(Message::CheckConnection("connected_ollama"), &mut env);
        assert!(env.store.is_pending("connected_ollama"));
        ok(&mut page, &mut env, "/run/ollama_connection", json!(true));
        assert!(env.store.bool("connected_ollama") && !env.store.is_pending("connected_ollama"));
        let _ = page.update(Message::CheckConnection("connected_lmstudio"), &mut env);
        err(&mut page, &mut env, "/run/lmstudio_connection", json!({"error_code": "CONNECTION_LMSTUDIO_FAILED", "data": false, "message": "no"}));
        assert!(!env.store.is_pending("connected_lmstudio"));
    }

    #[test]
    fn a_key_typed_into_the_empty_entry_keeps_it_editable() {
        let (mut page, mut env) = (ConfigModels::default(), env());
        let _ = page.update(Message::Setting(Setting::Draft("deepl_auth_key", json!("a"))), &mut env);
        assert!(page.editing.contains("deepl_auth_key"));
        let _ = page.update(Message::Setting(Setting::Draft("hf_endpoint", json!("https://x"))), &mut env);
        assert!(!page.editing.contains("hf_endpoint"));
    }
}
