//! Shared widgets: the React UI's common_components/ and the config page's setting_box/_components/
//! + _templates/, styled like their *.module.scss.
//!
//! Two kinds:
//! * plain widgets, generic over the page's message (`switch(on, state, msg)`);
//! * `*_for(env, key, ..)` widgets bound to a store key: they read the value / state / draft and emit
//!   [`Setting`] messages (`.map(Message::Setting)` in the page, then `env.setting(msg)` in update).
use crate::env::{Env, Setting};
use crate::store::{value_text, State};
use crate::theme::{self, size, *};
use iced::widget::canvas::{self, Frame, Path, Stroke};
use iced::widget::{button, checkbox as iced_checkbox, column, container, pick_list, row, rule, scrollable, slider as iced_slider, space, svg, text_input, toggler, tooltip, Column, Svg, Text};
use iced::{mouse, window, Alignment, Background, Border, Color, Element, Fill, Length, Padding, Point, Radians, Rectangle, Renderer, Shrink, Theme};
use serde_json::{json, Value};
use std::ops::RangeInclusive;
use std::time::{Duration, Instant};

// ----------------------------------------------------------------------------------- basics

/// Text in the UI font, 14 px, the default colour. Use this instead of iced's `text`.
pub fn text<'a>(content: impl iced::widget::text::IntoFragment<'a>) -> Text<'a> {
    iced::widget::text(content).font(theme::font()).size(size::BODY)
}

/// An SVG icon tinted `color`, `size` px square (set `.width()` again for wide ones such as `icons::vrct()`).
pub fn icon<'a>(handle: svg::Handle, size: f32, color: Color) -> Svg<'a> {
    iced::widget::svg(handle).width(size).height(size).style(move |_, _| svg::Style { color: Some(color) })
}

/// A container style with only a background (and an optional corner radius).
pub fn background(color: Color, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(color.into()),
        border: Border { radius: radius.into(), ..Border::default() },
        ..container::Style::default()
    }
}

/// The 1 px line under each setting row (`--dark_800_color`).
pub fn divider<'a, M: 'a>() -> Element<'a, M> {
    rule::horizontal(1).style(|_| rule::Style { color: DARK_800, radius: 0.0.into(), fill_mode: rule::FillMode::Full, snap: true }).into()
}

/// A scrollable with the React UI's thin dark scrollbar.
pub fn scroll<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> scrollable::Scrollable<'a, M> {
    scrollable(content).style(|theme, status| {
        let mut style = scrollable::default(theme, status);
        let rail = scrollable::Rail {
            background: Some(DARK_925.into()),
            border: Border { radius: 4.0.into(), ..Border::default() },
            scroller: scrollable::Scroller { background: DARK_800.into(), border: Border { radius: 4.0.into(), ..Border::default() } },
        };
        style.vertical_rail = rail;
        style.horizontal_rail = rail;
        style
    })
}

/// A tooltip above `content` (common_components/tooltip).
pub fn tip<'a, M: 'a>(content: impl Into<Element<'a, M>>, label: impl iced::widget::text::IntoFragment<'a>) -> Element<'a, M> {
    tooltip(content, container(text(label).size(12)).padding([4, 8]).style(background(DARK_1000, 4.0)), tooltip::Position::Top)
        .gap(6)
        .into()
}

// ----------------------------------------------------------------------------------- labels and rows

/// SectionLabelComponent: a 20 px heading and a fading line.
pub fn section_label<'a, M: 'a>(label: impl iced::widget::text::IntoFragment<'a>) -> Element<'a, M> {
    let line = container(space().height(1).width(Fill)).width(Fill).style(|_| container::Style {
        background: Some(Background::Gradient(
            iced::gradient::Linear::new(iced::Degrees(90.0)).add_stop(0.0, DARK_400).add_stop(0.35, DARK_600).add_stop(1.0, DARK_800).into(),
        )),
        ..container::Style::default()
    });
    row![text(label).size(size::SECTION), line].spacing(20).align_y(Alignment::Center).padding([0, 8]).into()
}

/// LabelComponent: label (16 px) and an optional description (12 px, grey). Push warnings /
/// a link under it with [`warning_line`] / [`link_button`].
pub fn label_block<'a, M: 'a>(label: impl iced::widget::text::IntoFragment<'a>, desc: Option<String>) -> Column<'a, M> {
    let mut block = column![text(label).size(size::LABEL)].spacing(4).max_width(380);
    if let Some(desc) = desc.filter(|d| !d.is_empty()) {
        block = block.push(text(desc).size(size::DESC).color(DARK_500));
    }
    block
}

/// One warning under a label (LabelComponent add_warnings).
pub fn warning_line<'a, M: 'a>(label: impl iced::widget::text::IntoFragment<'a>) -> Element<'a, M> {
    row![icon(crate::icons::warning(), 14.0, WARNING), text(label).size(size::DESC).color(WARNING)]
        .spacing(6)
        .align_y(Alignment::Center)
        .into()
}

/// A setting row (_templates TemplatesContainerWrapper): label left, control right, a line under it;
/// stacked when the window is narrow. `id` is the row's widget id, which the config search scrolls
/// to and highlights: use the key under `config_page.<tab>` in the locale files (`"mic_threshold"`).
pub fn setting_row<'a, M: 'a>(env: &Env, id: &str, label: impl Into<Element<'a, M>>, control: impl Into<Element<'a, M>>) -> Element<'a, M> {
    let content: Element<'a, M> = if env.ui.is_break_point {
        column![label.into(), control.into()].spacing(20).into()
    } else {
        row![container(label).width(Fill), control.into()].spacing(20).align_y(Alignment::Center).into()
    };
    let highlighted = env.ui.highlight.as_deref() == Some(id);
    column![
        container(content).padding(size::ROW_PADDING).width(Fill).id(id.to_string()).style(move |_| {
            if highlighted {
                container::Style {
                    background: Some(Color { a: 0.16, ..PRIMARY_400 }.into()),
                    border: Border { radius: 6.0.into(), width: 2.0, color: Color { a: 0.7, ..PRIMARY_400 } },
                    ..container::Style::default()
                }
            } else {
                container::Style::default()
            }
        }),
        divider()
    ]
    .into()
}

/// [`setting_row`] with the label and description from `config_page.<tab>.<id>.label` / `.desc`.
pub fn setting<'a, M: 'a>(env: &Env, tab: &str, id: &str, control: impl Into<Element<'a, M>>) -> Element<'a, M> {
    let base = format!("config_page.{tab}.{id}");
    let desc = env.i18n.has(&format!("{base}.desc")).then(|| env.t(&format!("{base}.desc")));
    setting_row(env, id, label_block(env.t(&format!("{base}.label")), desc), control)
}

// ----------------------------------------------------------------------------------- buttons

fn button_style(base: Color, hover: Color, pressed: Color, disabled: Color) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let color = match status {
            button::Status::Active => base,
            button::Status::Hovered => hover,
            button::Status::Pressed => pressed,
            button::Status::Disabled => disabled,
        };
        button::Style {
            background: Some(color.into()),
            text_color: if status == button::Status::Disabled { DARK_500 } else { TEXT },
            border: Border { radius: size::RADIUS.into(), ..Border::default() },
            ..button::Style::default()
        }
    }
}

/// The green button (_SaveButton, download): `on_press` None disables it.
pub fn primary_button<'a, M: Clone + 'a>(label: impl iced::widget::text::IntoFragment<'a>, on_press: Option<M>) -> button::Button<'a, M> {
    button(text(label)).padding([8, 12]).on_press_maybe(on_press).style(button_style(PRIMARY_600, PRIMARY_500, PRIMARY_700, PRIMARY_800))
}

/// A grey button.
pub fn secondary_button<'a, M: Clone + 'a>(label: impl iced::widget::text::IntoFragment<'a>, on_press: Option<M>) -> button::Button<'a, M> {
    button(text(label)).padding([8, 12]).on_press_maybe(on_press).style(button_style(DARK_800, DARK_750, DARK_850, DARK_850))
}

/// A flat button around anything (hover background, no background at rest).
pub fn flat_button<'a, M: Clone + 'a>(content: impl Into<Element<'a, M>>, on_press: Option<M>) -> button::Button<'a, M> {
    button(content).padding(4).on_press_maybe(on_press).style(button_style(Color::TRANSPARENT, DARK_800, DARK_950, Color::TRANSPARENT))
}

/// An icon button (ActionButton, ResetButton): `size` px icon, grey, lighter on hover.
pub fn icon_button<'a, M: Clone + 'a>(handle: svg::Handle, size: f32, on_press: Option<M>) -> button::Button<'a, M> {
    flat_button(icon(handle, size, DARK_400), on_press).padding(6)
}

/// CloseButton (the snackbar's, the splash's): an × in a round hover area.
pub fn close_button<'a, M: Clone + 'a>(on_press: M, small: bool) -> Element<'a, M> {
    let size = if small { 12.0 } else { 18.0 };
    button(icon(crate::icons::cancel(), size, DARK_450))
        .padding(if small { 6 } else { 8 })
        .on_press(on_press)
        .style(|_, status| button::Style {
            background: matches!(status, button::Status::Hovered | button::Status::Pressed).then(|| DARK_800.into()),
            border: Border { radius: 100.0.into(), ..Border::default() },
            ..button::Style::default()
        })
        .into()
}

/// _OpenWebpageButton: a label and the external-link icon. Open the page in update with `env.open_url(url)`.
pub fn link_button<'a, M: Clone + 'a>(label: impl iced::widget::text::IntoFragment<'a>, on_press: M) -> Element<'a, M> {
    flat_button(
        row![text(label).size(size::DESC).color(PRIMARY_300), icon(crate::icons::external_link(), 12.0, PRIMARY_300)]
            .spacing(4)
            .align_y(Alignment::Center),
        Some(on_press),
    )
    .into()
}

// ----------------------------------------------------------------------------------- spinner

/// The rotating loader (common_css loader mixin, CircularProgress). Animates itself while shown
/// (redraws at ~30 fps only while on screen); costs nothing when not displayed.
pub fn spinner<'a, M: 'a>(size: f32) -> Element<'a, M> {
    iced::widget::canvas(Ring { value: None, color: PRIMARY_400 }).width(size).height(size).into()
}

/// A determinate ring (CircularProgress variant="determinate"): `fraction` 0..=1 of a circle.
pub fn progress_ring<'a, M: 'a>(size: f32, fraction: f32, color: Color) -> Element<'a, M> {
    iced::widget::canvas(Ring { value: Some(fraction.clamp(0.0, 1.0)), color }).width(size).height(size).into()
}

struct Ring {
    value: Option<f32>,
    color: Color,
}

#[derive(Default)]
struct Turn {
    start: Option<Instant>,
    angle: f32,
}

impl<M> canvas::Program<M> for Ring {
    type State = Turn;

    fn update(&self, state: &mut Turn, event: &iced::Event, _: Rectangle, _: mouse::Cursor) -> Option<canvas::Action<M>> {
        if self.value.is_some() {
            return None;
        }
        let iced::Event::Window(window::Event::RedrawRequested(now)) = event else { return None };
        let start = *state.start.get_or_insert(*now);
        // one turn in 0.6 s, as the CSS loader
        state.angle = now.duration_since(start).as_secs_f32() / 0.6 * std::f32::consts::TAU;
        Some(canvas::Action::request_redraw_at(*now + Duration::from_millis(33)))
    }

    fn draw(&self, state: &Turn, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<canvas::Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let width = (bounds.width / 10.0).max(2.0);
        let center = Point::new(bounds.width / 2.0, bounds.height / 2.0);
        let radius = bounds.width.min(bounds.height) / 2.0 - width / 2.0;
        let arc = |start: f32, sweep: f32| {
            Path::new(|b| {
                b.arc(canvas::path::Arc { center, radius, start_angle: Radians(start), end_angle: Radians(start + sweep) })
            })
        };
        let stroke = |color: Color| Stroke::default().with_color(color).with_width(width);
        match self.value {
            Some(fraction) => {
                frame.stroke(&arc(0.0, std::f32::consts::TAU), stroke(DARK_800));
                frame.stroke(&arc(-std::f32::consts::FRAC_PI_2, fraction * std::f32::consts::TAU), stroke(self.color));
            }
            None => {
                frame.stroke(&arc(state.angle, std::f32::consts::FRAC_PI_2), stroke(DARK_400));
                frame.stroke(&arc(state.angle + std::f32::consts::PI, std::f32::consts::FRAC_PI_2), stroke(self.color));
            }
        }
        vec![frame.into_geometry()]
    }
}

// ----------------------------------------------------------------------------------- switch / checkbox

/// SwitchBox / ToggleSwitch. Pending: a spinner beside it, clicks ignored.
pub fn switch<'a, M: Clone + 'a>(on: bool, state: State, on_toggle: M) -> Element<'a, M> {
    let pending = state == State::Pending;
    let toggle = toggler(on)
        .size(18)
        .on_toggle_maybe((!pending).then_some(move |_| on_toggle.clone()))
        .style(move |_, status| {
            let on = matches!(status, toggler::Status::Active { is_toggled: true } | toggler::Status::Hovered { is_toggled: true } | toggler::Status::Disabled { is_toggled: true });
            toggler::Style {
                background: if on { PRIMARY_400 } else { DARK_775 }.into(),
                background_border_width: 0.0,
                background_border_color: Color::TRANSPARENT,
                foreground: if pending { DARK_600 } else { DARK_400 }.into(),
                foreground_border_width: 0.0,
                foreground_border_color: Color::TRANSPARENT,
                text_color: None,
                border_radius: None,
                padding_ratio: 0.1,
            }
        });
    with_spinner(toggle, pending)
}

/// [`switch`] bound to a bool key (`/set/enable|disable/<key>`).
pub fn switch_for<'a>(env: &Env, key: &'static str) -> Element<'a, Setting> {
    switch(env.store.bool(key), env.store.state(key), Setting::Toggle(key))
}

/// Checkbox (the settings' on/off box). `on_toggle` None: not available (greyed).
pub fn checkbox<'a, M: Clone + 'a>(on: bool, state: State, on_toggle: Option<M>) -> Element<'a, M> {
    let pending = state == State::Pending;
    let available = on_toggle.is_some();
    let box_ = iced_checkbox(on)
        .size(24)
        .on_toggle_maybe(on_toggle.filter(|_| !pending).map(|m| move |_| m.clone()))
        .style(move |_, status| {
            let (checked, hovered) = match status {
                iced_checkbox::Status::Active { is_checked } => (is_checked, false),
                iced_checkbox::Status::Hovered { is_checked } => (is_checked, true),
                iced_checkbox::Status::Disabled { is_checked } => (is_checked, false),
            };
            let accent = if pending { PRIMARY_800 } else if !available { DARK_800 } else { PRIMARY_600 };
            iced_checkbox::Style {
                background: if checked { accent } else { Color::TRANSPARENT }.into(),
                icon_color: TEXT,
                border: Border { radius: 4.0.into(), width: 2.0, color: if checked || hovered { accent } else { DARK_700 } },
                text_color: None,
            }
        });
    with_spinner(box_, pending)
}

/// [`checkbox`] bound to a bool key.
pub fn checkbox_for<'a>(env: &Env, key: &'static str) -> Element<'a, Setting> {
    checkbox(env.store.bool(key), env.store.state(key), Some(Setting::Toggle(key)))
}

fn with_spinner<'a, M: 'a>(control: impl Into<Element<'a, M>>, pending: bool) -> Element<'a, M> {
    let slot: Element<'a, M> = if pending { spinner(20.0) } else { space().width(20).into() };
    row![slot, control.into()].spacing(12).align_y(Alignment::Center).into()
}

// ----------------------------------------------------------------------------------- dropdown

/// One option of a [`dropdown`]: the id sent to the backend and the label shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub id: String,
    pub label: String,
}

impl Choice {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self { id: id.into(), label: label.into() }
    }

    /// Options whose label is their id (the React `arrayToObject` lists).
    pub fn same(ids: impl IntoIterator<Item = impl Into<String>>) -> Vec<Self> {
        ids.into_iter().map(|id| {
            let id = id.into();
            Self { label: id.clone(), id }
        }).collect()
    }
}

impl std::fmt::Display for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

/// DropdownMenu. Shows the selected option's label (or the id itself when it is not in the list),
/// "Loading..." while pending.
pub fn dropdown<'a, M: Clone + 'a>(options: Vec<Choice>, selected: &str, state: State, on_select: impl Fn(String) -> M + 'a) -> Element<'a, M> {
    let pending = state == State::Pending;
    let current = options.iter().find(|c| c.id == selected).cloned();
    let placeholder = if pending { "Loading...".to_string() } else { selected.to_string() };
    let list = pick_list(options, current, move |choice: Choice| on_select(choice.id))
        .placeholder(placeholder)
        .font(theme::font())
        .text_size(size::BODY)
        .padding([8, 14])
        .width(Length::Fixed(200.0))
        .style(move |_, status| pick_list::Style {
            text_color: if pending { DARK_550 } else { TEXT },
            placeholder_color: if pending { DARK_550 } else { TEXT },
            handle_color: DARK_400,
            background: match status {
                pick_list::Status::Hovered | pick_list::Status::Opened { is_hovered: true } => DARK_925,
                _ => DARK_950,
            }
            .into(),
            border: Border { radius: size::RADIUS.into(), ..Border::default() },
        })
        .menu_style(|_| iced::overlay::menu::Style {
            background: DARK_875.into(),
            border: Border { radius: size::RADIUS.into(), width: 1.0, color: DARK_600 },
            text_color: TEXT,
            selected_text_color: PRIMARY_200,
            selected_background: DARK_800.into(),
            shadow: iced::Shadow::default(),
        });
    // shortcut: a pending dropdown still opens (pick_list has no disabled state); its choice is ignored
    if pending {
        return iced::widget::stack![list, iced::widget::mouse_area(space().width(Fill).height(Fill))].into();
    }
    list.into()
}

/// [`dropdown`] bound to a string key: choosing sends `/set/data/<key>` with the option's id.
pub fn dropdown_for<'a>(env: &Env, key: &'static str, options: Vec<Choice>) -> Element<'a, Setting> {
    dropdown(options, &env.store.str(key), env.store.state(key), move |id| Setting::Set(key, Value::String(id)))
}

// ----------------------------------------------------------------------------------- slider

/// Slider with its value beside it. `on_change` while dragging, `on_release` when let go.
pub fn slider<'a, M: Clone + 'a>(
    range: RangeInclusive<f64>,
    value: f64,
    step: f64,
    on_change: impl Fn(f64) -> M + 'a,
    on_release: M,
) -> Element<'a, M> {
    let decimals = if step.fract() == 0.0 { 0 } else { step.to_string().split('.').nth(1).map_or(0, str::len) };
    let bar = iced_slider(range, value, on_change).step(step).on_release(on_release).width(Fill).style(|_, status| iced_slider::Style {
        rail: iced_slider::Rail {
            backgrounds: (PRIMARY_400.into(), DARK_775.into()),
            width: 4.0,
            border: Border { radius: 2.0.into(), ..Border::default() },
        },
        handle: iced_slider::Handle {
            shape: iced_slider::HandleShape::Circle { radius: if status == iced_slider::Status::Active { 7.0 } else { 8.0 } },
            background: PRIMARY_300.into(),
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        },
    });
    row![bar, text(format!("{value:.decimals$}")).width(48).align_x(Alignment::End)]
        .spacing(12)
        .align_y(Alignment::Center)
        .width(Length::Fixed(320.0))
        .into()
}

/// [`slider`] bound to a number key: dragging keeps a draft, letting go sends `/set/data/<key>`
/// (an integer when `step` is whole, as the React UI sends it).
pub fn slider_for<'a>(env: &Env, key: &'static str, range: RangeInclusive<f64>, step: f64) -> Element<'a, Setting> {
    let value = env.store.draft_or_value(key);
    let value = value.as_f64().unwrap_or(*range.start());
    let whole = step.fract() == 0.0;
    slider(range, value, step, move |v| Setting::Draft(key, if whole { json!(v.round() as i64) } else { json!(v) }), Setting::SaveDraft(key))
}

// ----------------------------------------------------------------------------------- entries

/// _Entry: a text input in the dark box. Chain `.on_input(..)`, `.on_submit(..)`, `.secure(true)`, `.width(..)`.
pub fn entry<'a, M: Clone + 'a>(placeholder: &str, value: &str) -> text_input::TextInput<'a, M> {
    text_input(placeholder, value).font(theme::font()).size(size::BODY).padding(6).style(|_, status| text_input::Style {
        background: DARK_875.into(),
        border: Border {
            radius: size::RADIUS.into(),
            width: 1.0,
            color: if matches!(status, text_input::Status::Focused { .. }) { PRIMARY_400 } else { DARK_750 },
        },
        icon: DARK_550,
        placeholder: DARK_600,
        value: if status == text_input::Status::Disabled { DARK_500 } else { TEXT },
        selection: PRIMARY_600_44,
    })
}

/// _SaveButton: "Save" (or `label`), a spinner while pending.
pub fn save_button<'a, M: Clone + 'a>(env: &Env, pending: bool, on_press: M) -> Element<'a, M> {
    let content: Element<'a, M> =
        if pending { spinner(14.0) } else { text(env.t("config_page.common.save_button_label")).into() };
    button(container(content).center_x(Shrink))
        .padding([8, 12])
        .width(Length::Shrink)
        .on_press_maybe((!pending).then_some(on_press))
        .style(button_style(PRIMARY_600, PRIMARY_500, PRIMARY_700, PRIMARY_800))
        .into()
}

/// EntryWithSaveButton: input + Save; Enter saves too. Disabled while pending.
pub fn entry_with_save<'a, M: Clone + 'a>(
    env: &Env,
    value: &str,
    width: f32,
    pending: bool,
    on_input: impl Fn(String) -> M + 'a,
    on_save: M,
) -> Element<'a, M> {
    let input = entry("", value)
        .width(width)
        .on_input_maybe((!pending).then_some(on_input))
        .on_submit_maybe((!pending).then(|| on_save.clone()));
    row![input, save_button(env, pending, on_save)].spacing(8).align_y(Alignment::Center).into()
}

/// [`entry_with_save`] bound to a key: typing keeps a draft, Save / Enter sends `/set/data/<key>`
/// with the text. `delete_if_empty`: an empty text sends `/delete/data/<key>` (API keys).
pub fn entry_with_save_for<'a>(env: &Env, key: &'static str, width: f32, delete_if_empty: bool) -> Element<'a, Setting> {
    let value = value_text(env.store.draft_or_value(key));
    let save = if delete_if_empty { Setting::SaveDraftOrDelete(key) } else { Setting::SaveDraft(key) };
    entry_with_save(env, &value, width, env.store.is_pending(key), move |s| Setting::Draft(key, Value::String(s)), save)
}

// ----------------------------------------------------------------------------------- radio

/// One option of a [`radio_group`].
#[derive(Debug, Clone, Default)]
pub struct RadioOption {
    pub id: String,
    pub label: String,
    pub desc: Option<String>,
    /// A small badge after the label ("Recommended").
    pub tag: Option<String>,
    pub disabled: bool,
}

impl RadioOption {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self { id: id.into(), label: label.into(), ..Self::default() }
    }
    pub fn desc(mut self, desc: impl Into<String>) -> Self {
        self.desc = Some(desc.into());
        self
    }
    pub fn tag(mut self, tag: impl Into<String>) -> Self {
        self.tag = Some(tag.into());
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// RadioButton: the options in a row (or a column when `vertical`). Pending: a spinner, all disabled.
pub fn radio_group<'a, M: Clone + 'a>(
    options: Vec<RadioOption>,
    selected: &str,
    state: State,
    vertical: bool,
    on_select: impl Fn(String) -> M + 'a,
) -> Element<'a, M> {
    let pending = state == State::Pending;
    let items: Vec<Element<'a, M>> = options
        .into_iter()
        .map(|option| {
            let is_selected = option.id == selected;
            let enabled = !option.disabled && !pending && !is_selected;
            let ring = container(space().width(0).height(0)).width(20).height(20).style(move |_| container::Style {
                border: Border {
                    radius: 10.0.into(),
                    width: if is_selected { 6.0 } else { 3.0 },
                    color: if is_selected { PRIMARY_400 } else if option.disabled || pending { DARK_825 } else { DARK_600 },
                },
                ..container::Style::default()
            });
            let label_color = if option.disabled || pending { DARK_600 } else { TEXT };
            let mut heading = row![ring, text(option.label).color(label_color)].spacing(10).align_y(Alignment::Center);
            if let Some(tag) = option.tag {
                heading = heading.push(container(text(tag).size(11)).padding([2, 5]).style(|_| container::Style {
                    background: Some(DARK_888.into()),
                    border: Border { radius: 2.0.into(), width: 1.0, color: DARK_800 },
                    ..container::Style::default()
                }));
            }
            let mut body = column![heading].spacing(6);
            if let Some(desc) = option.desc {
                body = body.push(text(desc).size(size::DESC).color(if is_selected { DARK_400 } else { DARK_500 }));
            }
            let message = on_select(option.id);
            button(body)
                .padding([6, 8])
                .on_press_maybe(enabled.then_some(message))
                .style(|_, status| button::Style {
                    background: match status {
                        button::Status::Hovered => Some(DARK_850.into()),
                        button::Status::Pressed => Some(DARK_925.into()),
                        _ => None,
                    },
                    text_color: TEXT,
                    border: Border { radius: size::RADIUS.into(), ..Border::default() },
                    ..button::Style::default()
                })
                .into()
        })
        .collect();
    let group: Element<'a, M> =
        if vertical { Column::with_children(items).spacing(4).into() } else { iced::widget::Row::with_children(items).spacing(4).wrap().into() };
    if pending {
        row![spinner(20.0), group].spacing(8).align_y(Alignment::Center).into()
    } else {
        group
    }
}

/// [`radio_group`] bound to a string key: choosing sends `/set/data/<key>`.
pub fn radio_for<'a>(env: &Env, key: &'static str, options: Vec<RadioOption>, vertical: bool) -> Element<'a, Setting> {
    radio_group(options, &env.store.str(key), env.store.state(key), vertical, move |id| Setting::Set(key, Value::String(id)))
}

/// Padding helper re-exported for pages: `pad(top, right, bottom, left)`.
pub fn pad(top: f32, right: f32, bottom: f32, left: f32) -> Padding {
    Padding { top, right, bottom, left }
}
