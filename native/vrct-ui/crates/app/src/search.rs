//! The config page's search (useConfigSearch.js): an index built from the locale strings only, so no
//! page crate is involved. A hit jumps to its tab and scrolls to the row whose id is the setting key.
use vrct_ui_core::i18n::I18n;

/// The tabs searched (useConfigSearch.js VALID_TABS on Linux: no ocr, vr, hotkeys).
const TABS: [&str; 7] = ["device", "appearance", "translation", "transcription", "models", "others", "advanced_settings"];
/// The Models tab indexes its sections and footer only.
const MODELS_KEYS: [&str; 5] = ["whisper_models", "speech_models", "ctranslate2_models", "total_size", "hf_endpoint"];

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub tab: &'static str,
    pub setting_id: String,
    pub label: String,
    pub desc: String,
    targets: Vec<String>,
    /// (parent setting id, the option it needs): the row only shows when that option is chosen.
    pub prereq: Option<(&'static str, &'static str)>,
}

fn prereq(key: &str) -> Option<(&'static str, &'static str)> {
    let service = match key {
        "transcription_hint_words" | "whisper_weight_type" | "transcription_compute_device" => {
            return Some(("select_transcription_engine", "Whisper"))
        }
        "deepl_auth_key" => "DeepL",
        "plamo_auth_key" | "select_plamo_model" => "PLaMo",
        "gemini_auth_key" | "select_gemini_model" => "Gemini",
        "openai_auth_key" | "select_openai_model" => "OpenAI",
        "groq_auth_key" | "select_groq_model" => "Groq",
        "openrouter_auth_key" | "select_openrouter_model" => "OpenRouter",
        "lmstudio_connection_check" | "select_lmstudio_model" => "LM Studio",
        "ollama_connection_check" | "select_ollama_model" => "Ollama",
        "openai_compatible_url" | "openai_compatible_auth_key" | "select_openai_compatible_model" => "OpenAI Compatible",
        _ => return None,
    };
    Some(("translation_services", service))
}

/// `{{name}}` removed, trimmed (cleanTemplateStr).
fn clean(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        match rest[start..].find("}}") {
            Some(end) => rest = &rest[start + end + 2..],
            None => {
                rest = &rest[start..];
                break;
            }
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// The search index for the current UI language (rebuilt when it changes).
pub fn index(i18n: &I18n) -> Vec<Entry> {
    let language = i18n.language();
    let mut entries = Vec::new();
    for tab in TABS {
        let prefix = format!("config_page.{tab}");
        // (key, sub key or "" for a plain string, text) per language
        let split = |lang: &str| -> Vec<(String, String, String)> {
            i18n.entries_under(lang, &prefix)
                .map(|(k, v)| {
                    let rest = &k[prefix.len() + 1..];
                    let (key, sub) = rest.split_once('.').unwrap_or((rest, ""));
                    (key.to_string(), sub.to_string(), v.to_string())
                })
                .collect()
        };
        let current = split(language);
        let en = if language == "en" { Vec::new() } else { split("en") };
        let mut keys: Vec<String> = Vec::new();
        if tab == "models" {
            keys.extend(MODELS_KEYS.iter().map(|k| k.to_string()));
        } else {
            for (key, _, _) in current.iter().chain(&en) {
                if !keys.contains(key) {
                    keys.push(key.clone());
                }
            }
        }
        for key in keys {
            let of = |list: &[(String, String, String)], subs: &[&str]| -> Option<String> {
                subs.iter().find_map(|sub| list.iter().find(|(k, s, v)| *k == key && s == sub && !v.is_empty()).map(|(_, _, v)| v.clone()))
            };
            let plain = |list: &[(String, String, String)]| of(list, &[""]);
            let en_or_current = if en.is_empty() { &current } else { &en };
            let (cur_has, en_has) = (current.iter().any(|(k, ..)| *k == key), en_or_current.iter().any(|(k, ..)| *k == key));
            if !cur_has && !en_has {
                continue;
            }
            let labels = ["label", "label_for_automatic", "label_for_manual"];
            let descs = ["desc", "desc_for_automatic", "desc_for_manual"];
            let label = of(&current, &labels)
                .or_else(|| of(en_or_current, &labels))
                .or_else(|| plain(&current))
                .or_else(|| plain(en_or_current))
                .unwrap_or_else(|| key.clone());
            let desc = of(&current, &descs).or_else(|| of(en_or_current, &descs)).unwrap_or_default();
            let targets = current
                .iter()
                .chain(&en)
                .filter(|(k, ..)| *k == key)
                .map(|(_, _, v)| clean(v).to_lowercase())
                .filter(|s| !s.is_empty())
                .collect();
            entries.push(Entry { tab, prereq: prereq(&key), setting_id: key, label: clean(&label), desc: clean(&desc), targets });
        }
    }
    entries
}

/// The entries matching `query` (case-insensitive substring of any of their strings).
pub fn find<'a>(index: &'a [Entry], query: &str) -> Vec<&'a Entry> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    index.iter().filter(|e| e.targets.iter().any(|t| t.contains(&query))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_found_by_any_of_their_strings() {
        let mut i18n = I18n::default();
        let index = index(&i18n);
        let hits = find(&index, "  TRANSPARENCY ");
        assert_eq!(hits[0].tab, "appearance");
        assert_eq!(hits[0].setting_id, "transparency");
        assert_eq!(hits[0].label, "Transparency");
        assert!(find(&index, "").is_empty());
        // section labels are plain strings and searchable too
        assert!(find(&index, "speaker").iter().any(|e| e.setting_id == "section_label_speaker"));
        // the Models tab indexes its sections only
        assert!(index.iter().filter(|e| e.tab == "models").all(|e| MODELS_KEYS.contains(&e.setting_id.as_str())));
        // other languages also match the English text
        i18n.set_language("ja");
        let index = super::index(&i18n);
        let hit = find(&index, "transparency");
        assert_eq!(hit[0].setting_id, "transparency");
        assert_ne!(hit[0].label, "Transparency");
        assert_eq!(clean("Version {{version}} "), "Version");
    }
}
