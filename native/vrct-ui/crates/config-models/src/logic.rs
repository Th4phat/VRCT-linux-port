//! The tabs' rules without any widget: model rows (modelInventory.js), speech.cpp languages
//! (usedSpeechLanguages.js), compute devices (computeDeviceOptions.js). Values stay the backend's JSON.
use std::collections::BTreeMap;
use vrct_ui_core::serde_json::Map;
use vrct_ui_core::{json, Value};

// ----------------------------------------------------------------------------------- model rows

/// The store keys of the weight lists and the model_list families each holds (splitModelRows).
pub const KINDS: [(&str, &[&str]); 6] = [
    ("whisper_weight", &["whisper"]),
    ("speech_weight", &["speech"]),
    ("ctranslate2_weight", &["m2m100", "nllb"]),
    ("transducer_weight", &["transducer"]),
    ("sensevoice_weight", &["sensevoice"]),
    ("llm_weight", &["llm"]),
];

/// The weight list a model_list family belongs to (None: a family the UI does not know).
pub fn kind_of_family(family: &str) -> Option<&'static str> {
    KINDS.iter().find(|(_, families)| families.contains(&family)).map(|(kind, _)| *kind)
}

/// 1024-based like the model lists (Whisper base = 141 MB): GB with 2 decimals, else MB with 1,
/// as Intl.NumberFormat writes them (grouped thousands, no space before the unit in Korean).
pub fn format_model_size(bytes: f64, language: &str) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let gb = bytes >= 1024.0 * MB;
    let (value, digits, unit) = if gb { (bytes / (1024.0 * MB), 2, "GB") } else { (bytes / MB, 1, "MB") };
    let fixed = format!("{value:.digits$}");
    let fixed = if fixed.contains('.') { fixed.trim_end_matches('0').trim_end_matches('.') } else { &fixed };
    let (int, frac) = fixed.split_once('.').map_or((fixed, None), |(i, f)| (i, Some(f)));
    let mut grouped = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    if let Some(frac) = frac {
        grouped = format!("{grouped}.{frac}");
    }
    format!("{grouped}{}{unit}", if language == "ko" { "" } else { " " })
}

/// reconcileWeights: the weights of `rows` (model_list rows of one kind), keeping what the UI knew of
/// each (progress while it downloads, is_deleting, error); ids no longer listed are dropped.
pub fn reconcile(previous: &Value, rows: &[&Value]) -> Value {
    let mut out = Map::new();
    for row in rows {
        let Some(id) = row["id"].as_str() else { continue };
        let mut weight = previous.get(id).and_then(Value::as_object).cloned().unwrap_or_default();
        let downloading = row["downloading"].as_bool().unwrap_or(false);
        let progress = if downloading { weight.get("progress").cloned().unwrap_or(Value::Null) } else { Value::Null };
        let awaiting = downloading && weight.get("awaiting_idle").and_then(Value::as_bool).unwrap_or(false);
        weight.insert("is_downloaded".into(), json!(row["installed"].as_bool().unwrap_or(false)));
        weight.insert("is_pending".into(), json!(downloading));
        weight.insert("progress".into(), progress);
        weight.insert("awaiting_idle".into(), json!(awaiting));
        out.insert(id.to_string(), Value::Object(weight));
    }
    Value::Object(out)
}

pub fn flag(weight: &Value, key: &str) -> bool {
    weight.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// The progress in percent, None when not downloading with a known progress.
pub fn progress(weight: &Value) -> Option<f64> {
    weight.get("progress").and_then(Value::as_f64)
}

pub fn is_downloading(weight: &Value) -> bool {
    flag(weight, "is_pending") || progress(weight).is_some()
}

/// The error locale key's last part (`error_network`), if the row failed.
pub fn error(weight: &Value) -> Option<&str> {
    weight.get("error").and_then(Value::as_str).filter(|e| !e.is_empty())
}

/// getModelStatus: the row's state as its locale key under config_page.models.
pub fn model_status(id: &str, weight: &Value, row: Option<&Value>, selected: &str) -> &'static str {
    let row_flag = |key: &str| row.is_some_and(|r| flag(r, key));
    if is_downloading(weight) {
        "downloading"
    } else if flag(weight, "is_downloaded") {
        if id == selected || row_flag("in_use") { "in_use" } else { "downloaded" }
    } else if row_flag("partial") {
        "partially_downloaded"
    } else {
        "not_downloaded"
    }
}

/// "a, b、c" -> ["a", "b", "c"]: the languages field of the add form (parseLanguages).
pub fn parse_languages(text: &str) -> Vec<String> {
    text.split([',', '、', '，']).map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
}

// ----------------------------------------------------------------------------------- speech.cpp

fn is_supported(selectable: &Value, language: &str) -> bool {
    selectable.get(language).and_then(Value::as_array).is_some_and(|ids| !ids.is_empty())
}

/// Languages of one preset tab (your languages first, then targets), enabled, without duplicates,
/// that some speech.cpp model supports.
pub fn used_speech_languages(your: &Value, target: &Value, selectable: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for slots in [your, target] {
        for slot in slots.as_object().into_iter().flat_map(|m| m.values()) {
            let Some(language) = slot["language"].as_str().filter(|_| flag(slot, "enable")) else { continue };
            if !out.iter().any(|l| l == language) && is_supported(selectable, language) {
                out.push(language.to_string());
            }
        }
    }
    out
}

/// The rows of the speech.cpp section: in use, assigned, waiting for a download, added by hand.
pub fn speech_row_languages(used: &[String], assigned: &Value, pending: &BTreeMap<String, String>, added: &[String], selectable: &Value) -> Vec<String> {
    let assigned = assigned.as_object().into_iter().flat_map(|m| m.keys());
    let mut out: Vec<String> = Vec::new();
    for language in used.iter().chain(assigned).chain(pending.keys()).chain(added) {
        if !out.contains(language) && is_supported(selectable, language) {
            out.push(language.clone());
        }
    }
    out
}

/// What "Add a language" offers: supported languages not shown yet.
pub fn addable_speech_languages(selectable: &Value, shown: &[String]) -> Vec<String> {
    selectable.as_object().into_iter().flat_map(|m| m.keys()).filter(|l| is_supported(selectable, l) && !shown.contains(l)).cloned().collect()
}

/// The models a language supports with "installed" / "downloading" / "missing", installed first.
pub fn speech_model_choices(supported: &Value, weights: &Value) -> Vec<(String, &'static str)> {
    let mut choices: Vec<(String, &'static str)> = supported
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|id| {
            let weight = &weights[id];
            let status = if flag(weight, "is_downloaded") { "installed" } else if flag(weight, "is_pending") { "downloading" } else { "missing" };
            (id.to_string(), status)
        })
        .collect();
    choices.sort_by_key(|(_, status)| *status != "installed"); // stable: catalog order kept in each group
    choices
}

/// Display name and the trait's locale key (`traits.<key>`) of a speech.cpp model.
pub fn speech_model_info(id: &str, language_count: usize) -> (String, Option<&'static str>) {
    match id {
        "haas-ja-v1.0" => ("Haas-ja v1.0".into(), Some("ja_fast")),
        "qwen3-asr-1.7b" => ("Qwen3-ASR 1.7B".into(), Some("multilingual")),
        _ => (id.to_string(), (language_count > 1).then_some("multilingual")),
    }
}

/// Assignments waiting for a download: an installed model becomes an assignment (the whole object, as
/// the backend replaces it), a failed or cancelled download drops its wait.
pub fn resolve_pending_speech(pending: &BTreeMap<String, String>, weights: &Value, assigned: &Value) -> (Option<Value>, BTreeMap<String, String>) {
    let mut remaining = BTreeMap::new();
    let mut assignments: Option<Value> = None;
    for (language, id) in pending {
        match weights.get(id) {
            Some(w) if flag(w, "is_downloaded") => {
                let all = assignments.get_or_insert_with(|| if assigned.is_object() { assigned.clone() } else { json!({}) });
                all[language] = json!(id);
            }
            Some(w) if error(w).is_some() || !is_downloading(w) => {}
            _ => {
                remaining.insert(language.clone(), id.clone());
            }
        }
    }
    (assignments, remaining)
}

/// The per-model server state of `model` (speech_server_state.models), None when stopped or unknown.
pub fn speech_row_status<'a>(server: &'a Value, model: Option<&str>) -> Option<&'a Value> {
    model.and_then(|id| server.get("models")?.get(id)).filter(|s| s["state"] != "stopped")
}

/// model id -> the languages assigned to it (the Models tab).
pub fn speech_assigned_languages(assigned: &Value) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (language, id) in assigned.as_object().into_iter().flatten() {
        if let Some(id) = id.as_str() {
            out.entry(id.to_string()).or_default().push(language.clone());
        }
    }
    out
}

// ----------------------------------------------------------------------------------- compute devices

/// (index, label) of each device with a name; a name used twice gets ":0", ":1".
pub fn device_labels(devices: &Value) -> Vec<(String, String)> {
    let list = devices.as_array().map(Vec::as_slice).unwrap_or_default();
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    let mut out = Vec::new();
    for (i, device) in list.iter().enumerate() {
        let Some(name) = name_of(device) else { continue };
        let label = if list.iter().filter(|d| name_of(d) == Some(name)).count() > 1 {
            let n = seen.entry(name).or_default();
            *n += 1;
            format!("{name}:{}", *n - 1)
        } else {
            name.to_string()
        };
        out.push((i.to_string(), label));
    }
    out
}

fn name_of(device: &Value) -> Option<&str> {
    device["device_name"].as_str().filter(|n| !n.is_empty())
}

/// The index of the selected device in the list (same device, index and name).
pub fn selected_device(devices: &Value, selected: &Value) -> Option<usize> {
    devices.as_array()?.iter().position(|d| {
        ["device", "device_index", "device_name"].iter().all(|k| d.get(*k).is_some() && d.get(*k) == selected.get(*k))
    })
}

const COMPUTE_ORDER: [&str; 9] = ["auto", "int8", "int8_bfloat16", "int8_float16", "int8_float32", "bfloat16", "float16", "int16", "float32"];

/// The compute types of a device in the usual order, unknown ones dropped, as (id, label key, type name):
/// first "auto" -> type_template_auto, the second -> _low, the last -> _high, others their id.
pub fn compute_types(types: &Value) -> Vec<(String, Option<&'static str>)> {
    let have: Vec<&str> = types.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let ordered: Vec<&str> = COMPUTE_ORDER.into_iter().filter(|t| have.contains(t)).collect();
    let n = ordered.len();
    ordered
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let template = if i == 0 && *id == "auto" {
                Some("type_template_auto")
            } else if i == 1 {
                Some("type_template_low")
            } else if i == n - 1 {
                Some("type_template_high")
            } else {
                None
            };
            (id.to_string(), template)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_as_intl_writes_them() {
        assert_eq!(format_model_size(147882941.0, "en"), "141 MB");
        assert_eq!(format_model_size(1530571735.0, "ja"), "1.43 GB");
        assert_eq!(format_model_size(1023.5 * 1024.0 * 1024.0, "en"), "1,023.5 MB");
        assert_eq!(format_model_size(2.0 * 1024.0 * 1024.0 * 1024.0, "ko"), "2GB");
        assert_eq!(format_model_size(0.0, "en"), "0 MB");
    }

    #[test]
    fn rows_reconcile_into_weights() {
        let previous = json!({"tiny": {"progress": 40.0, "awaiting_idle": true, "error": "error_network"}, "gone": {}});
        let rows = [json!({"id": "tiny", "installed": false, "downloading": true}), json!({"id": "base", "installed": true, "downloading": false})];
        let out = reconcile(&previous, &rows.iter().collect::<Vec<_>>());
        assert_eq!(out["tiny"], json!({"progress": 40.0, "awaiting_idle": true, "error": "error_network", "is_downloaded": false, "is_pending": true}));
        assert_eq!(out["base"], json!({"progress": null, "awaiting_idle": false, "is_downloaded": true, "is_pending": false}));
        assert!(out.get("gone").is_none());
        // a finished download stops waiting for the worker to go idle
        let done = reconcile(&out, &[&json!({"id": "tiny", "installed": true, "downloading": false})]);
        assert_eq!((done["tiny"]["awaiting_idle"].clone(), done["tiny"]["progress"].clone()), (json!(false), Value::Null));
        assert_eq!(kind_of_family("nllb"), Some("ctranslate2_weight"));
        assert_eq!(kind_of_family("sensevoice"), Some("sensevoice_weight"));
        assert_eq!(kind_of_family("tts"), None);
    }

    #[test]
    fn model_status_follows_get_model_status() {
        let row = json!({"in_use": false, "partial": true});
        assert_eq!(model_status("a", &json!({"is_pending": true}), None, ""), "downloading");
        assert_eq!(model_status("a", &json!({"progress": 3.0}), None, ""), "downloading");
        assert_eq!(model_status("a", &json!({"is_downloaded": true}), None, "a"), "in_use");
        assert_eq!(model_status("a", &json!({"is_downloaded": true}), Some(&json!({"in_use": true})), "b"), "in_use");
        assert_eq!(model_status("a", &json!({"is_downloaded": true}), Some(&row), "b"), "downloaded");
        assert_eq!(model_status("a", &json!({}), Some(&row), "b"), "partially_downloaded");
        assert_eq!(model_status("a", &json!({}), None, "b"), "not_downloaded");
        assert_eq!(parse_languages(" Japanese, English、Korean，, "), ["Japanese", "English", "Korean"]);
    }

    fn slot(language: &str, enable: bool) -> Value {
        json!({"language": language, "country": "x", "enable": enable})
    }

    #[test]
    fn speech_languages() {
        let your = json!({"1": slot("Japanese", true)});
        let target = json!({"1": slot("English", true), "2": slot("Japanese", true), "3": slot("Korean", false), "4": slot("Klingon", true)});
        let models = json!({"English": ["a"], "Japanese": ["a"], "Korean": ["a"]});
        assert_eq!(used_speech_languages(&your, &target, &models), ["Japanese", "English"]);
        assert!(used_speech_languages(&Value::Null, &Value::Null, &Value::Null).is_empty());

        let selectable = json!({"Japanese": ["haas", "qwen"], "English": ["qwen"], "Korean": []});
        let pending = BTreeMap::from([("Japanese".to_string(), "qwen".to_string())]);
        let rows = speech_row_languages(&["Japanese".into()], &json!({"English": "qwen", "Klingon": "x"}), &pending,
            &["Korean".into(), "English".into()], &selectable);
        assert_eq!(rows, ["Japanese", "English"]);
        assert_eq!(addable_speech_languages(&selectable, &["Japanese".into()]), ["English"]);

        let weights = json!({"haas": {"is_downloaded": true}, "qwen": {"is_pending": true}});
        assert_eq!(speech_model_choices(&json!(["qwen", "haas"]), &weights), [("haas".into(), "installed"), ("qwen".into(), "downloading")]);
        assert_eq!(speech_model_choices(&json!(["x"]), &json!({})), [("x".into(), "missing")]);
        assert_eq!(speech_model_info("haas-ja-v1.0", 1), ("Haas-ja v1.0".into(), Some("ja_fast")));
        assert_eq!(speech_model_info("mine", 3), ("mine".into(), Some("multilingual")));
        assert_eq!(speech_model_info("mine", 1).1, None);
    }

    #[test]
    fn pending_speech_resolves_on_download() {
        let pending = BTreeMap::from([
            ("Japanese".to_string(), "haas".to_string()),
            ("English".to_string(), "qwen".to_string()),
            ("Korean".to_string(), "bad".to_string()),
        ]);
        let weights = json!({"haas": {"is_downloaded": true}, "qwen": {"is_pending": true}, "bad": {"error": "error_network"}});
        let (assignments, rest) = resolve_pending_speech(&pending, &weights, &json!({"French": "qwen"}));
        assert_eq!(assignments, Some(json!({"French": "qwen", "Japanese": "haas"})));
        assert_eq!(rest, BTreeMap::from([("English".to_string(), "qwen".to_string())]));
        let server = json!({"models": {"haas": {"state": "ready"}, "qwen": {"state": "stopped"}}});
        assert_eq!(speech_row_status(&server, Some("haas")), Some(&json!({"state": "ready"})));
        assert_eq!(speech_row_status(&server, Some("qwen")), None);
        assert_eq!(speech_row_status(&json!({"state": "stopped"}), Some("haas")), None);
        assert_eq!(speech_assigned_languages(&json!({"English": "q", "French": "q"}))["q"], ["English", "French"]);
    }

    #[test]
    fn compute_devices() {
        let devices = json!([
            {"device": "cpu", "device_index": 0, "device_name": "cpu", "compute_types": ["float32", "auto", "int8", "weird"]},
            {"device": "cuda", "device_index": 0, "device_name": "GPU", "compute_types": []},
            {"device": "cuda", "device_index": 1, "device_name": "GPU", "compute_types": []},
            {"device": "", "device_index": 0, "device_name": "", "compute_types": [""]},
        ]);
        assert_eq!(device_labels(&devices), [("0".into(), "cpu".into()), ("1".into(), "GPU:0".into()), ("2".into(), "GPU:1".into())]);
        assert_eq!(selected_device(&devices, &json!({"device": "cuda", "device_index": 1, "device_name": "GPU"})), Some(2));
        assert_eq!(selected_device(&devices, &Value::Null), None);
        let types = compute_types(&devices[0]["compute_types"]);
        assert_eq!(types, [("auto".into(), Some("type_template_auto")), ("int8".into(), Some("type_template_low")), ("float32".into(), Some("type_template_high"))]);
    }
}
