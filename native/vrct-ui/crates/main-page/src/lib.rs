//! The main page (src-ui/views/app/main_page and logics/main): the sidebar (main function switches,
//! language presets, translator) and the main section (top bar, message log, input box, language
//! selector). Not on the Linux desktop, as in the React UI: the OCR switch, the overlay quick setting,
//! the VR panel and VR keyboard; the update button (no update check on Linux).
mod language;
mod log;
mod view;

use iced::widget::{operation, selector, text_editor};
use iced::{event, mouse, window, Event, Rectangle};
use language::Mutation;
use log::{Category, Log};
use std::time::{Duration, Instant};
use vrct_ui_core::{iced, json, Env, Page, Response, Setting, State, Subscription, Task};

/// The message log's scrollable, the input box and the log + input container (resize).
const LOG_ID: &str = "main_message_log";
const INPUT_ID: &str = "main_message_input";
const MESSAGES_ID: &str = "main_messages";
/// MessageSubMenuContainer: how long the resend button is held to resend.
const HOLD: Duration = Duration::from_millis(500);
/// useMessage.js: `/run/typing_message_box` at most this often.
const TYPING_COOLDOWN: Duration = Duration::from_secs(2);
/// MessageContainer.module.scss: the container's bottom padding.
const MESSAGES_PADDING_BOTTOM: f32 = 10.0;

/// Which language the selector is choosing (IsOpenedLanguageSelector): yours, or target "1".."3".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selector {
    Your,
    Target(&'static str),
}

#[derive(Default)]
pub struct MainPage {
    log: Log,
    mutation: Mutation,
    input: text_editor::Content,
    /// Shift+Up/Down: how far back in the sent messages (None: not browsing, React's -1).
    history_index: Option<usize>,
    /// A typing indicator was sent and not stopped yet (stop it when the input loses focus).
    typing: bool,
    last_typing: Option<Instant>,
    selector: Option<Selector>,
    translators_open: bool,
    swap_hovered: bool,
    /// Always on top (a window flag, not a backend value: useMainFunction.js toggleForeground).
    foreground: bool,
    log_hovered: bool,
    log_settings_open: bool,
    /// The user scrolled up the log: new messages do not scroll it down (useMessageLogScroll.js).
    log_scrolled_up: bool,
    /// The sent message under the mouse (its resend button shows) and the one just resent
    /// (its button stays hidden until the mouse leaves it: lockHoverState).
    hovered: Option<String>,
    locked: Option<String>,
    /// The resend button being held: message id, since.
    hold: Option<(String, Instant)>,
    separator_hovered: bool,
    /// Resizing the input box: the container's bounds, the ratio being dragged to.
    drag: Option<Rectangle>,
    ratio_draft: Option<f64>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Setting(Setting),
    /// A main function's switch (`translation`, `transcription_send`, `transcription_receive`).
    ToggleFunction(&'static str),
    ToggleCompact,
    OpenConfig,
    ToggleForeground,
    ToggleMicMuteSync,
    OpenHelp,
    // language settings
    SelectTab(&'static str),
    Swap,
    SwapHover(bool),
    /// true: add a target language, false: remove one.
    ChangeTargets(bool),
    /// Opens the selector for it (closes it when it is already open for it).
    OpenSelector(Selector),
    CloseSelector,
    PickLanguage(String, String),
    ToggleTranslators,
    CloseTranslators,
    PickTranslator(&'static str),
    // message log
    LogHover(bool),
    OpenLogSettings,
    CloseLogSettings,
    /// The log was scrolled; true: it is at the bottom.
    LogScrolled(bool),
    EntryHover(String, bool),
    HoldStart(String),
    /// The button was let go: a short press edits the message instead.
    HoldRelease,
    HoldLeave,
    HoldTick,
    // input box
    Edit(text_editor::Action),
    Submit,
    /// Shift+Up (true) / Shift+Down through the sent messages.
    History(bool),
    CheckFocus,
    Focused(bool),
    // resizing the input box
    SeparatorHover(bool),
    DragStart,
    DragBounds(Option<Rectangle>),
    DragMove(f32),
    DragEnd,
}

impl Page for MainPage {
    type Message = Message;

    fn update(&mut self, message: Message, env: &mut Env) -> Task<Message> {
        match message {
            Message::Setting(s) => env.setting(s),
            // Main functions answer without "saved" (useMainFunction.js): a raw send, pending until the answer.
            Message::ToggleFunction(key) => {
                if !env.store.is_pending(key) {
                    let verb = if env.store.bool(key) { "disable" } else { "enable" };
                    env.store.set_state(key, State::Pending);
                    env.send(&format!("/set/{verb}/{key}"), None);
                }
            }
            Message::ToggleCompact => {
                let verb = if env.store.bool("main_window_sidebar_compact_mode") { "disable" } else { "enable" };
                env.send(&format!("/set/{verb}/main_window_sidebar_compact_mode"), None);
            }
            Message::OpenConfig => env.open_config(None),
            Message::ToggleForeground => {
                self.foreground = !self.foreground;
                let level = if self.foreground { window::Level::AlwaysOnTop } else { window::Level::Normal };
                return window::latest().then(move |id| id.map_or_else(Task::none, |id| window::set_level(id, level)));
            }
            Message::ToggleMicMuteSync => {
                if osc_available(env) {
                    env.setting(Setting::Toggle("vrc_mic_mute_sync"));
                }
            }
            Message::OpenHelp => {
                // ui_configs.js generateLocalizedDocumentUrl: English is the root ("" path)
                let lang = if env.i18n.language() == "ja" { "ja" } else { "" };
                env.open_url(&format!("https://misyaguziya.github.io/VRCT-Docs/{lang}/docs/ui-guide"));
            }
            Message::SelectTab(tab) => {
                self.mutation.send(env, "/set/data/selected_tab_no", Some(json!(tab)));
            }
            Message::Swap => {
                self.mutation.send(env, "/run/swap_your_language_and_target_language", None);
            }
            Message::SwapHover(hovered) => self.swap_hovered = hovered,
            Message::ChangeTargets(add) => {
                let body = language::with_target_enabled(env.store.get("selected_target_languages"), &language::tab(env), add);
                self.mutation.send(env, "/set/data/selected_target_languages", Some(body));
            }
            Message::OpenSelector(selector) => {
                self.selector = if self.selector == Some(selector) { None } else { Some(selector) };
            }
            Message::CloseSelector => self.selector = None,
            Message::PickLanguage(language, country) => {
                if !self.mutation.can_change(env) {
                    return Task::none();
                }
                let tab = language::tab(env);
                match self.selector.take() {
                    Some(Selector::Your) => {
                        let body = language::with_your_language(env.store.get("selected_your_languages"), &tab, &language, &country);
                        self.mutation.send(env, "/set/data/selected_your_languages", Some(body));
                    }
                    Some(Selector::Target(key)) => {
                        let target = env.store.get("selected_target_languages");
                        let body = language::with_target_language(target, &tab, key, &language, &country);
                        self.mutation.send(env, "/set/data/selected_target_languages", Some(body));
                    }
                    None => {}
                }
            }
            Message::ToggleTranslators => self.translators_open = !self.translators_open,
            Message::CloseTranslators => self.translators_open = false,
            Message::PickTranslator(id) => {
                if !self.mutation.can_change(env) {
                    return Task::none();
                }
                let tab = language::tab(env);
                let engines = env.store.get("selected_translation_engines");
                if engines[&tab] != id {
                    let body = language::with_engine(engines, &tab, id);
                    self.mutation.send(env, "/set/data/selected_translation_engines", Some(body));
                }
                self.translators_open = false;
            }
            Message::LogHover(hovered) => self.log_hovered = hovered,
            Message::OpenLogSettings => self.log_settings_open = true,
            Message::CloseLogSettings => self.log_settings_open = false,
            Message::LogScrolled(at_bottom) => self.log_scrolled_up = !at_bottom,
            Message::EntryHover(id, true) => {
                if self.locked.as_ref() != Some(&id) {
                    self.hovered = Some(id);
                }
            }
            Message::EntryHover(id, false) => {
                if self.hovered.as_ref() == Some(&id) {
                    self.hovered = None;
                    self.hold = None;
                }
                if self.locked.as_ref() == Some(&id) {
                    self.locked = None;
                }
            }
            Message::HoldStart(id) => self.hold = Some((id, Instant::now())),
            Message::HoldRelease => {
                // released before the resend: MessageContainer editFunction
                if let Some((id, _)) = self.hold.take() {
                    let message = self.log.entries.iter().find(|e| e.id == id).map(|e| e.original.message.clone());
                    if let Some(message) = message {
                        self.set_input(&message);
                    }
                }
            }
            Message::HoldLeave => self.hold = None,
            Message::HoldTick => {
                if let Some((id, since)) = self.hold.clone() {
                    if since.elapsed() >= HOLD {
                        self.hold = None;
                        self.hovered = None;
                        self.locked = Some(id.clone());
                        let message = self.log.entries.iter().find(|e| e.id == id).map(|e| e.original.message.clone());
                        if let Some(message) = message {
                            return self.send_message(env, &message);
                        }
                    }
                }
            }
            Message::Edit(action) => {
                let edit = action.is_edit();
                self.input.perform(action);
                if edit {
                    if self.input.text().trim().is_empty() {
                        self.stop_typing(env);
                    } else {
                        self.start_typing(env);
                    }
                }
            }
            Message::Submit => {
                let text = self.input.text();
                if text.trim().is_empty() {
                    self.input = text_editor::Content::new();
                    return Task::none();
                }
                let task = self.send_message(env, &text);
                if env.store.bool("auto_clear_message_box") {
                    self.input = text_editor::Content::new();
                }
                self.history_index = None;
                return task;
            }
            Message::History(up) => {
                let history: Vec<&str> = self.log.history().rev().collect();
                let next = match (up, self.history_index) {
                    (true, None) => Some(0),
                    (true, Some(i)) => Some(i + 1),
                    (false, Some(0)) => None,
                    (false, Some(i)) => Some(i - 1),
                    (false, None) => return Task::none(),
                };
                if next.is_some_and(|i| i >= history.len()) {
                    return Task::none();
                }
                let text = next.map_or(String::new(), |i| history[i].to_string());
                self.history_index = next;
                self.set_input(&text);
            }
            Message::CheckFocus => return operation::is_focused(INPUT_ID).map(Message::Focused),
            Message::Focused(focused) => {
                if !focused {
                    self.stop_typing(env); // MessageInputBox onBlur
                }
            }
            Message::SeparatorHover(hovered) => self.separator_hovered = hovered,
            Message::DragStart => {
                return selector::find(selector::id(MESSAGES_ID)).map(|target| Message::DragBounds(target.map(|t| t.bounds())));
            }
            Message::DragBounds(bounds) => self.drag = bounds,
            Message::DragMove(y) => {
                if let Some(bounds) = self.drag {
                    self.ratio_draft = Some(drag_ratio(bounds, y));
                }
            }
            Message::DragEnd => {
                self.drag = None;
                if let Some(ratio) = self.ratio_draft.take() {
                    // useMessageInputBoxRatio.js: two decimals, 1..99, no "saved"
                    let ratio = (ratio * 100.0).round() / 100.0;
                    env.store.set("message_box_ratio", json!(ratio));
                    env.send("/set/data/message_box_ratio", Some(json!(ratio)));
                }
            }
        }
        Task::none()
    }

    fn view<'a>(&'a self, _tab: &'a str, env: &'a Env) -> vrct_ui_core::Element<'a, Message> {
        self.page(env)
    }

    fn on_response(&mut self, response: &Response, env: &mut Env) -> Task<Message> {
        let Response { status, endpoint, result } = response;
        self.mutation.receive(env, *status, endpoint);
        if *status != 200 {
            // a failed send names no message: the oldest one waiting stops its spinner (React keeps it spinning)
            if endpoint == "/run/send_message_box" {
                self.log.fail_oldest_typed();
            }
            return Task::none();
        }
        let added = match endpoint.as_str() {
            "/run/send_message_box" => {
                self.log.answer_typed(result);
                false
            }
            "/run/transcription_send_mic_message" => {
                self.log.add_pushed(result, Category::Sent, log::now());
                true
            }
            "/run/transcription_receive_speaker_message" | "/run/transcription_ocr_message" => {
                self.log.add_pushed(result, Category::Received, log::now());
                true
            }
            "/run/word_filter" | "/run/transcription_recognition_error" => {
                self.log.add_system(result["message"].as_str().unwrap_or(""), log::now());
                true
            }
            // the push and the read of the available translators are one value in the React UI
            "/run/translation_engines" => {
                env.store.set("selectable_translation_engines", result.clone());
                false
            }
            "/run/swap_your_language_and_target_language" => {
                env.store.set("selected_your_languages", result["your"].clone());
                env.store.set("selected_target_languages", result["target"].clone());
                self.selector = None;
                false
            }
            // MainSection HandleLanguageSelector: the selector closes when the languages change
            e if ["selected_tab_no", "selected_your_languages", "selected_target_languages"].contains(&vrct_ui_core::store::key_of(e)) => {
                self.selector = None;
                false
            }
            _ => false,
        };
        if added && !self.log_scrolled_up {
            return operation::snap_to_end(LOG_ID);
        }
        Task::none()
    }

    fn subscription(&self, _env: &Env) -> Subscription<Message> {
        let mut subscriptions = Vec::new();
        // only while something waits: an idle page wakes nothing
        if self.hold.is_some() {
            subscriptions.push(iced::time::every(Duration::from_millis(33)).map(|_| Message::HoldTick));
        }
        if self.drag.is_some() {
            subscriptions.push(event::listen_with(|event, _, _| match event {
                Event::Mouse(mouse::Event::CursorMoved { position }) => Some(Message::DragMove(position.y)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => Some(Message::DragEnd),
                _ => None,
            }));
        }
        if self.typing {
            subscriptions.push(event::listen_with(|event, _, _| match event {
                Event::Mouse(mouse::Event::ButtonPressed(_)) => Some(Message::CheckFocus),
                _ => None,
            }));
        }
        Subscription::batch(subscriptions)
    }
}

impl MainPage {
    /// useMessage.js sendMessage: the request and a pending entry; the log scrolls down.
    fn send_message(&mut self, env: &mut Env, message: &str) -> Task<Message> {
        let id = self.log.add_typed(message, log::now());
        env.send("/run/send_message_box", Some(json!({"id": id, "message": message})));
        self.log_scrolled_up = false;
        operation::snap_to_end(LOG_ID)
    }

    /// updateMessageInputValue: replaces the text, the cursor at its end.
    fn set_input(&mut self, text: &str) {
        self.input = text_editor::Content::with_text(text);
        self.input.perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
    }

    fn start_typing(&mut self, env: &mut Env) {
        self.typing = true;
        if self.last_typing.is_none_or(|t| t.elapsed() >= TYPING_COOLDOWN) {
            self.last_typing = Some(Instant::now());
            env.send("/run/typing_message_box", None);
        }
    }

    fn stop_typing(&mut self, env: &mut Env) {
        if std::mem::take(&mut self.typing) {
            env.send("/run/stop_typing_message_box", None);
        }
    }
}

/// OSC (and with it the VRChat mic mute sync) works only with a local OSC address (useHandleOscQuery.js).
fn osc_available(env: &Env) -> bool {
    env.store.get("enable_osc_query").get("data") != Some(&json!(false))
}

/// The input box's share of the message container (percent) for the cursor at `y`.
fn drag_ratio(bounds: Rectangle, y: f32) -> f64 {
    let inner = (bounds.height - MESSAGES_PADDING_BOTTOM).max(1.0);
    (((bounds.y + inner - y) / inner * 100.0) as f64).clamp(1.0, 99.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> Env {
        let mut env = Env::new(None);
        env.receive(Response { status: 200, endpoint: "/get/data/auto_clear_message_box".into(), result: json!(true) });
        env
    }

    fn type_text(page: &mut MainPage, env: &mut Env, text: &str) {
        let _ = page.update(Message::Edit(text_editor::Action::Edit(text_editor::Edit::Paste(text.to_string().into()))), env);
    }

    #[test]
    fn a_typed_message_is_sent_logged_and_answered() {
        let (mut page, mut env) = (MainPage::default(), env());
        type_text(&mut page, &mut env, "hello");
        assert_eq!(env.unsent.last().unwrap().0, "/run/typing_message_box");
        let _ = page.update(Message::Submit, &mut env);
        let (endpoint, data) = env.unsent.last().unwrap().clone();
        assert_eq!(endpoint, "/run/send_message_box");
        let data = data.unwrap();
        assert_eq!(data["message"], "hello");
        assert!(page.input.text().is_empty(), "auto clear");
        assert!(page.log.entries[0].pending);
        let answer = json!({"id": data["id"], "original": {"message": "hello"}, "translations": [{"message": "こんにちは"}]});
        let _ = page.on_response(&Response { status: 200, endpoint: "/run/send_message_box".into(), result: answer }, &mut env);
        assert!(!page.log.entries[0].pending);
        // blank text is not sent
        type_text(&mut page, &mut env, "   ");
        let sent = env.unsent.len();
        let _ = page.update(Message::Submit, &mut env);
        assert_eq!(env.unsent.len(), sent);
    }

    #[test]
    fn history_walks_the_sent_messages() {
        let (mut page, mut env) = (MainPage::default(), env());
        for text in ["one", "two"] {
            type_text(&mut page, &mut env, text);
            let _ = page.update(Message::Submit, &mut env);
        }
        let _ = page.update(Message::History(true), &mut env);
        assert_eq!(page.input.text(), "two");
        let _ = page.update(Message::History(true), &mut env);
        let _ = page.update(Message::History(true), &mut env);
        assert_eq!(page.input.text(), "one");
        let _ = page.update(Message::History(false), &mut env);
        assert_eq!(page.input.text(), "two");
        let _ = page.update(Message::History(false), &mut env);
        assert_eq!(page.input.text(), "");
    }

    #[test]
    fn pushes_fill_the_log_and_the_language_values() {
        let (mut page, mut env) = (MainPage::default(), env());
        let push = |endpoint: &str, result| Response { status: 200, endpoint: endpoint.into(), result };
        let _ = page.on_response(&push("/run/transcription_receive_speaker_message", json!({"original": {"message": "hi"}, "translations": []})), &mut env);
        let _ = page.on_response(&push("/run/word_filter", json!({"message": "Detected by word filter: x"})), &mut env);
        assert_eq!(page.log.entries.len(), 2);
        assert_eq!(page.log.entries[1].category, Category::System);
        let _ = page.on_response(&push("/run/translation_engines", json!(["CTranslate2", "DeepL_API"])), &mut env);
        assert_eq!(env.store.strings("selectable_translation_engines"), ["CTranslate2", "DeepL_API"]);
        page.selector = Some(Selector::Your);
        let _ = page.on_response(&push("/run/swap_your_language_and_target_language", json!({"your": {"1": 1}, "target": {"1": 2}})), &mut env);
        assert_eq!((env.store.get("selected_your_languages"), page.selector), (&json!({"1": 1}), None));
    }

    #[test]
    fn the_separator_maps_to_a_ratio() {
        let bounds = Rectangle { x: 0.0, y: 100.0, width: 500.0, height: 410.0 };
        assert_eq!(drag_ratio(bounds, 460.0), 10.0);
        assert_eq!(drag_ratio(bounds, 0.0), 99.0);
        assert_eq!(drag_ratio(bounds, 900.0), 1.0);
    }
}
