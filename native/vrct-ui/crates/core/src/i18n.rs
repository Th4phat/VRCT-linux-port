//! UI strings from locales/*.yml (the React UI loads them with js-yaml + i18next: locales/config.js).
//!
//! `t("a.b.c")` looks the key up in the current language, then in English, then returns the key
//! itself (i18next's fallbackLng "en"). `{{name}}` is replaced by `t_with`'s values.
use std::collections::HashMap;

/// (code, file contents). The order is the Appearance tab's (ui_configs.js selectable_ui_languages).
const LOCALES: [(&str, &str); 5] = [
    ("en", include_str!("../../../../../locales/en.yml")),
    ("ja", include_str!("../../../../../locales/ja.yml")),
    ("ko", include_str!("../../../../../locales/ko.yml")),
    ("zh-Hant", include_str!("../../../../../locales/zh-Hant.yml")),
    ("zh-Hans", include_str!("../../../../../locales/zh-Hans.yml")),
];

/// The UI languages as (code, label) for the Appearance tab's dropdown.
pub const LANGUAGES: [(&str, &str); 5] =
    [("en", "English"), ("ja", "日本語"), ("ko", "한국어"), ("zh-Hant", "繁體中文"), ("zh-Hans", "简体中文")];

/// One language: dotted keys to strings, in file order.
#[derive(Default)]
struct Table {
    entries: Vec<(String, String)>,
    index: HashMap<String, usize>,
}

impl Table {
    fn get(&self, key: &str) -> Option<&str> {
        self.index.get(key).map(|&i| self.entries[i].1.as_str())
    }
}

/// shortcut: parses only the YAML the locale files use (nested maps by indentation, double-quoted
/// or plain scalars, # comments); a file that starts using more of YAML fails the test below.
fn parse(source: &str) -> Result<Table, String> {
    let mut table = Table::default();
    // (indent, key) of the maps the current line is inside
    let mut path: Vec<(usize, String)> = Vec::new();
    for (number, raw) in source.lines().enumerate() {
        let line = raw.trim_end();
        let content = line.trim_start();
        if content.is_empty() || content.starts_with('#') {
            continue;
        }
        let indent = line.len() - content.len();
        let (key, rest) = content.split_once(':').ok_or_else(|| format!("line {}: no ':'", number + 1))?;
        while path.last().is_some_and(|(i, _)| *i >= indent) {
            path.pop();
        }
        let rest = rest.trim();
        if rest.is_empty() {
            path.push((indent, key.trim().to_string()));
            continue;
        }
        let value = if rest.starts_with('"') {
            // a YAML double-quoted scalar uses JSON's escapes; anything after it is a comment
            let end = closing_quote(rest).ok_or_else(|| format!("line {}: unclosed string", number + 1))?;
            serde_json::from_str::<String>(&rest[..=end]).map_err(|e| format!("line {}: {e}", number + 1))?
        } else {
            rest.split(" #").next().unwrap_or(rest).trim().to_string()
        };
        let full: Vec<&str> = path.iter().map(|(_, k)| k.as_str()).chain([key.trim()]).collect();
        let full = full.join(".");
        table.index.insert(full.clone(), table.entries.len());
        table.entries.push((full, value));
    }
    Ok(table)
}

/// Index of the quote closing the string that starts at s[0].
fn closing_quote(s: &str) -> Option<usize> {
    let mut escaped = false;
    for (i, c) in s.char_indices().skip(1) {
        match c {
            '\\' if !escaped => escaped = true,
            '"' if !escaped => return Some(i),
            _ => escaped = false,
        }
    }
    None
}

/// Replaces `{{name}}` (i18next interpolation, no escaping) by its value; unknown names stay.
pub fn interpolate(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = template.to_string();
    for (name, value) in vars {
        out = out.replace(&format!("{{{{{name}}}}}"), value);
    }
    out
}

pub struct I18n {
    language: &'static str,
    tables: HashMap<&'static str, Table>,
}

impl Default for I18n {
    fn default() -> Self {
        let mut i18n = Self { language: "en", tables: HashMap::new() };
        i18n.load("en");
        i18n
    }
}

impl I18n {
    fn load(&mut self, code: &'static str) {
        if self.tables.contains_key(code) {
            return;
        }
        let source = LOCALES.iter().find(|(c, _)| *c == code).map(|(_, s)| *s).unwrap_or("");
        // a broken file leaves the language empty: every string falls back to English
        self.tables.insert(code, parse(source).unwrap_or_default());
    }

    /// The current language code ("en", "ja", ...).
    pub fn language(&self) -> &'static str {
        self.language
    }

    /// Switches the language (the backend's `ui_language`); an unknown code keeps English.
    pub fn set_language(&mut self, code: &str) {
        let Some((code, _)) = LOCALES.iter().find(|(c, _)| *c == code) else {
            self.language = "en";
            return;
        };
        self.load(code);
        self.language = code;
    }

    /// The string for `key` in the current language, else English, else the key.
    pub fn t(&self, key: &str) -> String {
        self.lookup(key).unwrap_or(key).to_string()
    }

    /// `t` with `{{name}}` replaced: `t_with("common_error.threshold_invalid_value", &[("min", "0"), ("max", "2000")])`.
    pub fn t_with(&self, key: &str, vars: &[(&str, &str)]) -> String {
        interpolate(self.lookup(key).unwrap_or(key), vars)
    }

    /// Whether `key` exists in the current language or English.
    pub fn has(&self, key: &str) -> bool {
        self.lookup(key).is_some()
    }

    fn lookup(&self, key: &str) -> Option<&str> {
        self.tables.get(self.language).and_then(|t| t.get(key)).or_else(|| self.tables.get("en").and_then(|t| t.get(key)))
    }

    /// Every (dotted key, string) under `prefix.` in `language`'s file, in file order (for the
    /// config search, which indexes `config_page.<tab>.*` like useConfigSearch.js).
    pub fn entries_under<'a>(&'a self, language: &str, prefix: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
        self.tables
            .get(language)
            .into_iter()
            .flat_map(|t| t.entries.iter())
            .filter(move |(k, _)| k.len() > prefix.len() && k.starts_with(prefix) && k.as_bytes()[prefix.len()] == b'.')
            .map(|(k, v)| (k.as_str(), v.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_locale_file_parses() {
        let en = parse(LOCALES[0].1).unwrap();
        for (code, source) in LOCALES {
            let table = parse(source).unwrap_or_else(|e| panic!("{code}: {e}"));
            assert!(table.entries.len() * 10 > en.entries.len() * 8, "{code} has few strings");
        }
        assert_eq!(en.get("common.go_back_button_label"), Some("Go Back"));
    }

    #[test]
    fn lookup_falls_back_and_interpolates() {
        let mut i18n = I18n::default();
        assert_eq!(i18n.t("common_error.threshold_invalid_value"), "You can set it with a value between {{min}} to {{max}}.");
        assert_eq!(
            i18n.t_with("common_error.threshold_invalid_value", &[("min", "0"), ("max", "2000")]),
            "You can set it with a value between 0 to 2000."
        );
        assert_eq!(i18n.t("no.such.key"), "no.such.key");
        i18n.set_language("ja");
        assert_eq!(i18n.language(), "ja");
        assert_ne!(i18n.t("common.go_back_button_label"), "Go Back");
        // ja.yml's plain (unquoted) scalars
        assert!(i18n.entries_under("ja", "config_page.others").any(|(_, v)| v.contains("Speaker2Chatbox")));
        i18n.set_language("xx");
        assert_eq!(i18n.language(), "en");
    }

    #[test]
    fn interpolation_keeps_unknown_names() {
        assert_eq!(interpolate("{{a}} and {{b}}", &[("a", "1")]), "1 and {{b}}");
    }
}
