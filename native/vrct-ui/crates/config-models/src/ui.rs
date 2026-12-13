//! The composites these tabs need that core does not have (setting_box/_components): a dropdown with a
//! placeholder / width / disabled state, the card radio, the API key entry, the model selector, the
//! download button, the compute device pair, the connection check and the word list editor.
use crate::{logic, Message};
use vrct_ui_core::iced::widget::{button, column, container, float, pick_list, row, space, stack, text_input, Column, Row};
use vrct_ui_core::iced::{Alignment, Border, Color, Fill, Length, Shrink};
use vrct_ui_core::theme::{self, size, *};
use vrct_ui_core::widget::*;
use vrct_ui_core::{icons, json, Element, Env, Setting, State, Value};

/// A section heading the config search can scroll to (`id`: its locale key).
pub fn section<'a>(id: &str, label: impl Into<String>) -> Element<'a, Message> {
    container(section_label(label.into())).id(id.to_string()).into()
}

/// _DropdownMenu: like core's dropdown, with a placeholder for an id not in the list, a width, and a
/// disabled state (a box that does not open).
pub fn menu<'a, M: Clone + 'a>(
    options: Vec<Choice>,
    selected: &str,
    placeholder: &str,
    state: State,
    width: impl Into<Length>,
    enabled: bool,
    on_select: impl Fn(String) -> M + 'a,
) -> Element<'a, M> {
    let width = width.into();
    let pending = state == State::Pending;
    let current = options.iter().find(|c| c.id == selected).cloned();
    if pending || !enabled {
        let label = if pending { "Loading...".to_string() } else { current.map_or_else(|| placeholder.to_string(), |c| c.label) };
        return container(
            row![text(label).color(DARK_550).width(Fill), icon(icons::narrow_arrow_down(), 10.0, DARK_700)].align_y(Alignment::Center),
        )
        .padding([8, 14])
        .width(width)
        .style(background(DARK_950, size::RADIUS))
        .into();
    }
    pick_list(options, current, move |choice: Choice| on_select(choice.id))
        .placeholder(placeholder.to_string())
        .font(theme::font())
        .text_size(size::BODY)
        .padding([8, 14])
        .width(width)
        .menu_height(200.0)
        .style(|_, status| pick_list::Style {
            text_color: TEXT,
            placeholder_color: TEXT,
            handle_color: DARK_400,
            background: match status {
                pick_list::Status::Hovered | pick_list::Status::Opened { is_hovered: true } => DARK_925,
                _ => DARK_950,
            }
            .into(),
            border: Border { radius: size::RADIUS.into(), ..Border::default() },
        })
        .menu_style(|_| vrct_ui_core::iced::overlay::menu::Style {
            background: DARK_875.into(),
            border: Border { radius: size::RADIUS.into(), width: 1.0, color: DARK_600 },
            text_color: TEXT,
            selected_text_color: PRIMARY_200,
            selected_background: DARK_800.into(),
            shadow: vrct_ui_core::iced::Shadow::default(),
        })
        .into()
}

/// A small grey (or green) button: the download button's and the Models tab's.
pub fn small_button<'a>(label: impl Into<String>, on_press: Option<Message>, primary: bool) -> Element<'a, Message> {
    let (base, hover) = if primary { (PRIMARY_600, PRIMARY_500) } else { (DARK_800, DARK_750) };
    button(text(label.into()).size(12))
        .padding(8)
        .on_press_maybe(on_press)
        .style(move |_, status| button::Style {
            background: Some(match status {
                button::Status::Hovered => hover,
                button::Status::Disabled => Color { a: 0.45, ..base },
                _ => base,
            }
            .into()),
            text_color: if status == button::Status::Disabled { Color { a: 0.45, ..TEXT } } else { TEXT },
            border: Border { radius: 2.0.into(), ..Border::default() },
            ..button::Style::default()
        })
        .into()
}

/// The text-like link button of the model selector ("Download other models →").
pub fn text_link<'a>(label: impl Into<String>, on_press: Message) -> Element<'a, Message> {
    flat_button(text(label.into()).size(13).color(PRIMARY_200), Some(on_press)).into()
}

// ----------------------------------------------------------------------------------- cards

/// One card of [`cards`] (RadioButton `cards`).
pub struct Card<'a> {
    pub id: String,
    pub label: String,
    pub tag: Option<String>,
    pub desc: Option<String>,
    pub disabled: bool,
    pub action: Option<Element<'a, Message>>,
}

fn ring<'a>(selected: bool, greyed: bool) -> Element<'a, Message> {
    container(space().width(0).height(0))
        .width(20)
        .height(20)
        .style(move |_| container::Style {
            border: Border {
                radius: 10.0.into(),
                width: if selected { 6.0 } else { 3.0 },
                color: if selected { PRIMARY_400 } else if greyed { DARK_825 } else { DARK_600 },
            },
            ..container::Style::default()
        })
        .into()
}

/// The radio cards, three a row (RadioButton.module.scss `.cards`).
pub fn cards<'a>(items: Vec<Card<'a>>, selected: &str, pending: bool, on_select: impl Fn(String) -> Message) -> Element<'a, Message> {
    let mut grid = Column::new().spacing(8);
    let mut line: Vec<Element<'a, Message>> = Vec::new();
    let count = items.len();
    for (i, card) in items.into_iter().enumerate() {
        let is_selected = card.id == selected;
        let greyed = card.disabled || pending;
        let color = if greyed { DARK_600 } else { TEXT };
        let mut heading = row![ring(is_selected, greyed), text(card.label).color(color).width(Fill)].spacing(10).align_y(Alignment::Center);
        if let Some(tag) = card.tag {
            heading = heading.push(container(text(tag).size(11).color(color)).padding([2, 5]).style(|_| container::Style {
                background: Some(DARK_888.into()),
                border: Border { radius: 2.0.into(), width: 1.0, color: DARK_800 },
                ..container::Style::default()
            }));
        }
        let mut body = column![heading].spacing(6);
        if let Some(desc) = card.desc {
            let desc_color = if greyed { DARK_650 } else if is_selected { DARK_400 } else { DARK_500 };
            body = body.push(text(desc).size(size::DESC).color(desc_color));
        }
        let message = on_select(card.id);
        let choose = button(body)
            .padding(10)
            .width(Fill)
            .on_press_maybe((!greyed && !is_selected).then_some(message))
            .style(|_, status| button::Style {
                background: match status {
                    button::Status::Hovered => Some(DARK_850.into()),
                    button::Status::Pressed => Some(DARK_925.into()),
                    _ => None,
                },
                text_color: TEXT,
                border: Border { radius: 6.0.into(), ..Border::default() },
                ..button::Style::default()
            });
        let mut inside = column![choose].width(Fill);
        if let Some(action) = card.action {
            inside = inside.push(container(action).align_right(Fill).padding([0, 8]).padding(vrct_ui_core::widget::pad(0.0, 8.0, 6.0, 8.0)));
        }
        line.push(
            container(inside)
                .width(Fill)
                .style(move |_| container::Style {
                    background: Some(DARK_875.into()),
                    border: Border { radius: 6.0.into(), width: 1.0, color: if is_selected { PRIMARY_400 } else { Color::TRANSPARENT } },
                    ..container::Style::default()
                })
                .into(),
        );
        if line.len() == 3 || i + 1 == count {
            while line.len() < 3 {
                line.push(space().width(Fill).into());
            }
            grid = grid.push(Row::with_children(std::mem::take(&mut line)).spacing(8));
        }
    }
    if pending {
        // RadioButton's loader: left of the cards, outside the layout (no shift)
        let loader = float(spinner(20.0)).translate(|_, _| vrct_ui_core::iced::Vector::new(-18.0, 0.0));
        return stack![grid, container(loader).height(Fill).center_y(Fill)].into();
    }
    grid.into()
}

// ----------------------------------------------------------------------------------- entries

/// AuthKey: the key's entry and Save; a saved key sits under an "Edit" cover until pressed.
/// `input_id`: the entry's widget id (focused when the cover is pressed).
pub fn auth_key<'a>(env: &Env, key: &'static str, editing: bool, width: f32, secure: bool) -> Element<'a, Message> {
    let value = vrct_ui_core::store::value_text(env.store.draft_or_value(key));
    let pending = env.store.is_pending(key);
    if !editing && !value.is_empty() {
        let cover = button(container(text(env.t("config_page.common.edit_button_label"))).center_x(Fill))
            .padding([8, 12])
            .width(width + 70.0)
            .on_press(Message::EditKey(key))
            .style(|_, status| button::Style {
                background: Some(if status == button::Status::Hovered { DARK_1000_AA } else { Color { a: 0.4, ..DARK_1000 } }.into()),
                text_color: TEXT,
                border: Border { radius: size::RADIUS.into(), width: 1.0, color: DARK_700 },
                ..button::Style::default()
            });
        return cover.into();
    }
    let input = entry("", &value)
        .id(format!("{key}__input"))
        .secure(secure)
        .width(width)
        .on_input_maybe((!pending).then_some(move |s| Message::Setting(Setting::Draft(key, Value::String(s)))))
        .on_submit_maybe((!pending).then_some(Message::Setting(Setting::SaveDraftOrDelete(key))));
    row![input, save_button(env, pending, Message::Setting(Setting::SaveDraftOrDelete(key)))].spacing(10).align_y(Alignment::Center).into()
}

/// The entry's widget id inside [`auth_key`].
pub fn auth_key_input(key: &str) -> vrct_ui_core::iced::widget::Id {
    vrct_ui_core::iced::widget::Id::from(format!("{key}__input"))
}

/// ConnectionCheckButton: the state above a "Connection Check" button.
pub fn connection_check<'a>(env: &Env, key: &'static str) -> Element<'a, Message> {
    let status: Element<'a, Message> = if env.store.is_pending(key) {
        row![text(env.t("config_page.common.connection_check.checking")).size(12).color(DARK_200), spinner(14.0)].spacing(6).into()
    } else if env.store.bool(key) {
        row![text(env.t("config_page.common.connection_check.connected")).size(12).color(DARK_200), icon(icons::check_mark(), 12.0, PRIMARY_300)]
            .spacing(6)
            .align_y(Alignment::Center)
            .into()
    } else {
        row![text(env.t("config_page.common.connection_check.disconnected")).size(12).color(DARK_200), icon(icons::x_mark(), 12.0, ERROR)]
            .spacing(6)
            .align_y(Alignment::Center)
            .into()
    };
    let check = button(text(env.t("config_page.common.connection_check.button_label")).color(DARK_100))
        .padding(16)
        .on_press(Message::CheckConnection(key))
        .style(|_, status| button::Style {
            background: match status {
                button::Status::Hovered => Some(DARK_825.into()),
                button::Status::Pressed => Some(DARK_900.into()),
                _ => None,
            },
            text_color: DARK_100,
            border: Border { radius: size::RADIUS.into(), ..Border::default() },
            ..button::Style::default()
        });
    column![status, check].spacing(8).align_x(Alignment::Center).into()
}

/// WordListEditor: the words (when `expanded`), an entry and Add. Commas separate several words.
/// The list slot is always there, so the entry keeps its focus when the first word appears.
pub fn word_list<'a>(env: &Env, key: &'static str, input: &str, expanded: bool, placeholder: Option<String>) -> Element<'a, Message> {
    let words = env.store.strings(key);
    let list: Element<'a, Message> = if expanded && !words.is_empty() {
        let chips = words.into_iter().map(|word| {
            let remove = env.t_with("config_page.transcription.mic_word_filter.remove_word", &[("word", &word)]);
            container(
                row![
                    text(word.clone()),
                    tip(flat_button(icon(icons::cancel(), 20.0, ERROR), Some(Message::ListRemove(key, word))).padding(2), remove)
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding(pad(2.0, 2.0, 2.0, 10.0))
            .style(background(DARK_800, size::RADIUS))
            .into()
        });
        container(scroll(Row::with_children(chips).spacing(6).wrap().vertical_spacing(6)).width(Fill)).max_height(200.0).width(Fill).into()
    } else {
        space().height(0).into()
    };
    let width = if placeholder.is_some() { Length::Fill } else { Length::Fixed(300.0) };
    let field: text_input::TextInput<'a, Message> = entry(placeholder.as_deref().unwrap_or(""), input)
        .width(width)
        .on_input(move |s| Message::ListInput(key, s))
        .on_submit(Message::ListAdd(key));
    let add = primary_button(env.t("config_page.transcription.mic_word_filter.add_button_label"), Some(Message::ListAdd(key)));
    column![list, row![field, add].spacing(20).align_y(Alignment::Center)].spacing(20).align_x(Alignment::Center).width(Fill).into()
}

/// The words of `input` (comma separated) added to `current`, without duplicates; None: nothing new.
pub fn add_words(current: &[String], input: &str) -> Option<Vec<String>> {
    let mut next = current.to_vec();
    for word in input.split(',').map(str::trim).filter(|w| !w.is_empty()) {
        if !next.iter().any(|w| w == word) {
            next.push(word.to_string());
        }
    }
    (next.len() > current.len()).then_some(next)
}

// ----------------------------------------------------------------------------------- models

/// The weights a selector offers, in model_list order: (id, weight).
pub type Weights<'a> = Vec<(&'a str, &'a Value)>;

/// ModelSelector: the installed models, the one downloading, and a way to the Models tab.
pub fn model_selector<'a>(env: &Env, weights: &Weights<'_>, selected_key: &'static str) -> Element<'a, Message> {
    let installed: Vec<&(&str, &Value)> = weights.iter().filter(|(_, w)| logic::flag(w, "is_downloaded")).collect();
    let mut controls = Column::new().spacing(8).align_x(Alignment::Start);
    let has_models = !installed.is_empty();
    if has_models {
        // a model being deleted or waiting for its download worker cannot be chosen
        let choices = Choice::same(
            installed.iter().filter(|(_, w)| !logic::flag(w, "is_deleting") && !logic::flag(w, "awaiting_idle")).map(|(id, _)| id.to_string()),
        );
        let selected = env.store.str(selected_key);
        let placeholder = if installed.iter().any(|(id, _)| *id == selected) { selected.clone() } else { env.t("config_page.models.select_model") };
        controls = controls.push(menu(choices, &selected, &placeholder, env.store.state(selected_key), 260.0, true, move |id| {
            Message::Setting(Setting::Set(selected_key, Value::String(id)))
        }));
    } else {
        controls = controls.push(text(env.t("config_page.models.no_models")).size(13).color(DARK_400));
    }
    if let Some((id, weight)) = weights.iter().find(|(_, w)| logic::is_downloading(w)) {
        let progress = logic::progress(weight).map(|p| format!("{}%", p.round())).unwrap_or_default();
        controls = controls.push(text(env.t_with("config_page.models.downloading_model", &[("model", id), ("progress", &progress)])).size(13).color(DARK_400));
    }
    let link: Element<'a, Message> = if has_models {
        text_link(env.t("config_page.models.download_other"), Message::GoToModels)
    } else {
        primary_button(env.t("config_page.models.download_in_models"), Some(Message::GoToModels)).into()
    };
    controls = controls.push(link);
    controls.into()
}

/// _DownloadButton: a spinner while busy; progress and Cancel while downloading; else Download /
/// Resume and Delete.
pub fn download_button<'a>(env: &Env, kind: &'static str, id: &str, weight: &Value, row: Option<&Value>, selected: &str, selected_pending: bool) -> Element<'a, Message> {
    let busy = logic::flag(weight, "awaiting_idle") || logic::flag(weight, "is_deleting");
    let content: Element<'a, Message> = if busy {
        spinner(30.0)
    } else if logic::is_downloading(weight) {
        let ring: Element<'a, Message> = match logic::progress(weight).filter(|p| *p < 100.0) {
            Some(p) => stack![
                progress_ring(30.0, ((p / 10.0).floor() / 10.0) as f32, PRIMARY_300),
                container(text(format!("{}%", p.round())).size(10)).center(30)
            ]
            .into(),
            None => spinner(30.0),
        };
        row![ring, small_button(env.t("config_page.models.cancel"), Some(Message::Cancel(id.to_string())), false)]
            .spacing(6)
            .align_y(Alignment::Center)
            .into()
    } else {
        let partial = row.is_some_and(|r| logic::flag(r, "partial"));
        let downloaded = logic::flag(weight, "is_downloaded");
        let mut buttons = Row::new().spacing(6).align_y(Alignment::Center);
        if !downloaded {
            let label = env.t(if partial { "config_page.models.resume" } else { "config_page.common.model_download_button_label" });
            buttons = buttons.push(small_button(label, Some(Message::Download(kind, id.to_string())), true));
        }
        if downloaded || partial {
            let in_use = row.is_some_and(|r| logic::flag(r, "in_use")) || selected == id;
            let enabled = row.is_some() && !in_use && !selected_pending;
            let delete = small_button(env.t("config_page.models.delete"), enabled.then(|| Message::Delete(id.to_string())), false);
            buttons = buttons.push(if in_use { tip(delete, env.t("config_page.models.error_in_use")) } else { delete });
        }
        buttons.into()
    };
    container(content).align_right(Shrink).width(Length::Shrink).into()
}

/// MultiDropdownMenu of ComputeDevice: the device, then the processing type, each with its label.
/// `prefix`: "translation" or "transcription".
pub fn compute_device<'a>(env: &Env, prefix: &'static str, label: String) -> Element<'a, Message> {
    let (list_key, device_key, type_key) = match prefix {
        "translation" => (
            "selectable_translation_compute_device_list",
            "selected_translation_compute_device",
            "selected_translation_compute_type",
        ),
        _ => (
            "selectable_transcription_compute_device_list",
            "selected_transcription_compute_device",
            "selected_transcription_compute_type",
        ),
    };
    let devices = env.store.get(list_key);
    let selected = logic::selected_device(devices, env.store.get(device_key));
    let enabled = !env.store.is_pending(device_key) && !env.store.is_pending(type_key);
    let device_choices: Vec<Choice> = logic::device_labels(devices).into_iter().map(|(id, label)| Choice::new(id, label)).collect();
    let device_id = selected.map(|i| i.to_string()).unwrap_or_default();
    let types = selected.map(|i| devices[i]["compute_types"].clone()).unwrap_or(Value::Null);
    let type_choices: Vec<Choice> = logic::compute_types(&types)
        .into_iter()
        .map(|(id, template)| {
            let label = match template {
                Some(t) => env.t_with(&format!("config_page.common.compute_device.{t}"), &[("type_name", &id)]),
                None => id.clone(),
            };
            Choice::new(id, label)
        })
        .collect();
    let selected_type = env.store.str(type_key);
    let devices_list = devices.clone();
    let device = menu(device_choices, &device_id, &device_id, env.store.state(device_key), 340.0, enabled, move |index| {
        let device = index.parse::<usize>().ok().and_then(|i| devices_list.get(i).cloned()).unwrap_or(Value::Null);
        Message::Setting(Setting::Set(device_key, device))
    });
    let kind = menu(type_choices, &selected_type, &selected_type, env.store.state(type_key), 340.0, enabled, move |id| {
        Message::Setting(Setting::Set(type_key, json!(id)))
    });
    let labelled = |secondary: String, control: Element<'a, Message>| -> Element<'a, Message> {
        column![text(secondary).color(DARK_500), control].spacing(4).into()
    };
    let control = column![
        labelled(env.t("config_page.common.compute_device.label_device"), device),
        labelled(env.t("config_page.common.compute_device.label_type"), kind)
    ]
    .spacing(12);
    setting_row(env, &format!("{prefix}_compute_device"), label_block(label, Some(env.t("config_page.common.compute_device.desc"))), control)
}

/// A row with only a label (LabelOnlyContainer).
pub fn label_row<'a>(env: &Env, id: &str, label: String, desc: Option<String>) -> Element<'a, Message> {
    setting_row(env, id, label_block(label, desc), space().width(0))
}

/// arrow_left.svg turned down (WordFilter's closed list) or up (open). shortcut: iced 0.14's tiny-skia
/// renderer draws nothing for a rotated SVG (`Svg::rotation`), so the SVG itself is turned.
pub fn arrow(up: bool) -> vrct_ui_core::iced::widget::svg::Handle {
    use std::sync::LazyLock;
    use vrct_ui_core::iced::widget::svg::Handle;
    fn turned(degrees: i32) -> Handle {
        let svg = include_str!("../../../../../src-ui/views/assets/arrow_left.svg");
        let svg = svg.replacen("<path", &format!(r#"<g transform="rotate({degrees} 12 12)"><path"#), 1).replacen("</svg>", "</g></svg>", 1);
        Handle::from_memory(svg.into_bytes())
    }
    static UP: LazyLock<Handle> = LazyLock::new(|| turned(90));
    static DOWN: LazyLock<Handle> = LazyLock::new(|| turned(-90));
    if up { UP.clone() } else { DOWN.clone() }
}

/// The warning colour text of the transcription connection panel.
pub fn warning_text<'a>(label: String) -> Element<'a, Message> {
    container(text(label).size(12).color(WARNING)).padding([0, 20]).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_added_once() {
        let current = vec!["a".to_string()];
        assert_eq!(add_words(&current, " b, a ,,c"), Some(vec!["a".into(), "b".into(), "c".into()]));
        assert_eq!(add_words(&current, "a, "), None);
    }
}
