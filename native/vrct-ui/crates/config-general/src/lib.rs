//! Config tabs Device, Appearance, Others, Hotkeys, Advanced (src-ui/views/app/config_page/
//! setting_section/setting_box/{device,appearance,others,hotkeys,advanced_settings}).
//!
//! Row ids are the React `setting_id`s (the keys under `config_page.<tab>` in locales/en.yml), so the
//! config search finds them. Section labels get their key as id too.
mod advanced;
mod appearance;
mod device;
mod hotkeys;
mod others;

use std::time::{Duration, Instant};
use vrct_ui_core::iced::widget::{container, svg};
use vrct_ui_core::iced::{self, event, keyboard, mouse, window, Event};
use vrct_ui_core::theme::{DARK_400, PRIMARY_300};
use vrct_ui_core::widget::{flat_button, icon, label_block, section_label, setting_row};
use vrct_ui_core::{icons, json, Element, Env, Notice, Page, Response, Setting, Subscription, Task};

pub use device::Side;

#[derive(Default)]
pub struct ConfigGeneral {
    /// Text typed in the mic / speaker threshold entry, and when it saves by itself (ThresholdEntry: 1 s).
    threshold_text: [Option<String>; 2],
    threshold_save_at: [Option<Instant>; 2],
    /// The send / received message format saves 0.5 s after the last edit (MessageFormat).
    format_save_at: [Option<Instant>; 2],
    /// The send format preview shows all five examples (MessageFormat_ExampleViewFilter "All").
    examples_all: bool,
    hotkey: hotkeys::Recorder,
    /// The open colour picker: its key and hue (0..360) / saturation / value (0..1).
    picker: Option<(&'static str, [f32; 3])>,
    /// An action button showing its check mark until then (ActionButton clicked_duration).
    clicked: Option<(&'static str, Instant)>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Setting(Setting),
    Tick,
    /// Keys and clicks while a hotkey is recorded or the colour picker is open; `Click(captured)`.
    Keyboard(keyboard::Event),
    Click(bool),
    // Device
    Sensitivity(Side, String),
    VolumeCheck(Side),
    ThresholdSlide(Side, f64),
    ThresholdRelease(Side),
    ThresholdInput(Side, String),
    ThresholdSubmit(Side),
    // Others: (row id, endpoint) / format index 0 send, 1 received
    OpenFolder(&'static str, &'static str),
    OpenUrl(&'static str),
    FormatInput(usize, &'static str, String),
    FormatSwap(usize),
    FormatReset(usize),
    ToggleExamples,
    // Hotkeys
    Record(&'static str),
    DeleteHotkey(&'static str),
    // Advanced
    Digits(&'static str, String),
    Copy(&'static str, String),
    ColorInput(&'static str, String),
    OpenPicker(&'static str),
    Pick(&'static str, [f32; 3]),
    SaveColor(&'static str),
}

impl Page for ConfigGeneral {
    type Message = Message;
    const TABS: &'static [&'static str] = &["device", "appearance", "others", "hotkeys", "advanced_settings"];

    fn update(&mut self, message: Message, env: &mut Env) -> Task<Message> {
        match message {
            Message::Setting(setting) => env.setting(setting),
            Message::Tick => self.tick(env),
            Message::Keyboard(event) => {
                if self.picker.is_some() && matches!(&event, keyboard::Event::KeyPressed { key: keyboard::Key::Named(keyboard::key::Named::Escape), .. }) {
                    self.picker = None;
                }
                self.hotkey_event(event, env);
            }
            Message::Click(captured) => {
                self.hotkey.stop(); // the entry's blur; a click on the entry itself starts it again on release
                if !captured {
                    self.picker = None;
                }
            }
            Message::Sensitivity(side, mode) => device::set_mode(env, side, &mode),
            Message::VolumeCheck(side) => device::volume_check(env, side),
            Message::ThresholdSlide(side, value) => {
                env.store.set_draft(side.keys().threshold, json!(value as i64));
                self.threshold_text[side as usize] = None;
                self.threshold_save_at[side as usize] = None;
            }
            Message::ThresholdRelease(side) => device::release(env, side),
            Message::ThresholdInput(side, text) => self.threshold_input(side, text),
            Message::ThresholdSubmit(side) => self.threshold_commit(env, side),
            Message::OpenFolder(id, endpoint) => {
                env.send(endpoint, None);
                self.click(id);
            }
            Message::OpenUrl(url) => env.open_url(url),
            Message::FormatInput(i, field, value) => {
                others::edit_format(env, i, |format| {
                    if let Some(slot) = format.pointer_mut(field) {
                        *slot = json!(value.replace("\\n", "\n"));
                    }
                });
                self.format_save_at[i] = Some(Instant::now() + Duration::from_millis(500));
            }
            Message::FormatSwap(i) => {
                others::edit_format(env, i, |format| format["translation_first"] = json!(!format["translation_first"].as_bool().unwrap_or(false)));
                self.save_format(env, i);
            }
            Message::FormatReset(i) => {
                others::edit_format(env, i, |format| *format = others::default_format());
                self.save_format(env, i);
            }
            Message::ToggleExamples => self.examples_all = !self.examples_all,
            Message::Record(id) => self.hotkey.start(id),
            Message::DeleteHotkey(id) => {
                self.hotkey.stop();
                hotkeys::save(env, id, None);
            }
            Message::Digits(key, text) => env.setting(Setting::Draft(key, json!(text.chars().filter(char::is_ascii_digit).collect::<String>()))),
            Message::Copy(id, text) => {
                self.click(id);
                return iced::clipboard::write(text);
            }
            Message::ColorInput(key, text) => {
                if let (Some((k, hsv)), Some(rgb)) = (&mut self.picker, advanced::parse_hex(text.trim())) {
                    if *k == key {
                        *hsv = advanced::rgb_to_hsv(rgb, hsv[0]);
                    }
                }
                env.setting(Setting::Draft(key, json!(text)));
            }
            Message::OpenPicker(key) => {
                let rgb = advanced::parse_hex(env.store.str(key).trim()).unwrap_or([255, 255, 255]);
                self.picker = Some((key, advanced::rgb_to_hsv(rgb, 0.0)));
            }
            Message::Pick(key, hsv) => {
                self.picker = Some((key, hsv));
                env.setting(Setting::Draft(key, json!(advanced::hex(advanced::hsv_to_rgb(hsv)))));
            }
            Message::SaveColor(key) => {
                self.picker = None;
                env.setting(Setting::SaveDraft(key));
            }
        }
        Task::none()
    }

    fn view<'a>(&'a self, tab: &'a str, env: &'a Env) -> Element<'a, Message> {
        match tab {
            "device" => self.device(env),
            "appearance" => appearance::view(env),
            "others" => self.others(env),
            "hotkeys" => self.hotkeys(env),
            _ => self.advanced(env),
        }
    }

    fn on_response(&mut self, response: &Response, env: &mut Env) -> Task<Message> {
        let endpoint = response.endpoint.as_str();
        if response.status != 200 {
            // a refused threshold / format leaves no draft behind (the field shows the stored value)
            if let Some(key) = endpoint.strip_prefix("/set/data/") {
                if ["mic_threshold", "speaker_threshold", others::FORMATS[0], others::FORMATS[1]].contains(&key) {
                    env.store.take_draft(key);
                }
            }
            return Task::none();
        }
        match endpoint {
            "/run/open_filepath_logs" | "/run/open_filepath_config_file" => {
                let text = env.t("config_page.notifications.opened_folder");
                env.notify(Notice::success(text).category("opened_folder").hide_after(Duration::from_secs(2)));
            }
            // useVolume.js: a stopped check shows an empty meter
            "/set/disable/check_mic_threshold" => env.store.set(Side::Mic.keys().volume, json!(0)),
            "/set/disable/check_speaker_threshold" => env.store.set(Side::Speaker.keys().volume, json!(0)),
            _ => {}
        }
        Task::none()
    }

    fn opened(&mut self, _tab: &'static str, _env: &mut Env) -> Task<Message> {
        self.hotkey.stop();
        self.picker = None;
        Task::none()
    }

    fn subscription(&self, env: &Env) -> Subscription<Message> {
        let mut subscriptions = Vec::new();
        let waiting = self.threshold_save_at.iter().chain(&self.format_save_at).any(Option::is_some) || self.clicked.is_some();
        if waiting {
            subscriptions.push(iced::time::every(Duration::from_millis(100)).map(|_| Message::Tick));
        }
        let shown = |tab| (env.ui.config_open && env.ui.config_tab == tab) || env.ui.modal == Some(tab);
        if (self.hotkey.id.is_some() && shown("hotkeys")) || (self.picker.is_some() && shown("advanced_settings")) {
            subscriptions.push(event::listen_with(listen));
        }
        Subscription::batch(subscriptions)
    }
}

fn listen(event: Event, status: event::Status, _: window::Id) -> Option<Message> {
    match event {
        Event::Keyboard(event @ (keyboard::Event::KeyPressed { .. } | keyboard::Event::KeyReleased { .. })) => Some(Message::Keyboard(event)),
        Event::Mouse(mouse::Event::ButtonPressed(_)) => Some(Message::Click(status == event::Status::Captured)),
        _ => None,
    }
}

impl ConfigGeneral {
    fn tick(&mut self, env: &mut Env) {
        let now = Instant::now();
        let due = |at: &mut Option<Instant>| at.take_if(|t| *t <= now).is_some();
        for side in [Side::Mic, Side::Speaker] {
            if due(&mut self.threshold_save_at[side as usize]) {
                // shortcut: React saves on blur too; iced's text_input has no blur, so Enter or this timer saves
                if let Some(value) = self.threshold_text[side as usize].as_deref().and_then(device::parse_threshold) {
                    device::save_threshold(env, side, value);
                }
            }
        }
        for i in 0..2 {
            if due(&mut self.format_save_at[i]) {
                self.save_format(env, i);
            }
        }
        if self.clicked.is_some_and(|(_, until)| until <= now) {
            self.clicked = None;
        }
    }

    fn click(&mut self, id: &'static str) {
        self.clicked = Some((id, Instant::now() + Duration::from_secs(1)));
    }

    /// ActionButton: an icon that shows a check mark for a second after a click.
    fn action_button<'a>(&self, id: &'static str, handle: svg::Handle, on_press: Message) -> Element<'a, Message> {
        let clicked = self.clicked.is_some_and(|(i, _)| i == id);
        let shown = if clicked { icon(icons::check_mark(), 24.0, PRIMARY_300) } else { icon(handle, 24.0, DARK_400) };
        flat_button(shown, (!clicked).then_some(on_press)).padding(20).into()
    }
}

/// A row with the label only (the React containers that pass no `desc`, whatever the locale has).
fn plain<'a>(env: &Env, tab: &str, id: &str, control: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    setting_row(env, id, label_block(env.t(&format!("config_page.{tab}.{id}.label")), None), control)
}

/// SectionLabelComponent, with an id the config search can scroll to.
fn section<'a>(id: &str, label: String) -> Element<'a, Message> {
    container(section_label(label)).id(id.to_string()).into()
}
