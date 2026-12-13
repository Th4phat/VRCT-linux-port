//! Others tab (others/Others.jsx) and the message format editor (message_format/MessageFormat.jsx).
use crate::{plain, section, ConfigGeneral, Message};
use vrct_ui_core::iced::widget::{button, column, container, image, row, space, stack, svg, Column};
use vrct_ui_core::iced::{Alignment, Border, Color, Fill};
use vrct_ui_core::theme::*;
use vrct_ui_core::widget::{background, checkbox, checkbox_for, entry, flat_button, icon, label_block, link_button, pad, section_label, setting, setting_row, text, warning_line};
use vrct_ui_core::{icons, json, Element, Env, Setting, Value};

/// The store keys of the send / received format (index 0 / 1 in the messages).
pub(crate) const FORMATS: [&str; 2] = ["send_message_format_parts", "received_message_format_parts"];
const FORMAT_IDS: [&str; 2] = ["send_message_format", "received_message_format"];
const ENTRY_WIDTH: f32 = 80.0;
/// MessageFormat.module.scss .example_chatbox
const CHATBOX: Color = Color::from_rgb8(0x3a, 0x45, 0x54);

/// ui_configs.js _default_message_format_parts.
pub(crate) fn default_format() -> Value {
    json!({"message": {"prefix": "", "suffix": ""}, "separator": "\n",
        "translation": {"prefix": "", "separator": "\n", "suffix": ""}, "translation_first": false})
}

fn format_of(env: &Env, i: usize) -> Value {
    let value = env.store.draft_or_value(FORMATS[i]);
    if value.is_object() { value.clone() } else { default_format() }
}

/// Changes the shown format (a draft until the answer to the save).
pub(crate) fn edit_format(env: &mut Env, i: usize, edit: impl FnOnce(&mut Value)) {
    let mut format = format_of(env, i);
    edit(&mut format);
    env.store.set_draft(FORMATS[i], format);
}

/// The preview text of one example (createExampleMessage), in the UI language's order of examples.
pub(crate) fn example(format: &Value, id: &str, language: &str) -> String {
    let order: [&str; 4] = match language {
        "ja" => ["こんにちは", "Hello", "안녕하세요", "Bonjour"],
        "ko" => ["안녕하세요", "こんにちは", "Hello", "Bonjour"],
        _ => ["Hello", "こんにちは", "안녕하세요", "Bonjour"],
    };
    let part = |path: &str| format.pointer(path).and_then(Value::as_str).unwrap_or("");
    let original = format!("{}{}{}", part("/message/prefix"), order[0], part("/message/suffix"));
    let wrap = |inner: &str| format!("{}{inner}{}", part("/translation/prefix"), part("/translation/suffix"));
    let single = wrap(order[1]);
    let multi = wrap(&order[1..].join(part("/translation/separator")));
    let both = |translation: &str| {
        if format["translation_first"].as_bool().unwrap_or(false) {
            format!("{translation}{}{original}", part("/separator"))
        } else {
            format!("{original}{}{translation}", part("/separator"))
        }
    };
    match id {
        "original_translated" => both(&single),
        "original_translated_multi" => both(&multi),
        "translated_only_multi" => multi,
        "translated_only" => single,
        _ => original,
    }
}

impl ConfigGeneral {
    pub(crate) fn save_format(&mut self, env: &mut Env, i: usize) {
        self.format_save_at[i] = None;
        let format = format_of(env, i);
        env.save(&format!("/set/data/{}", FORMATS[i]), Some(format));
    }

    pub(crate) fn others<'a>(&'a self, env: &'a Env) -> Element<'a, Message> {
        let t = |key: &str| env.t(&format!("config_page.others.{key}"));
        let check = |id: &str, key: &'static str| setting(env, "others", id, checkbox_for(env, key).map(Message::Setting));

        // AutoExportMessageLogsContainer: the folder button beside the check box
        let logs = setting_row(
            env,
            "auto_export_message_logs",
            label_block(t("auto_export_message_logs.label"), Some(t("auto_export_message_logs.desc"))),
            row![
                self.action_button("auto_export_message_logs", icons::open_folder(), Message::OpenFolder("auto_export_message_logs", "/run/open_filepath_logs")),
                checkbox_for(env, "logger_feature").map(Message::Setting),
            ]
            .spacing(20)
            .align_y(Alignment::Center),
        );
        // OSC IP addresses other than this computer turn the OSC query off, and mic mute sync with it
        let osc_available = env.store.get("enable_osc_query").get("data") != Some(&json!(false));
        let mut mute_label = label_block(t("vrc_mic_mute_sync.label"), Some(t("vrc_mic_mute_sync.desc")));
        if !osc_available {
            mute_label = mute_label.push(warning_line(env.t("config_page.common.warning_labels.unable_to_use_osc_query")));
        }
        let mute_key = "vrc_mic_mute_sync";
        let mute = checkbox(env.store.bool(mute_key), env.store.state(mute_key), osc_available.then_some(Message::Setting(Setting::Toggle(mute_key))));

        let desc_1 = t("common_convert_message_hiragana_romaji.desc_1");
        let desc_2 = t("common_convert_message_hiragana_romaji.desc_2");
        let romaji = env.t_with("config_page.others.convert_message_to_romaji.desc", &[("convert_message_to_hiragana", &t("convert_message_to_hiragana.label"))]);
        let convert = |key: &'static str, desc: String| setting_row(env, key, label_block(t(&format!("{key}.label")), Some(desc)), checkbox_for(env, key).map(Message::Setting));
        let telemetry = label_block(t("telemetry.label"), Some(t("telemetry.desc")))
            .push(link_button(t("telemetry.aptabase_privacy_policy_label"), Message::OpenUrl("https://posthog.com/privacy")));

        column![
            column![
                plain(env, "others", "auto_clear_the_message_box", checkbox_for(env, "auto_clear_message_box").map(Message::Setting)),
                plain(env, "others", "send_only_translated_messages", checkbox_for(env, "send_only_translated_messages").map(Message::Setting)),
                logs,
                setting_row(env, mute_key, mute_label, mute),
                check("send_message_to_vrc", "send_message_to_vrc"),
                check("voice_typing_mode", "clipboard"),
            ],
            column![section("section_label_sounds", t("section_label_sounds")), check("notification_vrc_sfx", "notification_vrc_sfx")],
            column![section_label("Speaker2Chatbox"), check("send_received_message_to_vrc", "send_received_message_to_vrc")],
            column![section("section_label_message_formats", t("section_label_message_formats")), self.message_format(env, 0), self.message_format(env, 1)],
            column![convert("convert_message_to_romaji", [desc_1.clone(), desc_2.clone(), romaji].join("\n")), convert("convert_message_to_hiragana", [desc_1, desc_2].join("\n"))],
            setting_row(env, "telemetry", telemetry, checkbox_for(env, "telemetry").map(Message::Setting)),
        ]
        .spacing(64)
        .into()
    }

    /// MessageFormatContainer: label, then the preview and the editor side by side (stacked when narrow).
    fn message_format<'a>(&'a self, env: &'a Env, i: usize) -> Element<'a, Message> {
        let id = FORMAT_IDS[i];
        let t = |key: &str| env.t(&format!("config_page.others.message_format_common.{key}"));
        let format = format_of(env, i);

        // ExampleComponent
        let examples: &[&str] = match (i, self.examples_all) {
            (0, false) => &["original_translated", "original_translated_multi"],
            (0, true) => &["original_translated", "original_translated_multi", "translated_only_multi", "translated_only", "original_only"],
            _ => &["original_translated", "original_only", "translated_only"],
        };
        let language = env.store.str("ui_language");
        let boxes = examples.iter().map(|ex| {
            column![
                text(t(&format!("example_view.{ex}"))).width(Fill),
                container(text(example(&format, ex, &language)).size(12).width(Fill).center()).padding(6).width(Fill).style(background(CHATBOX, 10.0)),
            ]
            .spacing(4)
            .align_x(Alignment::Center)
            .into()
        });
        let mut preview = column![text(t("example_view.title")).width(Fill).center(), Column::with_children(boxes).spacing(12)].spacing(20).width(340);
        if i == 0 {
            // arrow_left.svg turned in the SVG: tiny-skia loses a rotated svg widget
            let turn = if self.examples_all { 90 } else { -90 };
            let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path transform="rotate({turn} 12 12)" d="M16.67 0l2.83 2.829-9.339 9.175 9.339 9.167-2.83 2.829-12.17-11.996z"/></svg>"#);
            let arrow = icon(svg::Handle::from_memory(svg.into_bytes()), 20.0, DARK_450);
            preview = preview.push(flat_button(container(arrow).center_x(Fill), Some(Message::ToggleExamples)).padding([6, 0]).width(Fill));
        }

        // InputComponent
        let field = |path: &'static str| -> Element<'a, Message> {
            let value = format.pointer(path).and_then(Value::as_str).unwrap_or("").replace('\n', "\\n");
            entry("", &value).width(ENTRY_WIDTH).on_input(move |s| Message::FormatInput(i, path, s)).into()
        };
        let preset = |label: String| text(label).size(16);
        let (original, translated) = (t("settings.original"), t("settings.translated"));
        let message_row = row![field("/message/prefix"), preset(original.clone()), field("/message/suffix")];
        let translation_row = row![field("/translation/prefix"), preset(translated.clone()), field("/translation/suffix")];
        let first = format["translation_first"].as_bool().unwrap_or(false);
        let (top, bottom) = if first { (translation_row, message_row) } else { (message_row, translation_row) };
        let line = |r: IcedRow<'a>| r.spacing(10).align_y(Alignment::Center);
        let inputs = column![line(top), row![field("/separator")], line(bottom)].spacing(18).align_x(Alignment::Center).width(Fill);

        let (left, right) = if first { (translated.clone(), original.clone()) } else { (original.clone(), translated.clone()) };
        let swap = button(row![text(left), image(icons::swap_icon()).width(20), text(right)].spacing(8).align_y(Alignment::Center))
            .padding([6, 12])
            .on_press(Message::FormatSwap(i))
            .style(|_, status| button::Style {
                background: Some(match status {
                    button::Status::Hovered => DARK_800,
                    button::Status::Pressed => DARK_900,
                    _ => DARK_850,
                }
                .into()),
                text_color: TEXT,
                border: Border { radius: 4.0.into(), ..Border::default() },
                ..button::Style::default()
            });
        let mut settings = column![container(swap).align_right(Fill), inputs].spacing(38).width(340);
        if i == 0 {
            settings = settings.push(
                column![
                    text(t("settings.for_multi_translation")).size(12),
                    line(row![preset(translated.clone()), field("/translation/separator"), preset(translated)]),
                ]
                .spacing(10)
                .align_x(Alignment::Center)
                .width(Fill),
            );
        }
        let reset = flat_button(icon(icons::redo(), 18.0, DARK_400), Some(Message::FormatReset(i))).padding(6);
        settings = settings.push(container(reset).align_right(Fill));
        let editor = column![text(t("settings.title")).width(Fill).center(), settings].spacing(20).width(340);

        let body: Element<'a, Message> = if env.ui.is_break_point {
            let line = container(space().height(1).width(204)).style(background(DARK_800, 0.0));
            column![preview, line, editor].spacing(22).align_x(Alignment::Center).width(Fill).into()
        } else {
            // the editor sets the height; the line (a later stack layer) fills it
            let line = container(container(space().width(1).height(Fill)).style(background(DARK_800, 0.0))).padding([32, 0]).height(Fill);
            row![preview, stack![container(editor).padding(pad(0.0, 0.0, 0.0, 27.0)), line]].spacing(26).into()
        };
        let label = label_block(env.t(&format!("config_page.others.{id}.label")), Some(env.t(&format!("config_page.others.{id}.desc"))));
        setting_row(env, id, column![label, container(body).padding([10, 0]).center_x(Fill)].spacing(20), space().width(0))
    }
}

type IcedRow<'a> = vrct_ui_core::iced::widget::Row<'a, Message>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_follow_the_format() {
        let mut format = default_format();
        assert_eq!(example(&format, "original_translated", "en"), "Hello\nこんにちは");
        format["message"]["prefix"] = json!("[");
        format["message"]["suffix"] = json!("]");
        format["translation"] = json!({"prefix": "(", "separator": ", ", "suffix": ")"});
        format["separator"] = json!(" / ");
        format["translation_first"] = json!(true);
        assert_eq!(example(&format, "original_translated_multi", "ja"), "(Hello, 안녕하세요, Bonjour) / [こんにちは]");
        assert_eq!(example(&format, "translated_only", "ko"), "(こんにちは)");
        assert_eq!(example(&format, "original_only", "en"), "[Hello]");
    }

    #[test]
    fn edits_stay_a_draft_until_saved() {
        let mut env = Env::new(None);
        edit_format(&mut env, 1, |f| f["separator"] = json!(" | "));
        assert_eq!(env.store.draft(FORMATS[1]).unwrap()["separator"], " | ");
        assert!(env.unsent.is_empty());
        ConfigGeneral::default().save_format(&mut env, 1);
        let (endpoint, data) = env.unsent.remove(0);
        assert_eq!((endpoint.as_str(), data.unwrap()["translation"]["separator"].clone()), ("/set/data/received_message_format_parts", json!("\n")));
    }
}
