//! What the main page draws, styled after the *.module.scss beside each React component.
use crate::language::{self, TRANSLATORS};
use crate::log::{Category, Entry, Line};
use crate::{osc_available, MainPage, Message, Selector, HOLD, INPUT_ID, LOG_ID, MESSAGES_ID, MESSAGES_PADDING_BOTTOM};
use iced::border::{self, Radius};
use iced::widget::text::Wrapping;
use iced::widget::{button, column, container, image, mouse_area, opaque, responsive, row, scrollable, space, stack, svg, text_editor, Column, Row};
use iced::{keyboard, mouse, Alignment, Border, Color, Fill, Length, Padding, Theme};
use std::sync::LazyLock;
use vrct_ui_core::theme::{self, *};
use vrct_ui_core::widget::{background, icon, pad, scroll, setting, slider_for, spinner, text, tip};
use vrct_ui_core::{icons, iced, Element, Env};

const MAIN_FUNCTIONS: [&str; 3] = ["translation", "transcription_send", "transcription_receive"];
/// SidebarSection min-width 23rem; compact: the switch's icon and padding.
const SIDEBAR: f32 = 230.0;
const SIDEBAR_COMPACT: f32 = 48.0;
/// The translator button's height (margin + padding + label): its selector opens above it.
const TRANSLATOR_BUTTON: f32 = 36.0;
/// TranslatorSelector.module.scss .container height
const TRANSLATOR_SELECTOR: f32 = 260.0;

/// A button that is only a background: `base` at rest (and disabled), `hover`, `pressed`.
fn flat(base: Color, hover: Color, pressed: Color, radius: impl Into<Radius>) -> impl Fn(&Theme, button::Status) -> button::Style {
    let radius = radius.into();
    move |_, status| button::Style {
        background: Some(match status {
            button::Status::Hovered => hover,
            button::Status::Pressed => pressed,
            _ => base,
        }
        .into()),
        text_color: TEXT,
        border: Border { radius, ..Border::default() },
        ..button::Style::default()
    }
}

/// `svg` turned upside down. shortcut: iced 0.14's tiny-skia renderer draws nothing for a rotated
/// SVG (`Svg::rotation`), so the React UI's `rotate(180deg)` arrows are flipped in the SVG itself.
fn flipped(svg: &str) -> svg::Handle {
    let svg = svg.replacen("<path", r#"<g transform="rotate(180 12 12)"><path"#, 1).replacen("</svg>", "</g></svg>", 1);
    svg::Handle::from_memory(svg.into_bytes())
}

fn arrow_right() -> svg::Handle {
    static HANDLE: LazyLock<svg::Handle> = LazyLock::new(|| flipped(include_str!("../../../../../src-ui/views/assets/arrow_left.svg")));
    HANDLE.clone()
}

fn arrow_up() -> svg::Handle {
    static HANDLE: LazyLock<svg::Handle> = LazyLock::new(|| flipped(include_str!("../../../../../src-ui/views/assets/narrow_arrow_down.svg")));
    HANDLE.clone()
}

/// The React UI's 0.8rem scrollbar beside the content (root.css), not over it.
fn embedded_scrollbar() -> scrollable::Direction {
    scrollable::Direction::Vertical(scrollable::Scrollbar::new().width(8).scroller_width(8).spacing(0))
}

fn alpha(color: Color, a: u8) -> Color {
    Color { a: f32::from(a) / 255.0, ..color }
}

/// ToggleSwitch (3.6rem x 1.4rem in MainFunctionSwitch): only a picture, its row takes the click.
fn toggle<'a>(on: bool, pending: bool) -> Element<'a, Message> {
    let knob = container(space()).width(12).height(12).style(background(if pending { DARK_600 } else { DARK_400 }, 6.0));
    let inner = if on { row![space::horizontal(), knob] } else { row![knob, space::horizontal()] };
    container(inner).width(36).height(14).padding(1).style(background(if on { PRIMARY_400 } else { DARK_775 }, 7.0)).into()
}

impl MainPage {
    pub(crate) fn page<'a>(&'a self, env: &'a Env) -> Element<'a, Message> {
        container(row![self.sidebar(env), self.main_section(env)]).width(Fill).height(Fill).style(background(DARK_888, 0.0)).into()
    }

    // ------------------------------------------------------------------------------- sidebar

    fn sidebar<'a>(&'a self, env: &'a Env) -> Element<'a, Message> {
        let compact = env.store.bool("main_window_sidebar_compact_mode");
        let logo: Element<'a, Message> =
            if compact { image(icons::chato_white()).width(20).into() } else { image(icons::vrct_logo_for_dark_mode()).width(120).into() };
        let mut body = column![column(MAIN_FUNCTIONS.map(|key| self.function_switch(env, key, compact))).spacing(1)];
        if !compact {
            body = body.push(self.language_settings(env));
        }
        let open_settings = button(container(icon(icons::configuration(), 20.0, DARK_500)).center_x(Fill))
            .padding([8, 0])
            .width(Fill)
            .on_press(Message::OpenConfig)
            .style(flat(Color::TRANSPARENT, DARK_800, DARK_875, 6.0));
        let sidebar = column![
            container(logo).center_x(Fill).center_y(size::MAIN_TOPBAR),
            scroll(body).height(Fill),
            container(open_settings).padding(10),
        ]
        .width(if compact { SIDEBAR_COMPACT } else { SIDEBAR })
        .height(Fill);
        container(sidebar).style(background(DARK_850, 0.0)).into()
    }

    /// MainFunctionSwitch SwitchContainer: the whole row toggles; compact: the icon only.
    fn function_switch<'a>(&'a self, env: &'a Env, key: &'static str, compact: bool) -> Element<'a, Message> {
        let (on, pending) = (env.store.bool(key), env.store.is_pending(key));
        let handle = match key {
            "translation" => icons::translation(),
            "transcription_send" => icons::mic(),
            _ => icons::headphones(),
        };
        let icon_color = if pending { DARK_500 } else if compact { TEXT } else { DARK_350 };
        let content: Element<'a, Message> = if compact {
            container(icon(handle, 18.0, icon_color)).center_x(Fill).into()
        } else {
            row![
                icon(handle, 16.0, icon_color),
                text(env.t(&format!("main_page.{key}"))).color(if pending { DARK_500 } else { TEXT }),
                space::horizontal(),
                toggle(on, pending),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into()
        };
        let switch = button(content)
            .padding(if compact { Padding::new(15.0) } else { Padding::from([16, 14]) })
            .width(Fill)
            .on_press_maybe((!pending).then_some(Message::ToggleFunction(key)))
            .style(flat(DARK_825, DARK_800, DARK_875, 0.0));
        let overlay: Element<'a, Message> = if pending {
            container(spinner(20.0)).center(Fill).into()
        } else if compact && on {
            let indicator = container(space()).width(2).height(26).style(background(PRIMARY_300, 1.0));
            container(indicator).align_right(Fill).center_y(Fill).padding(pad(0.0, 4.0, 0.0, 0.0)).into()
        } else {
            space().into()
        };
        stack![switch, overlay].into()
    }

    /// LanguageSettings: title, preset tabs, the preset's languages and translator.
    fn language_settings<'a>(&'a self, env: &'a Env) -> Element<'a, Message> {
        let tab = language::tab(env);
        let can_change = self.mutation.can_change(env);
        let tabs = Row::with_children(["1", "2", "3"].map(|number| {
            let selected = tab == number;
            button(container(text(number).size(16).color(if selected { DARK_200 } else { DARK_600 })).center(Fill))
                .height(30)
                .width(Fill)
                .on_press_maybe((!selected && can_change).then_some(Message::SelectTab(number)))
                .style(move |_, status| button::Style {
                    background: Some(match status {
                        _ if selected => DARK_800,
                        button::Status::Hovered => DARK_825,
                        button::Status::Pressed => DARK_875,
                        _ => Color::TRANSPARENT,
                    }
                    .into()),
                    border: Border { radius: border::top(6), ..Border::default() },
                    ..button::Style::default()
                })
                .into()
        }));

        let targets = env.store.get("selected_target_languages");
        let several = language::enabled(&targets[&tab]["2"]);
        let target_title = |key: &str| {
            let title = env.t("main_page.target_language");
            if several { format!("{title} {key}") } else { title }
        };
        let mut target_boxes = column![].spacing(2);
        for key in ["1", "2", "3"] {
            let slot = &targets[&tab][key];
            if key == "1" || language::enabled(slot) {
                let on = env.store.bool("transcription_receive");
                target_boxes = target_boxes.push(self.language_box(slot, Selector::Target(key), target_title(key), on.then(icons::headphones)));
            }
        }
        let your = language::slot(env, "selected_your_languages", &tab, "1");
        let your_box =
            self.language_box(your, Selector::Your, env.t("main_page.your_language"), env.store.bool("transcription_send").then(icons::mic));

        let preset = column![your_box, self.swap_button(env, can_change), target_boxes, add_remove(targets, &tab, can_change), self.translator_button(env, &tab)]
            .padding(pad(8.0, 0.0, 0.0, 0.0))
            .width(Fill);
        let block = column![
            container(text(env.t("main_page.language_settings")).color(DARK_400)).center_x(Fill).padding(pad(10.0, 0.0, 8.0, 0.0)),
            tabs,
            container(preset).style(background(DARK_800, 0.0)),
        ];
        let popup: Element<'a, Message> = if self.translators_open {
            let popup = column![container(self.translator_selector(env, &tab, can_change)).height(TRANSLATOR_SELECTOR), space().height(TRANSLATOR_BUTTON)];
            container(popup).align_bottom(Fill).into()
        } else {
            space().into()
        };
        mouse_area(stack![block, popup]).on_exit(Message::CloseTranslators).into()
    }

    /// LanguageSelectorOpenButton: the title (with the mic / headphones icon while that function is
    /// on) and the selected language, which opens the selector.
    fn language_box<'a>(&'a self, slot: &'a vrct_ui_core::Value, selector: Selector, title: String, turned_on: Option<svg::Handle>) -> Element<'a, Message> {
        let open = self.selector == Some(selector);
        let mut title_row = stack![container(text(title).size(16).color(DARK_400)).center_x(Fill)];
        if let Some(handle) = turned_on {
            title_row = title_row.push(container(icon(handle, 14.0, DARK_400)).padding(pad(0.0, 0.0, 0.0, 5.0)).center_y(Fill));
        }
        let language = slot["language"].as_str().unwrap_or("Loading...");
        let country = slot["country"].as_str().unwrap_or("Loading...");
        let arrow = icon(if open { icons::arrow_left() } else { arrow_right() }, 16.0, TEXT);
        let names = column![text(language).size(12), text(format!("({country})")).size(12)].spacing(2).align_x(Alignment::Center).width(Fill);
        let dropdown = button(stack![names, container(arrow).align_right(Fill).center_y(Fill).padding(pad(0.0, 2.0, 0.0, 0.0))])
            .padding([4, 0])
            .width(Fill)
            .on_press(Message::OpenSelector(selector))
            .style(flat(DARK_888, DARK_875, DARK_900, 4.0));
        container(column![title_row, dropdown].spacing(8)).padding(8).width(Fill).style(background(DARK_825, 0.0)).into()
    }

    /// LanguageSwapButton: "Translate Both Languages", "Switch Languages" while hovered.
    fn swap_button<'a>(&'a self, env: &'a Env, can_change: bool) -> Element<'a, Message> {
        let label = env.t(if self.swap_hovered { "main_page.swap_button_label" } else { "main_page.translate_each_other_label" });
        let arrow = |up: bool| icon(if up { arrow_up() } else { icons::narrow_arrow_down() }, 16.0, DARK_500);
        let content = row![
            arrow(true),
            container(text(label).size(12).wrapping(Wrapping::None).color(if self.swap_hovered { DARK_200 } else { DARK_500 })).center_x(Fill),
            arrow(false)
        ]
        .align_y(Alignment::Center);
        let swap = button(content)
            .padding([4, 8])
            .width(Fill)
            .on_press_maybe(can_change.then_some(Message::Swap))
            .style(flat(Color::TRANSPARENT, DARK_750, DARK_850, 6.0));
        container(mouse_area(swap).on_enter(Message::SwapHover(true)).on_exit(Message::SwapHover(false))).padding([8, 20]).into()
    }

    /// TranslatorSelectorOpenButton: "Translator: <name>", a warning when your language is also a target.
    fn translator_button<'a>(&'a self, env: &'a Env, tab: &str) -> Element<'a, Message> {
        let label = if env.store.is_pending("selectable_translation_engines") {
            "Loading...".to_string()
        } else {
            language::translator_label(env.store.get("selected_translation_engines")[tab].as_str().unwrap_or("")).replace('\n', " ")
        };
        let mut content = row![text(format!("{}:", env.t("main_page.translator"))).size(12), text(label).size(12)].spacing(2).align_y(Alignment::Center);
        if language::same_language(env, tab) {
            content = content.push(icon(icons::warning(), 18.0, WARNING));
        }
        let open = button(container(content).center_x(Fill))
            .padding([6, 0])
            .width(Fill)
            .on_press(Message::ToggleTranslators)
            .style(flat(Color::TRANSPARENT, DARK_875, DARK_900, 6.0));
        container(open).padding(4).height(TRANSLATOR_BUTTON).into()
    }

    /// TranslatorSelector: the translators two by two; unavailable ones greyed.
    fn translator_selector<'a>(&'a self, env: &'a Env, tab: &str, can_change: bool) -> Element<'a, Message> {
        let available = env.store.strings("selectable_translation_engines");
        let selected = env.store.get("selected_translation_engines")[tab].as_str().unwrap_or("").to_string();
        let default_label = env.t("common.default_label");
        let boxes = TRANSLATORS.chunks(2).map(|pair| {
            Row::with_children(pair.iter().map(|&(id, label)| {
                let is_available = available.iter().any(|a| a == id);
                let is_selected = id == selected;
                let name = text(label).align_x(Alignment::Center).color(if is_available { TEXT } else { DARK_600 });
                let tile = button(container(name).center(Fill))
                    .width(94)
                    .height(62)
                    .padding(0)
                    .on_press_maybe((is_available && can_change).then_some(Message::PickTranslator(id)))
                    .style(move |_, status| button::Style {
                        background: Some(match status {
                            _ if !is_available => DARK_950,
                            button::Status::Hovered => DARK_825,
                            button::Status::Pressed => DARK_900,
                            _ => DARK_875,
                        }
                        .into()),
                        text_color: TEXT,
                        border: Border { radius: 2.0.into(), width: if is_selected { 2.0 } else { 0.0 }, color: PRIMARY_300 },
                        ..button::Style::default()
                    });
                let tile = container(tile).padding(pad(8.0, 8.0, 0.0, 0.0));
                if id != "CTranslate2" {
                    return tile.into();
                }
                let badge = container(text(default_label.clone()).size(12)).padding([2, 4]).style(move |_| container::Style {
                    background: Some(DARK_875.into()),
                    border: Border { radius: 2.0.into(), width: 1.0, color: if is_selected { PRIMARY_300 } else { DARK_1000 } },
                    ..container::Style::default()
                });
                stack![tile, container(badge).align_right(102)].into()
            }))
            .spacing(4)
            .into()
        });
        let list = Column::with_children(boxes).spacing(6).padding([20, 0]).align_x(Alignment::Center).width(Fill);
        let mut layers = stack![scroll(list).width(Fill).height(Fill)].width(Fill).height(Fill);
        if language::same_language(env, tab) {
            let warning = env.t_with(
                "main_page.translator_selector.is_selected_same_language",
                &[
                    ("your_language", &env.t("main_page.your_language")),
                    ("target_language", &env.t("main_page.target_language")),
                    ("ctranslate2", "CTranslate2 / LLM"),
                ],
            );
            // pointer-events: none in React: a plain text layer lets the clicks through
            layers = layers.push(
                container(text(warning).align_x(Alignment::Center))
                    .padding([40, 10])
                    .center_x(Fill)
                    .height(Fill)
                    .style(background(alpha(DARK_1000, 0x66), 0.0)),
            );
        }
        opaque(container(layers).width(Fill).height(Fill).style(background(alpha(DARK_1000, 0xdd), 0.0)))
    }

    // ------------------------------------------------------------------------------- main section

    fn main_section<'a>(&'a self, env: &'a Env) -> Element<'a, Message> {
        let content = column![self.top_bar(env), self.messages(env)].width(Fill).height(Fill);
        // the same two layers always: the input box keeps its focus when the selector opens / closes
        let overlay: Element<'a, Message> = match self.selector {
            Some(selector) => opaque(self.language_selector(env, selector)),
            None => space().into(),
        };
        stack![content, overlay].width(Fill).height(Fill).into()
    }

    fn top_bar<'a>(&'a self, env: &'a Env) -> Element<'a, Message> {
        let compact = env.store.bool("main_window_sidebar_compact_mode");
        let arrow = svg(if compact { arrow_right() } else { icons::arrow_left() })
            .width(Fill)
            .height(Fill)
            .content_fit(iced::ContentFit::Fill)
            .style(|_, _| svg::Style { color: Some(DARK_400) });
        let compact_button =
            button(arrow).width(22).height(Fill).padding([11, 0]).on_press(Message::ToggleCompact).style(flat(DARK_850, DARK_800, DARK_900, 0.0));
        let mic_mute_sync = quick_setting(
            env,
            env.t("config_page.others.vrc_mic_mute_sync.label"),
            env.store.bool("vrc_mic_mute_sync"),
            env.store.is_pending("vrc_mic_mute_sync"),
            osc_available(env),
            Message::ToggleMicMuteSync,
        );
        let help = button(icon(icons::help(), 24.0, DARK_400)).padding(6).on_press(Message::OpenHelp).style(flat(Color::TRANSPARENT, DARK_800, DARK_900, 6.0));
        let right = row![
            quick_setting(env, env.t("main_page.foreground"), self.foreground, false, true, Message::ToggleForeground),
            mic_mute_sync,
            help
        ]
        .spacing(10)
        .height(Fill)
        .align_y(Alignment::Center);
        row![compact_button, space::horizontal(), right].height(size::MAIN_TOPBAR).padding(pad(0.0, 16.0, 0.0, 0.0)).into()
    }

    /// MessageContainer: the log, the separator that resizes, the input box (message_box_ratio %).
    fn messages<'a>(&'a self, env: &'a Env) -> Element<'a, Message> {
        let stored = env.store.f64("message_box_ratio");
        let ratio = self.ratio_draft.unwrap_or(if stored > 0.0 { stored } else { 20.0 }) as f32;
        let body = responsive(move |size| {
            let inner = (size.height - MESSAGES_PADDING_BOTTOM).max(0.0);
            // .message_box_resize_wrapper: min-height 3.8rem, max-height 90%
            let input_height = (inner * ratio / 100.0).min(inner * 0.9).max(38.0);
            let line = if self.separator_hovered || self.drag.is_some() { PRIMARY_300 } else { Color::TRANSPARENT };
            let separator = mouse_area(container(container(space()).width(Fill).height(4).style(background(line, 0.0))).center_y(8).width(Fill))
                .interaction(mouse::Interaction::ResizingVertically)
                .on_press(Message::DragStart)
                .on_enter(Message::SeparatorHover(true))
                .on_exit(Message::SeparatorHover(false));
            column![self.log_box(env), separator, self.input_box(env, input_height)]
                .padding(pad(0.0, 16.0, MESSAGES_PADDING_BOTTOM, 16.0))
                .into()
        });
        container(body).id(MESSAGES_ID).width(Fill).height(Fill).into()
    }

    /// LogBox with MessageLogSettingsContainer: a settings tab peeks in while the log is hovered.
    fn log_box<'a>(&'a self, env: &'a Env) -> Element<'a, Message> {
        let em = (env.store.f64("textbox_ui_scaling") as f32 / 100.0).max(0.1) * 10.0;
        let em = if env.store.get("textbox_ui_scaling").is_null() { 10.0 } else { em };
        let show_resend = env.store.bool("show_resend_button");
        let entries = Column::with_children(self.log.entries.iter().map(|entry| self.entry(env, entry, em, show_resend))).padding(10).width(Fill);
        let log = scroll(entries)
            .direction(embedded_scrollbar())
            .id(LOG_ID)
            .width(Fill)
            .height(Fill)
            .on_scroll(|v| Message::LogScrolled(v.absolute_offset().y + v.bounds().height >= v.content_bounds().height - 5.0));
        let log = container(log).width(Fill).height(Fill).style(background(DARK_900, 8.0));
        let settings: Element<'a, Message> = if self.log_settings_open {
            let slider = slider_for(env, "textbox_ui_scaling", 40.0..=200.0, 10.0).map(Message::Setting);
            let panel = container(setting(env, "appearance", "textbox_ui_size", slider))
                .padding(6)
                .width(Fill)
                .height(180)
                .center_y(180)
                .style(background(alpha(DARK_825, 0xcc), 0.0));
            opaque(mouse_area(panel).on_exit(Message::CloseLogSettings))
        } else if self.log_hovered {
            let toggle = button(container(icon(icons::configuration(), 18.0, DARK_500)).center(Fill))
                .width(30)
                .height(30)
                .padding(0)
                .on_press(Message::OpenLogSettings)
                .style(flat(DARK_825, DARK_800, DARK_825, 15.0));
            container(toggle).center_x(Fill).into()
        } else {
            space().into()
        };
        mouse_area(stack![log, settings].width(Fill).height(Fill)).on_enter(Message::LogHover(true)).on_exit(Message::LogHover(false)).into()
    }

    /// MessageContainer (log_box): time, category and the message with its translations; a sent
    /// message shows the resend button while hovered (Appearance > show_resend_button).
    fn entry<'a>(&'a self, env: &'a Env, entry: &'a Entry, em: f32, show_resend: bool) -> Element<'a, Message> {
        let time = text(&entry.time).size(em).color(DARK_600);
        let (label, color) = match entry.category {
            Category::Sent => (env.t("main_page.message_log.sent"), SENT_400),
            Category::System => (env.t("main_page.message_log.system"), PRIMARY_300),
            Category::Received if entry.ocr => {
                (env.t_with("main_page.message_log.received_ocr", &[("ocr", &env.t("main_page.ocr"))]), RECEIVED_300)
            }
            Category::Received => (env.t("main_page.message_log.received"), RECEIVED_300),
        };
        let category = text(label).size(em).color(color);
        let padding = Padding::from([0.6 * em, 0.0]);
        let end = entry.category == Category::Sent;
        let wrapper: Element<'a, Message> = match entry.category {
            Category::System => container(
                row![time, category, text(&entry.original.message).size(12).color(DARK_500)].spacing(6).align_y(Alignment::Center),
            )
            .center_x(Fill)
            .padding(padding)
            .into(),
            _ => {
                let info: Element<'a, Message> = if end {
                    let mut info = row![time, category].spacing(0.8 * em).align_y(Alignment::Center);
                    if entry.pending {
                        info = info.push(spinner(0.8 * em));
                    }
                    info.into()
                } else {
                    row![category, time].spacing(0.8 * em).into()
                };
                let mut body = column![].width(Fill).align_x(if end { Alignment::End } else { Alignment::Start });
                if entry.translations.is_empty() {
                    body = body.push(message_line(&entry.original, em, end));
                } else {
                    body = body.push(text(&entry.original.message).size(em).color(DARK_450).width(Fill).align_x(if end { Alignment::End } else { Alignment::Start }));
                    for line in &entry.translations {
                        body = body.push(message_line(line, em, end));
                    }
                }
                column![info, body].width(Fill).padding(padding).align_x(if end { Alignment::End } else { Alignment::Start }).into()
            }
        };
        if !(end && show_resend) {
            return wrapper;
        }
        let hovered = self.hovered.as_ref() == Some(&entry.id);
        let mut line = row![wrapper].spacing(6);
        if hovered {
            line = line.push(self.resend_button(env, &entry.id, em));
        }
        mouse_area(line).on_enter(Message::EntryHover(entry.id.clone(), true)).on_exit(Message::EntryHover(entry.id.clone(), false)).into()
    }

    /// MessageSubMenuContainer: hold to resend (a bar fills for 0.5 s), click to edit.
    fn resend_button<'a>(&'a self, env: &'a Env, id: &str, em: f32) -> Element<'a, Message> {
        let width = 3.8 * em;
        let held = match &self.hold {
            Some((held, since)) if held == id => (since.elapsed().as_secs_f32() / HOLD.as_secs_f32()).min(1.0),
            _ => 0.0,
        };
        let bar = container(space().width(width * held).height(0.4 * em)).style(background(SENT_400, 0.0));
        let content = stack![
            container(icon(icons::send_message(), 2.2 * em, DARK_400)).center(Fill).padding(pad(0.8 * em, 0.0, 0.0, 0.0)),
            container(icon(icons::refresh_2(), 1.8 * em, SENT_400)).center(Fill).padding(pad(0.0, 0.8 * em, 1.2 * em, 0.0)),
            container(bar).center_x(Fill).padding(pad(0.4 * em, 0.0, 0.0, 0.0)),
        ];
        let button = container(content).width(width).height(Fill).style(background(DARK_825, 0.0));
        let button = mouse_area(button)
            .on_press(Message::HoldStart(id.to_string()))
            .on_release(Message::HoldRelease)
            .on_exit(Message::HoldLeave)
            .interaction(mouse::Interaction::Pointer);
        tip(button, env.t("main_page.message_log.resend_button_on_hover_desc"))
    }

    /// MessageInputBox: Enter sends (unless the Appearance setting turns that off), Shift+Enter is a
    /// new line, Shift+Up / Shift+Down walk the sent messages.
    fn input_box<'a>(&'a self, env: &'a Env, height: f32) -> Element<'a, Message> {
        let button_type = env.store.str("send_message_button_type");
        let enter_sends = button_type != "show_and_disable_enter_key";
        let editor = text_editor(&self.input)
            .id(INPUT_ID)
            .on_action(Message::Edit)
            .key_binding(move |press| {
                if !matches!(press.status, text_editor::Status::Focused { .. }) {
                    return None;
                }
                let shift = press.modifiers.shift();
                match press.key.as_ref() {
                    keyboard::Key::Named(keyboard::key::Named::ArrowUp) if shift => Some(text_editor::Binding::Custom(Message::History(true))),
                    keyboard::Key::Named(keyboard::key::Named::ArrowDown) if shift => Some(text_editor::Binding::Custom(Message::History(false))),
                    keyboard::Key::Named(keyboard::key::Named::Enter) if !shift && enter_sends => Some(text_editor::Binding::Custom(Message::Submit)),
                    _ => text_editor::Binding::from_key_press(press),
                }
            })
            .font(theme::font())
            .size(16)
            .padding(8)
            .height(Fill)
            .style(|_, _| text_editor::Style {
                background: DARK_875.into(),
                border: Border { radius: size::RADIUS.into(), width: 1.0, color: DARK_750 },
                placeholder: DARK_600,
                value: TEXT,
                selection: PRIMARY_600_44,
            });
        let mut input = row![editor].spacing(10).height(height);
        if button_type != "hide" {
            input = input.push(
                button(container(icon(icons::send_message(), 20.0, DARK_400)).center(Fill))
                    .width(height.min(100.0))
                    .height(Fill)
                    .on_press(Message::Submit)
                    .style(flat(DARK_850, DARK_825, DARK_900, size::RADIUS)),
            );
        }
        input.into()
    }

    /// LanguageSelector: the languages by first letter in balanced columns (CSS column-width 16rem).
    fn language_selector<'a>(&'a self, env: &'a Env, selector: Selector) -> Element<'a, Message> {
        let title = match selector {
            Selector::Your => env.t("main_page.language_selector.title_your_language"),
            Selector::Target(key) => {
                let title = env.t("main_page.language_selector.title_target_language");
                let tab = language::tab(env);
                if language::enabled(language::slot(env, "selected_target_languages", &tab, "2")) { format!("{title} ({key})") } else { title }
            }
        };
        let go_back = button(container(text(env.t("common.go_back_button_label")).color(DARK_400)).center_y(Fill))
            .height(Fill)
            .padding(pad(0.0, 20.0, 0.0, 16.0))
            .on_press(Message::CloseSelector)
            .style(flat(DARK_800, DARK_750, DARK_875, 0.0));
        let top = container(stack![container(text(title).size(20).color(DARK_400)).center(Fill), row![container(go_back).width(Length::Shrink)]])
            .height(size::MAIN_TOPBAR)
            .style(background(DARK_850, 0.0));
        let list = responsive(move |size| {
            let groups = language::group_by_letter(env.store.get("selectable_language_list"));
            const GAP: f32 = 14.0;
            let columns = (((size.width - 26.0 + GAP) / (160.0 + GAP)).floor() as usize).max(1);
            let weights: Vec<usize> = groups.iter().map(|(_, items)| items.len() + 1).collect();
            let mut groups: Vec<_> = groups.into_iter().map(Some).collect();
            let columns = language::balance(&weights, columns).into_iter().map(|indices| {
                Column::with_children(indices.into_iter().filter_map(|i| groups[i].take()).map(|(letter, items)| {
                    let buttons = items.into_iter().map(|(language, country)| {
                        button(text(format!("{language} ({country})")))
                            .padding([8, 6])
                            .width(Fill)
                            .on_press(Message::PickLanguage(language.to_string(), country.to_string()))
                            .style(flat(Color::TRANSPARENT, DARK_825, DARK_888, 0.0))
                            .into()
                    });
                    column![text(letter).color(DARK_500), Column::with_children(buttons).spacing(1)]
                        .spacing(1)
                        .padding(pad(0.0, 0.0, 14.0, 0.0))
                        .into()
                }))
                .width(Fill)
                .into()
            });
            scroll(Row::with_children(columns).spacing(GAP).padding(pad(10.0, 10.0, 80.0, 16.0)).width(Fill))
                .direction(embedded_scrollbar())
                .width(Fill)
                .height(Fill)
                .into()
        });
        container(column![top, list]).width(Fill).height(Fill).style(background(DARK_875, 0.0)).into()
    }
}

/// AddRemoveTargetLanguageButtons: − (down to one target) and + (up to three).
fn add_remove<'a>(targets: &vrct_ui_core::Value, tab: &str, can_change: bool) -> Element<'a, Message> {
    let preset = &targets[tab];
    let button_for = |handle: svg::Handle, disabled: bool, add: bool, radius: Radius| {
        button(icon(handle, 8.0, if disabled { DARK_700 } else { DARK_200 }))
            .padding([6, 10])
            .on_press_maybe((!disabled && can_change).then_some(Message::ChangeTargets(add)))
            .style(flat(DARK_825, DARK_875, DARK_900, radius))
    };
    row![
        space::horizontal(),
        button_for(icons::remove(), !language::enabled(&preset["2"]), false, border::bottom_left(4)),
        button_for(icons::add(), language::enabled(&preset["3"]), true, border::bottom_right(4)),
    ]
    .width(Fill)
    .into()
}

/// OpenQuickSettingButton: a label and "Enabled" / "Disabled"; a warning when it is on but cannot work.
fn quick_setting<'a>(env: &Env, label: String, on: bool, pending: bool, available: bool, message: Message) -> Element<'a, Message> {
    let faded = |color: Color| if pending { alpha(DARK_500, 0x40) } else { color };
    let state: Element<'a, Message> = if on {
        let mut state = row![text(env.t("main_page.state_text_enabled")).size(10).color(faded(if available { PRIMARY_300 } else { WARNING }))]
            .spacing(4)
            .align_y(Alignment::Center);
        if !available {
            state = state.push(icon(icons::warning(), 11.0, WARNING));
        }
        state.into()
    } else {
        text(env.t("main_page.state_text_disabled")).size(10).color(faded(DARK_600)).into()
    };
    let content = column![text(label).size(12).color(faded(TEXT)), state].spacing(2).align_x(Alignment::Center);
    let button = button(container(content).center_y(Fill))
        .height(Fill)
        .padding([0, 8])
        .on_press_maybe((!pending).then_some(message))
        .style(flat(Color::TRANSPARENT, DARK_800, DARK_900, 2.0));
    if pending {
        return stack![button, container(spinner(18.0)).center(Fill)].height(Fill).into();
    }
    button.into()
}

/// MessageWithTransliteration (.message_main, 1.4em): plain text, or the words with their readings above.
fn message_line<'a>(line: &'a Line, em: f32, end: bool) -> Element<'a, Message> {
    let align = if end { Alignment::End } else { Alignment::Start };
    if line.tokens.is_empty() {
        return text(&line.message).size(1.4 * em).width(Fill).align_x(align).into();
    }
    let words = line.tokens.iter().map(|token| {
        let reading: Element<'a, Message> = match &token.ruby {
            Some(ruby) => text(ruby).size(0.7 * em).color(DARK_400).into(),
            None => space().height(0.7 * em * 1.3).into(),
        };
        column![reading, text(&token.orig).size(1.4 * em)].align_x(Alignment::Center).into()
    });
    container(Row::with_children(words).align_y(Alignment::End).wrap().align_x(align)).width(Fill).align_x(align).into()
}

