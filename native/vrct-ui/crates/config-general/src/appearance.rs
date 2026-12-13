//! Appearance tab (appearance/Appearance.jsx). UI language, scaling, font and transparency take
//! effect in the shell once saved.
use crate::{plain, Message};
use std::ops::RangeInclusive;
use vrct_ui_core::i18n::LANGUAGES;
use vrct_ui_core::iced::widget::{column, row};
use vrct_ui_core::iced::{Alignment, FillPortion};
use vrct_ui_core::theme::DARK_500;
use vrct_ui_core::widget::{checkbox_for, dropdown_for, label_block, radio_for, setting, setting_row, slider_for, text, Choice, RadioOption};
use vrct_ui_core::{Element, Env};

pub(crate) fn view(env: &Env) -> Element<'_, Message> {
    let t = |key: &str| env.t(&format!("config_page.appearance.{key}"));
    // UiLanguageContainer: in another language the English name leads, the translated one under it
    let language_label = if env.store.get("ui_language").as_str().is_some_and(|l| l != "en") {
        label_block("UI Language", Some(t("ui_language.label")))
    } else {
        label_block(t("ui_language.label"), None)
    };
    let languages = LANGUAGES.iter().map(|(id, label)| RadioOption::new(*id, *label)).collect();
    let button_types = ["hide", "show", "show_and_disable_enter_key"]
        .map(|id| RadioOption::new(id, t(&format!("send_message_button_type.{id}"))))
        .into();
    let scale_marks = [40, 60, 80, 100, 120, 140, 160, 180, 200];
    column![
        setting_row(env, "ui_language", language_label, radio_for(env, "ui_language", languages, false).map(Message::Setting)),
        plain(env, "appearance", "ui_size", marked_slider(env, "ui_scaling", 40.0..=200.0, 10.0, &scale_marks)),
        plain(env, "appearance", "textbox_ui_size", marked_slider(env, "textbox_ui_scaling", 40.0..=200.0, 10.0, &scale_marks)),
        plain(env, "appearance", "send_message_button_type", radio_for(env, "send_message_button_type", button_types, true).map(Message::Setting)),
        setting(env, "appearance", "show_resend_button", checkbox_for(env, "show_resend_button").map(Message::Setting)),
        plain(env, "appearance", "font_family", dropdown_for(env, "font_family", Choice::same(env.ui.font_families.iter().cloned())).map(Message::Setting)),
        plain(env, "appearance", "transparency", marked_slider(env, "transparency", 40.0..=100.0, 1.0, &[40, 50, 60, 70, 80, 90, 100])),
    ]
    .into()
}

/// Slider with the React mark labels under its bar (evenly spaced values only).
fn marked_slider<'a>(env: &Env, key: &'static str, range: RangeInclusive<f64>, step: f64, marks: &[i64]) -> Element<'a, Message> {
    let last = marks.len() - 1;
    let labels = row(marks.iter().enumerate().map(|(i, mark)| {
        let (portion, align) = match i {
            0 => (1, Alignment::Start),
            i if i == last => (1, Alignment::End),
            _ => (2, Alignment::Center),
        };
        text(mark.to_string()).size(11).color(DARK_500).width(FillPortion(portion)).align_x(align).into()
    }))
    // shortcut: 260 = the bar inside core's slider (320 wide, minus its 48 px value and 12 px gap); follow it if that changes
    .width(260);
    column![slider_for(env, key, range, step).map(Message::Setting), labels].spacing(2).into()
}
