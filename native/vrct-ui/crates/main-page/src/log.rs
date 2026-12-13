//! The message log (useMessage.js): sent, received and system messages, newest last.
use std::collections::VecDeque;
use vrct_ui_core::Value;

/// shortcut: the React log keeps every message; older ones are dropped here to bound memory and the
/// per-update rebuild. Raise it (or virtualise the list) if users need a longer scroll-back.
pub const MAX_ENTRIES: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Sent,
    Received,
    System,
}

/// One word of a transliterated message: the text and the reading shown above it (ruby).
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub orig: String,
    pub ruby: Option<String>,
}

/// A message or one of its translations.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Line {
    pub message: String,
    /// Empty: show `message` as is.
    pub tokens: Vec<Token>,
}

impl Line {
    fn plain(message: &str) -> Self {
        Self { message: message.to_string(), tokens: Vec::new() }
    }

    /// `{message, transliteration: [{orig, hira, hepburn}]}`; the reading as MessageWithTransliteration picks it.
    fn from_value(value: &Value) -> Self {
        let text = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
        let tokens = value["transliteration"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| {
                let (orig, hira, hepburn) = (text(t, "orig"), text(t, "hira"), text(t, "hepburn"));
                let ruby = if !hira.is_empty() && hira == orig && !hepburn.is_empty() {
                    None // the reading is the text itself (romaji only on hover in React)
                } else if !hira.is_empty() && !hepburn.is_empty() {
                    Some(hira)
                } else {
                    Some(if hepburn.is_empty() { hira } else { hepburn }).filter(|r| !r.is_empty() && *r != orig)
                };
                Token { orig, ruby }
            })
            .collect();
        Self { message: text(value, "message"), tokens }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: String,
    pub category: Category,
    /// A typed message the backend has not answered yet.
    pub pending: bool,
    /// Received from the screen (OCR) rather than the speaker.
    pub ocr: bool,
    /// "HH:MM", local time.
    pub time: String,
    pub original: Line,
    pub translations: Vec<Line>,
}

#[derive(Debug, Default)]
pub struct Log {
    pub entries: VecDeque<Entry>,
    next_id: u64,
}

impl Log {
    fn push(&mut self, entry: Entry) {
        if self.entries.len() == MAX_ENTRIES {
            self.entries.pop_front();
        }
        self.entries.push_back(entry);
    }

    fn new_id(&mut self) -> String {
        self.next_id += 1;
        format!("ui-{}", self.next_id)
    }

    /// sendMessage: a pending sent message; returns its id for `/run/send_message_box`.
    pub fn add_typed(&mut self, message: &str, time: String) -> String {
        let id = self.new_id();
        let entry =
            Entry { id: id.clone(), category: Category::Sent, pending: false, ocr: false, time, original: Line::plain(message), translations: Vec::new() };
        self.push(Entry { pending: true, ..entry });
        id
    }

    /// updateSentMessageLogById: the backend's answer to a typed message (its translations).
    pub fn answer_typed(&mut self, payload: &Value) {
        let Some(id) = payload["id"].as_str() else { return };
        if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) {
            entry.pending = false;
            if let Some(translations) = payload["translations"].as_array() {
                entry.translations = translations.iter().map(Line::from_value).collect();
            }
        }
    }

    /// A typed message the backend failed to answer: no longer pending.
    pub fn fail_oldest_typed(&mut self) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.pending) {
            entry.pending = false;
        }
    }

    /// addSentMessageLog / addReceivedMessageLog: a transcription pushed by the backend.
    pub fn add_pushed(&mut self, payload: &Value, category: Category, time: String) {
        let id = payload["id"].as_str().map(str::to_string).unwrap_or_else(|| self.new_id());
        let translations = payload["translations"].as_array().into_iter().flatten().map(Line::from_value).collect();
        self.push(Entry {
            id,
            category,
            pending: false,
            ocr: payload["source"] == "ocr",
            time,
            original: Line::from_value(&payload["original"]),
            translations,
        });
    }

    /// addSystemMessageLog
    pub fn add_system(&mut self, message: &str, time: String) {
        let id = self.new_id();
        self.push(Entry { id, category: Category::System, pending: false, ocr: false, time, original: Line::plain(message), translations: Vec::new() });
    }

    /// The sent messages, oldest first (MessageInputBox's Shift+Up/Down history).
    pub fn history(&self) -> impl DoubleEndedIterator<Item = &str> {
        self.entries.iter().filter(|e| e.category == Category::Sent).map(|e| e.original.message.as_str())
    }
}

/// The local time as "HH:MM" (generateTimeData: ja-JP, 24 h).
pub fn now() -> String {
    let mut seconds: libc::time_t = 0;
    // SAFETY: time and localtime_r only write into the locals passed to them.
    let tm = unsafe {
        libc::time(&mut seconds);
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&seconds, &mut tm);
        tm
    };
    format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vrct_ui_core::json;

    #[test]
    fn a_typed_message_gets_its_translations() {
        let mut log = Log::default();
        let id = log.add_typed("hello", "12:00".into());
        assert!(log.entries[0].pending);
        log.answer_typed(&json!({"id": "other", "translations": [{"message": "x"}]}));
        assert!(log.entries[0].pending);
        log.add_typed("second", "12:00".into());
        log.fail_oldest_typed();
        assert!(!log.entries[0].pending && log.entries[1].pending);
        log.entries[0].pending = true;
        log.answer_typed(&json!({"id": id, "original": {"message": "hello", "transliteration": []},
            "translations": [{"message": "こんにちは", "transliteration": []}]}));
        let entry = &log.entries[0];
        assert!(!entry.pending);
        assert_eq!(entry.translations, [Line::plain("こんにちは")]);
    }

    #[test]
    fn pushed_messages_and_the_cap() {
        let mut log = Log::default();
        log.add_pushed(&json!({"original": {"message": "a", "transliteration": []}, "translations": []}), Category::Sent, "t".into());
        log.add_pushed(&json!({"original": {"message": "b"}, "source": "ocr"}), Category::Received, "t".into());
        log.add_system("Detected by word filter: c", "t".into());
        assert_eq!(log.history().collect::<Vec<_>>(), ["a"]);
        assert!(log.entries[1].ocr && log.entries[0].id != log.entries[2].id);
        for i in 0..MAX_ENTRIES {
            log.add_typed(&i.to_string(), "t".into());
        }
        assert_eq!(log.entries.len(), MAX_ENTRIES);
        assert_eq!(log.entries[0].original.message, "0");
    }

    #[test]
    fn readings_follow_message_with_transliteration() {
        let line = Line::from_value(&json!({"message": "東京で", "transliteration": [
            {"orig": "東京", "hira": "とうきょう", "hepburn": "toukyou"},
            {"orig": "で", "hira": "で", "hepburn": "de"},
            {"orig": "ohayou", "hepburn": "ohayou"},
            {"orig": "おはよう", "hepburn": "ohayou"},
            {"orig": "。"},
        ]}));
        let rubies: Vec<Option<&str>> = line.tokens.iter().map(|t| t.ruby.as_deref()).collect();
        assert_eq!(rubies, [Some("とうきょう"), None, None, Some("ohayou"), None]);
        assert!(now().len() == 5 && now().as_bytes()[2] == b':');
    }
}
