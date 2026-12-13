//! One generic store keyed by the backend's name for a value (the `<name>` in `/get/data/<name>`,
//! `/set/data/<name>`, `/set/enable/<name>`, `/run/<name>`, ...), instead of the React UI's ~200 atoms
//! (store.js, ui_config_setter.js SETTINGS_ARRAY). Each entry has the value as the backend sent it
//! (serde_json::Value, no React `response_transform`) and the pending / ok / error state the widgets show.
use serde_json::{json, Map, Value};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    /// A value the backend confirmed (or a default nobody asked about yet).
    #[default]
    Ok,
    /// A request for it is on the way: widgets show a spinner and do not take input.
    Pending,
    /// The backend answered 400 and sent no value to restore.
    Error,
}

#[derive(Debug, Clone, Default)]
pub struct Entry {
    pub value: Value,
    pub state: State,
}

/// The `<name>` part of an endpoint: `/set/enable/translation` -> `translation`.
pub fn key_of(endpoint: &str) -> &str {
    endpoint.rsplit('/').next().unwrap_or(endpoint)
}

/// The weight lists (ui_config_setter.js `weight_download_status`): their key is `<kind>` and the
/// value an object `{weight id: {is_downloaded, progress, is_pending, error, awaiting_idle}}`.
pub const WEIGHT_KINDS: [&str; 6] =
    ["ctranslate2_weight", "whisper_weight", "speech_weight", "transducer_weight", "sensevoice_weight", "llm_weight"];

static NULL: Value = Value::Null;

#[derive(Default)]
pub struct Store {
    entries: HashMap<String, Entry>,
    /// Text being typed / a slider being dragged, not yet saved (useSaveButtonLogic, useSliderLogic).
    drafts: HashMap<String, Value>,
}

impl Store {
    /// The value (Null when the backend never sent it).
    pub fn get(&self, key: &str) -> &Value {
        self.entries.get(key).map_or(&NULL, |e| &e.value)
    }

    pub fn state(&self, key: &str) -> State {
        self.entries.get(key).map_or(State::Ok, |e| e.state)
    }

    pub fn is_pending(&self, key: &str) -> bool {
        self.state(key) == State::Pending
    }

    pub fn bool(&self, key: &str) -> bool {
        self.get(key).as_bool().unwrap_or(false)
    }

    /// The value as text ("" for Null; numbers as they print).
    pub fn str(&self, key: &str) -> String {
        value_text(self.get(key))
    }

    pub fn f64(&self, key: &str) -> f64 {
        let value = self.get(key);
        value.as_f64().or_else(|| value.as_str().and_then(|s| s.parse().ok())).unwrap_or(0.0)
    }

    /// A list of strings (`selectable_*_list` endpoints); an object gives its keys.
    pub fn strings(&self, key: &str) -> Vec<String> {
        match self.get(key) {
            Value::Array(items) => items.iter().map(value_text).collect(),
            Value::Object(map) => map.keys().cloned().collect(),
            _ => Vec::new(),
        }
    }

    /// Sets a value locally (state ok) without asking the backend.
    pub fn set(&mut self, key: &str, value: Value) {
        self.drafts.remove(key);
        self.entries.insert(key.to_string(), Entry { value, state: State::Ok });
    }

    pub fn set_state(&mut self, key: &str, state: State) {
        self.entries.entry(key.to_string()).or_default().state = state;
    }

    pub fn any_pending(&self) -> bool {
        self.entries.values().any(|e| e.state == State::Pending)
    }

    /// The unsaved edit of `key`, if any.
    pub fn draft(&self, key: &str) -> Option<&Value> {
        self.drafts.get(key)
    }

    /// The draft, else the stored value.
    pub fn draft_or_value(&self, key: &str) -> &Value {
        self.drafts.get(key).unwrap_or_else(|| self.get(key))
    }

    pub fn set_draft(&mut self, key: &str, value: Value) {
        self.drafts.insert(key.to_string(), value);
    }

    pub fn take_draft(&mut self, key: &str) -> Option<Value> {
        self.drafts.remove(key)
    }

    /// Applies a 200 answer or push. Returns endpoints the UI must request next (the React UI's
    /// follow-ups: `/get/data/model_list` after a download finished).
    pub fn apply(&mut self, endpoint: &str, result: &Value) -> Vec<&'static str> {
        if let Some(kind) = weight_kind(endpoint, "/run/download_progress_") {
            self.patch_weight(kind, result.get("weight_type"), |w| {
                w.insert("progress".into(), json!(result.get("progress").and_then(Value::as_f64).unwrap_or(0.0) * 100.0));
                w.insert("is_pending".into(), json!(true));
                w.insert("error".into(), Value::Null);
            });
            return Vec::new();
        }
        if let Some(kind) = weight_kind(endpoint, "/run/pending_") {
            self.patch_weight(kind, Some(result), |w| {
                w.insert("is_pending".into(), json!(true));
                w.insert("awaiting_idle".into(), json!(false));
                w.insert("error".into(), Value::Null);
            });
            return Vec::new();
        }
        if let Some(kind) = weight_kind(endpoint, "/run/downloaded_") {
            self.patch_weight(kind, Some(result), |w| {
                for (k, v) in [("is_downloaded", json!(true)), ("is_pending", json!(false)), ("progress", Value::Null),
                    ("error", Value::Null), ("awaiting_idle", json!(true))]
                {
                    w.insert(k.into(), v);
                }
            });
            return vec!["/get/data/model_list"];
        }
        if let Some(kind) = endpoint.strip_prefix("/get/data/selectable_").and_then(|s| s.strip_suffix("_type_dict")) {
            if let (Some(kind), Some(dict)) = (WEIGHT_KINDS.iter().find(|k| **k == kind), result.as_object()) {
                for (id, downloaded) in dict {
                    self.patch_weight(kind, Some(&json!(id)), |w| {
                        w.insert("is_downloaded".into(), downloaded.clone());
                    });
                }
            }
        }
        if endpoint != "/run/feed_watchdog" {
            self.set(key_of(endpoint), result.clone());
        }
        Vec::new()
    }

    /// A weight download failed (`/run/error_<kind>` with status 400; useModels.js receiveError).
    pub fn weight_failed(&mut self, endpoint: &str, details: &Value) -> bool {
        let Some(kind) = weight_kind(endpoint, "/run/error_") else { return false };
        let reason = details.get("reason").and_then(Value::as_str).filter(|r| ["network", "sha256", "disk_space"].contains(r));
        self.patch_weight(kind, details.get("weight_type"), |w| {
            for (k, v) in [("error", json!(format!("error_{}", reason.unwrap_or("download")))), ("progress", Value::Null),
                ("is_pending", json!(false)), ("awaiting_idle", json!(true))]
            {
                w.insert(k.into(), v);
            }
        });
        true
    }

    fn patch_weight(&mut self, kind: &str, id: Option<&Value>, patch: impl FnOnce(&mut Map<String, Value>)) {
        let Some(id) = id.and_then(Value::as_str) else { return };
        let entry = self.entries.entry(kind.to_string()).or_default();
        if !entry.value.is_object() {
            entry.value = json!({});
        }
        let item = entry.value.as_object_mut().unwrap().entry(id.to_string()).or_insert_with(|| {
            json!({"is_downloaded": false, "progress": null, "is_pending": false, "error": null, "awaiting_idle": false})
        });
        if let Some(item) = item.as_object_mut() {
            patch(item);
        }
    }
}

/// `/run/download_progress_ctranslate2_weight` with prefix `/run/download_progress_` -> `ctranslate2_weight`.
fn weight_kind(endpoint: &str, prefix: &str) -> Option<&'static str> {
    let rest = endpoint.strip_prefix(prefix)?;
    WEIGHT_KINDS.iter().find(|k| **k == rest).copied()
}

/// A JSON value as the text a widget shows.
pub fn value_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_land_under_the_endpoint_name() {
        let mut store = Store::default();
        store.set_state("auto_mic_select", State::Pending);
        store.set_draft("auto_mic_select", json!(false));
        store.apply("/set/disable/auto_mic_select", &json!(false));
        assert_eq!((store.bool("auto_mic_select"), store.state("auto_mic_select")), (false, State::Ok));
        assert_eq!(store.draft("auto_mic_select"), None);
        store.apply("/get/data/selectable_mic_device_list", &json!(["a", "b"]));
        assert_eq!(store.strings("selectable_mic_device_list"), ["a", "b"]);
        store.apply("/run/feed_watchdog", &json!(true));
        assert_eq!(store.get("feed_watchdog"), &Value::Null);
        assert_eq!(store.str("missing"), "");
        assert_eq!(key_of("/get/data/ui_scaling"), "ui_scaling");
    }

    #[test]
    fn weight_progress_and_completion() {
        let mut store = Store::default();
        store.apply("/get/data/selectable_whisper_weight_type_dict", &json!({"tiny": false, "base": true}));
        assert_eq!(store.get("whisper_weight")["base"]["is_downloaded"], json!(true));
        store.apply("/run/download_progress_whisper_weight", &json!({"weight_type": "tiny", "progress": 0.5}));
        assert_eq!(store.get("whisper_weight")["tiny"]["progress"], json!(50.0));
        assert_eq!(store.apply("/run/downloaded_whisper_weight", &json!("tiny")), ["/get/data/model_list"]);
        let tiny = &store.get("whisper_weight")["tiny"];
        assert_eq!((tiny["is_downloaded"].clone(), tiny["progress"].clone()), (json!(true), Value::Null));
        assert!(store.weight_failed("/run/error_whisper_weight", &json!({"weight_type": "base", "reason": "sha256"})));
        assert_eq!(store.get("whisper_weight")["base"]["error"], json!("error_sha256"));
        assert!(!store.weight_failed("/run/error_unknown", &json!({})));
    }
}
