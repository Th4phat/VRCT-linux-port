//! Language presets (useLanguageSettings.js, languageMutations.js): the request bodies the sidebar
//! sends and the one-write-at-a-time rule. The VR panel's half of the coordinator (request ids,
//! snapshots, VR results) is left out: on the desktop only this page writes language settings.
use vrct_ui_core::{json, Env, State, Value};

/// The values a language write depends on (languageMutations.js getAtoms). A write waits until all
/// of them are confirmed; after a failed write they are all fetched again.
pub const KEYS: [&str; 5] = [
    "selected_tab_no",
    "selected_your_languages",
    "selected_target_languages",
    "selected_translation_engines",
    "selectable_translation_engines",
];

/// ui_configs.js translator_status on Linux (Google, Bing and Papago are Windows-only): id, label.
pub const TRANSLATORS: [(&str, &str); 10] = [
    ("CTranslate2", "AI\nCTranslate2 / LLM"),
    ("DeepL_API", "DeepL API"),
    ("Plamo_API", "Plamo API"),
    ("Gemini_API", "Gemini API"),
    ("OpenAI_API", "OpenAI API"),
    ("Groq_API", "Groq API"),
    ("OpenRouter_API", "OpenRouter API"),
    ("LMStudio", "LMStudio"),
    ("Ollama", "Ollama"),
    ("OpenAI_Compatible", "OpenAI Compatible"),
];

/// The write in flight (languageMutationCoordinator.js inFlight): its endpoint.
#[derive(Debug, Default)]
pub struct Mutation {
    in_flight: Option<String>,
}

impl Mutation {
    /// canChangeLanguageSettings: nothing in flight and every value confirmed.
    pub fn can_change(&self, env: &Env) -> bool {
        self.in_flight.is_none() && KEYS.iter().all(|k| env.store.state(k) == State::Ok)
    }

    /// Sends a language write; its values are pending until the answer. false: not now.
    pub fn send(&mut self, env: &mut Env, endpoint: &str, data: Option<Value>) -> bool {
        if !self.can_change(env) {
            return false;
        }
        let affected = affected(endpoint);
        for key in affected {
            env.store.set_state(key, State::Pending);
        }
        if !env.send(endpoint, data) {
            // failLanguageMutationBeforeSend: no backend
            for key in affected {
                env.store.set_state(key, State::Error);
            }
            return false;
        }
        self.in_flight = Some(endpoint.to_string());
        true
    }

    /// receiveLanguageMutation: the final answer to the write in flight releases it; a failed one
    /// fetches every language value again. A failed read leaves its value in the error state.
    pub fn receive(&mut self, env: &mut Env, status: i64, endpoint: &str) {
        let finished = self.in_flight.as_deref() == Some(endpoint) && [200, 400, 404, 423, 500].contains(&status);
        if finished {
            self.in_flight = None;
            if status != 200 {
                for key in KEYS {
                    env.get(key);
                }
            }
        } else if status != 200 {
            if let Some(key) = endpoint.strip_prefix("/get/data/").filter(|k| KEYS.contains(k)) {
                env.store.set_state(key, State::Error);
            }
        }
    }
}

/// languageMutations.js affectedAtoms
fn affected(endpoint: &str) -> &'static [&'static str] {
    match endpoint.rsplit('/').next() {
        Some("selected_tab_no") => &["selected_tab_no"],
        Some("selected_your_languages") => &["selected_your_languages"],
        Some("selected_target_languages") => &["selected_target_languages"],
        Some("selected_translation_engines") => &["selected_translation_engines"],
        _ => &["selected_your_languages", "selected_target_languages"],
    }
}

/// The selected preset ("1".."3").
pub fn tab(env: &Env) -> String {
    let tab = env.store.str("selected_tab_no");
    if tab.is_empty() { "1".into() } else { tab }
}

/// `{language, country, enable}` of your language (key "1") or a target ("1".."3") in `tab`.
pub fn slot<'a>(env: &'a Env, store_key: &str, tab: &str, key: &str) -> &'a Value {
    &env.store.get(store_key)[tab][key]
}

pub fn enabled(slot: &Value) -> bool {
    slot["enable"] == json!(true)
}

/// A child object of `value`, created when missing (a value that is not an object is replaced).
fn object<'a>(value: &'a mut Value, key: &str) -> &'a mut Value {
    if !value.is_object() {
        *value = json!({});
    }
    let child = value.as_object_mut().unwrap().entry(key.to_string()).or_insert_with(|| json!({}));
    if !child.is_object() {
        *child = json!({});
    }
    child
}

/// setSelectedYourLanguages: the preset's language, fixed key "1".
pub fn with_your_language(your: &Value, tab: &str, language: &str, country: &str) -> Value {
    let mut all = your.clone();
    *object(&mut all, tab) = json!({"1": {"language": language, "country": country, "enable": true}});
    all
}

/// setSelectedTargetLanguages: target `key` of the preset (its enable flag kept).
pub fn with_target_language(target: &Value, tab: &str, key: &str, language: &str, country: &str) -> Value {
    let mut all = target.clone();
    let slot = object(object(&mut all, tab), key);
    slot["language"] = json!(language);
    slot["country"] = json!(country);
    all
}

/// addTargetLanguage (2, then 3) / removeTargetLanguage (3, then 2).
pub fn with_target_enabled(target: &Value, tab: &str, add: bool) -> Value {
    let preset = &target[tab];
    let key = if add {
        if enabled(&preset["2"]) { "3" } else { "2" }
    } else if preset["3"]["enable"] == json!(false) {
        "2"
    } else {
        "3"
    };
    let mut all = target.clone();
    object(object(&mut all, tab), key)["enable"] = json!(add);
    all
}

/// setSelectedTranslationEngines
pub fn with_engine(engines: &Value, tab: &str, engine: &str) -> Value {
    let mut all = if engines.is_object() { engines.clone() } else { json!({}) };
    all[tab] = json!(engine);
    all
}

/// TranslatorSelectorOpenButton checkIsSelectedSameLanguage: your language is also an enabled target.
pub fn same_language(env: &Env, tab: &str) -> bool {
    let your = slot(env, "selected_your_languages", tab, "1");
    ["1", "2", "3"].iter().any(|k| {
        let target = slot(env, "selected_target_languages", tab, k);
        enabled(target) && target["language"] == your["language"] && target["country"] == your["country"]
    })
}

/// The label of a translator id (the id itself when unknown).
pub fn translator_label(id: &str) -> &str {
    TRANSLATORS.iter().find(|(i, _)| *i == id).map_or(id, |(_, label)| label)
}

/// LanguageSelector groupLanguagesByFirstLetter: (letter, [(language, country)]) in list order.
pub fn group_by_letter(list: &Value) -> Vec<(String, Vec<(&str, &str)>)> {
    let mut groups: Vec<(String, Vec<(&str, &str)>)> = Vec::new();
    for item in list.as_array().into_iter().flatten() {
        let (Some(language), country) = (item["language"].as_str(), item["country"].as_str().unwrap_or("")) else { continue };
        let letter: String = language.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
        match groups.iter_mut().find(|(l, _)| *l == letter) {
            Some((_, items)) => items.push((language, country)),
            None => groups.push((letter, vec![(language, country)])),
        }
    }
    groups
}

/// CSS `column-width` with balanced columns: splits the groups (weighted by their rows) into at most
/// `columns` runs in order. Returns the group indices of each column.
pub fn balance(weights: &[usize], columns: usize) -> Vec<Vec<usize>> {
    let total: usize = weights.iter().sum();
    let columns = columns.max(1);
    let target = total.div_ceil(columns);
    let mut out: Vec<Vec<usize>> = vec![Vec::new()];
    let mut height = 0;
    for (i, weight) in weights.iter().enumerate() {
        if height > 0 && height + weight > target && out.len() < columns {
            out.push(Vec::new());
            height = 0;
        }
        out.last_mut().unwrap().push(i);
        height += weight;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use vrct_ui_core::Response;

    fn target() -> Value {
        json!({"1": {
            "1": {"language": "English", "country": "United States", "enable": true},
            "2": {"language": "English", "country": "United States", "enable": false},
            "3": {"language": "English", "country": "United States", "enable": false},
        }})
    }

    #[test]
    fn add_and_remove_targets_in_order() {
        let two = with_target_enabled(&target(), "1", true);
        assert_eq!(two["1"]["2"]["enable"], json!(true));
        let three = with_target_enabled(&two, "1", true);
        assert_eq!(three["1"]["3"]["enable"], json!(true));
        let back = with_target_enabled(&three, "1", false);
        assert_eq!((back["1"]["2"]["enable"].clone(), back["1"]["3"]["enable"].clone()), (json!(true), json!(false)));
        assert_eq!(with_target_enabled(&back, "1", false), target());
    }

    #[test]
    fn language_bodies_keep_the_other_presets() {
        let your = json!({"1": {"1": {"language": "Japanese", "country": "Japan", "enable": true}}, "2": {"x": 1}});
        let set = with_your_language(&your, "1", "Korean", "South Korea");
        assert_eq!(set["1"]["1"], json!({"language": "Korean", "country": "South Korea", "enable": true}));
        assert_eq!(set["2"], json!({"x": 1}));
        let set = with_target_language(&target(), "1", "2", "French", "France");
        assert_eq!(set["1"]["2"], json!({"language": "French", "country": "France", "enable": false}));
        assert_eq!(set["1"]["1"]["language"], json!("English"));
        // a missing preset is created, never a panic
        assert_eq!(with_target_language(&Value::Null, "2", "1", "A", "B")["2"]["1"]["country"], json!("B"));
        assert_eq!(with_engine(&json!({"1": "CTranslate2"}), "2", "DeepL_API"), json!({"1": "CTranslate2", "2": "DeepL_API"}));
    }

    fn ready_env() -> Env {
        let mut env = Env::new(None);
        env.receive(Response { status: 200, endpoint: "/get/data/selected_target_languages".into(), result: target() });
        env
    }

    #[test]
    fn one_write_at_a_time_and_a_failure_resyncs() {
        let mut env = ready_env();
        let mut mutation = Mutation::default();
        assert!(mutation.can_change(&env));
        // no backend: the write fails before it is sent
        assert!(!mutation.send(&mut env, "/set/data/selected_tab_no", Some(json!("2"))));
        assert_eq!(env.store.state("selected_tab_no"), State::Error);
        assert!(!mutation.can_change(&env));

        env.store.set_state("selected_tab_no", State::Ok);
        mutation.in_flight = Some("/run/swap_your_language_and_target_language".into());
        assert!(!mutation.can_change(&env));
        // another endpoint's answer does not release it
        mutation.receive(&mut env, 200, "/set/data/selected_tab_no");
        assert!(!mutation.can_change(&env));
        env.unsent.clear();
        mutation.receive(&mut env, 500, "/run/swap_your_language_and_target_language");
        let gets: Vec<&str> = env.unsent.iter().map(|(e, _)| e.as_str()).collect();
        assert_eq!(gets.len(), 5);
        assert!(gets.contains(&"/get/data/selectable_translation_engines"));
        assert!(env.store.is_pending("selected_your_languages"));
        assert!(!mutation.can_change(&env));
        // a failed read stays in error
        mutation.receive(&mut env, 423, "/get/data/selected_your_languages");
        assert_eq!(env.store.state("selected_your_languages"), State::Error);
    }

    #[test]
    fn same_language_only_counts_enabled_targets() {
        let mut env = ready_env();
        let your = json!({"1": {"1": {"language": "English", "country": "United States", "enable": true}}});
        env.receive(Response { status: 200, endpoint: "/get/data/selected_your_languages".into(), result: your });
        assert!(same_language(&env, "1"));
        let other = with_target_language(&target(), "1", "1", "Japanese", "Japan");
        env.store.set("selected_target_languages", other);
        assert!(!same_language(&env, "1"), "target 2 is the same language but disabled");
    }

    #[test]
    fn languages_grouped_and_columns_balanced() {
        let list = json!([{"language": "Afrikaans", "country": "South Africa"}, {"language": "arabic", "country": "Egypt"},
            {"language": "Basque", "country": "Spain"}]);
        let groups = group_by_letter(&list);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0], ("A".to_string(), vec![("Afrikaans", "South Africa"), ("arabic", "Egypt")]));
        assert_eq!(balance(&[3, 3, 3, 3], 2), vec![vec![0, 1], vec![2, 3]]);
        assert_eq!(balance(&[10, 1, 1], 3), vec![vec![0], vec![1, 2]]);
        assert_eq!(balance(&[1, 1], 0), vec![vec![0, 1]]);
        assert_eq!(translator_label("Ollama"), "Ollama");
        assert_eq!(translator_label("Google"), "Google");
    }
}
