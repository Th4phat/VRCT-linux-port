//! Device tab (device/Device.jsx): mic and speaker selection, sensitivity mode, the threshold meter
//! (threshold_component/: VolumeCheckButton, SliderAndMeter, ThresholdEntry; useVolume.js).
use crate::{section, ConfigGeneral, Message};
use std::time::{Duration, Instant};
use vrct_ui_core::iced::widget::{button, column, container, opaque, progress_bar, row, slider, space, stack, svg};
use vrct_ui_core::iced::{Alignment, Border, Color, Fill};
use vrct_ui_core::theme::*;
use vrct_ui_core::widget::{background, dropdown_for, entry, icon, label_block, radio_group, setting_row, spinner, switch_for, text, Choice, RadioOption};
use vrct_ui_core::{icons, json, Element, Env, Setting, State};

/// ui_configs.js mic/speaker_threshold_min/max.
const MIN: i64 = 0;
const MAX: i64 = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Mic = 0,
    Speaker = 1,
}

/// The store keys of one side.
pub(crate) struct Keys {
    pub threshold: &'static str,
    pub automatic: &'static str,
    pub vad: &'static str,
    pub check: &'static str,
    pub volume: &'static str,
    pub auto_select: &'static str,
    /// The sensitivity row's setting id.
    pub row: &'static str,
}

const MIC: Keys = Keys {
    threshold: "mic_threshold",
    automatic: "mic_automatic_threshold",
    vad: "mic_vad_filter",
    check: "check_mic_threshold",
    volume: "check_mic_volume",
    auto_select: "auto_mic_select",
    row: "mic_dynamic_energy_threshold",
};
const SPEAKER: Keys = Keys {
    threshold: "speaker_threshold",
    automatic: "speaker_automatic_threshold",
    vad: "speaker_vad_filter",
    check: "check_speaker_threshold",
    volume: "check_speaker_volume",
    auto_select: "auto_speaker_select",
    row: "speaker_dynamic_energy_threshold",
};

impl Side {
    pub(crate) fn keys(self) -> &'static Keys {
        match self {
            Side::Mic => &MIC,
            Side::Speaker => &SPEAKER,
        }
    }

    fn icon(self) -> svg::Handle {
        match self {
            Side::Mic => icons::mic(),
            Side::Speaker => icons::headphones(),
        }
    }
}

/// "vad" / "auto" / "manual" from the two switches behind the radio buttons.
fn mode(env: &Env, keys: &Keys) -> &'static str {
    if env.store.bool(keys.vad) {
        "vad"
    } else if env.store.bool(keys.automatic) {
        "auto"
    } else {
        "manual"
    }
}

/// setMicSensitivityMode: VAD is one switch, auto/manual another.
pub(crate) fn set_mode(env: &mut Env, side: Side, mode: &str) {
    let keys = side.keys();
    let vad = env.store.bool(keys.vad);
    if mode == "vad" {
        if !vad {
            env.setting(Setting::Toggle(keys.vad));
        }
        return;
    }
    if vad {
        env.setting(Setting::Toggle(keys.vad));
    }
    if env.store.bool(keys.automatic) != (mode == "auto") {
        env.setting(Setting::Toggle(keys.automatic));
    }
}

/// VolumeCheckButton / useVolume.js: no "saved" notice, the answer only sets the state.
pub(crate) fn volume_check(env: &mut Env, side: Side) {
    let keys = side.keys();
    if env.store.is_pending(keys.check) {
        return;
    }
    let verb = if env.store.bool(keys.check) {
        "disable"
    } else {
        if side == Side::Speaker {
            env.store.set(keys.volume, json!(0));
        }
        "enable"
    };
    env.store.set_state(keys.check, State::Pending);
    env.send(&format!("/set/{verb}/{}", keys.check), None);
}

/// ThresholdEntry commitValue: the typed text as the value to save (clamped), None to put the saved one back.
pub(crate) fn parse_threshold(text: &str) -> Option<i64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(text.parse::<i64>().unwrap_or(i64::MAX).clamp(MIN, MAX))
}

/// `/set/data/<side>_threshold` with the value as text, as the React range input and entry send it.
/// The value is kept as a draft until the answer, so the meter and entry do not jump back meanwhile.
pub(crate) fn save_threshold(env: &mut Env, side: Side, value: i64) {
    let key = side.keys().threshold;
    env.store.set_draft(key, json!(value));
    env.save(&format!("/set/data/{key}"), Some(json!(value.to_string())));
}

/// The slider was let go: save what it shows.
pub(crate) fn release(env: &mut Env, side: Side) {
    let value = threshold_value(env, side.keys());
    save_threshold(env, side, value);
}

/// The threshold shown (a slider being dragged, else the saved one).
fn threshold_value(env: &Env, keys: &Keys) -> i64 {
    let value = env.store.draft_or_value(keys.threshold);
    value.as_f64().or_else(|| value.as_str().and_then(|s| s.parse().ok())).unwrap_or(0.0) as i64
}

impl ConfigGeneral {
    /// ThresholdEntry onChange: digits only; saves by itself 1 s after the last key unless above the max.
    pub(crate) fn threshold_input(&mut self, side: Side, text: String) {
        if !text.bytes().all(|b| b.is_ascii_digit()) {
            return;
        }
        let over = text.parse::<i64>().map_or(!text.is_empty(), |n| n > MAX);
        self.threshold_save_at[side as usize] = (!text.is_empty() && !over).then(|| Instant::now() + Duration::from_secs(1));
        self.threshold_text[side as usize] = Some(text);
    }

    /// Enter: save the typed value (clamped), or show the saved one again.
    pub(crate) fn threshold_commit(&mut self, env: &mut Env, side: Side) {
        self.threshold_save_at[side as usize] = None;
        if let Some(value) = self.threshold_text[side as usize].take().as_deref().and_then(parse_threshold) {
            save_threshold(env, side, value);
        }
    }

    pub(crate) fn device<'a>(&'a self, env: &'a Env) -> Element<'a, Message> {
        let t = |key: &str| env.t(&format!("config_page.device.{key}"));
        let locked = |key| env.store.bool(key) || env.store.is_pending(key);
        let mic_locked = locked(MIC.auto_select);
        let mic = column![
            section("section_label_mic", t("section_label_mic")),
            setting_row(
                env,
                "mic_host_device",
                label_block(t("mic_host_device.label"), None),
                row![
                    auto_select(env, MIC.auto_select),
                    column![
                        device_dropdown(env, "label_host", "selectable_mic_host_list", "selected_mic_host", mic_locked),
                        device_dropdown(env, "label_device", "selectable_mic_device_list", "selected_mic_device", mic_locked),
                    ]
                    .spacing(12),
                ]
                .spacing(24)
                .align_y(Alignment::Center),
            ),
            self.sensitivity(env, Side::Mic),
        ];
        let speaker = column![
            section("section_label_speaker", t("section_label_speaker")),
            setting_row(
                env,
                "speaker_device",
                label_block(t("speaker_device.label"), None),
                row![
                    auto_select(env, SPEAKER.auto_select),
                    device_dropdown(env, "label_device", "selectable_speaker_device_list", "selected_speaker_device", locked(SPEAKER.auto_select)),
                ]
                .spacing(20)
                .align_y(Alignment::Center),
            ),
            self.sensitivity(env, Side::Speaker),
        ];
        column![mic, speaker].spacing(64).into()
    }

    /// The sensitivity radio buttons and the threshold component under them.
    fn sensitivity<'a>(&'a self, env: &'a Env, side: Side) -> Element<'a, Message> {
        let keys = side.keys();
        let base = format!("config_page.device.{}", keys.row);
        let t = |key: &str| env.t(&format!("{base}.{key}"));
        let mode = mode(env, keys);
        let pending = env.store.is_pending(keys.vad) || env.store.is_pending(keys.automatic);
        // RadioButton with descriptions: equal columns side by side
        let options = [("vad", "option_vad", "desc_for_vad"), ("auto", "option_auto", "desc_for_automatic"), ("manual", "option_manual", "desc_for_manual")]
            .map(|(id, label, desc)| {
                let option = RadioOption::new(id, t(label)).desc(t(desc)).disabled(pending);
                container(radio_group(vec![option], mode, State::Ok, false, move |id| Message::Sensitivity(side, id))).width(Fill).into()
            });
        let slot: Element<'a, Message> = if pending { spinner(20.0) } else { space().width(20).into() };
        let radios = row![slot, row(options).spacing(8)].spacing(8).align_y(Alignment::Center);
        let body = column![column![label_block(t("label"), None), radios].spacing(12), self.threshold(env, side, mode != "manual")].spacing(20);
        setting_row(env, keys.row, body, space().width(0))
    }

    /// ThresholdComponent: the volume check button, the meter with the threshold slider, the entry.
    fn threshold<'a>(&'a self, env: &'a Env, side: Side, automatic: bool) -> Element<'a, Message> {
        let keys = side.keys();
        let typed = self.threshold_text[side as usize].as_deref();
        // the value the meter compares with (SliderAndMeter toNumericThreshold: "Auto" is 0)
        let threshold = if automatic { 0 } else { typed.and_then(parse_threshold).unwrap_or_else(|| threshold_value(env, keys)) };
        let volume = env.store.f64(keys.volume).min(MAX as f64);
        let bar = if volume < threshold as f64 { PRIMARY_750 } else { PRIMARY_400 };
        let meter = progress_bar(0.0..=MAX as f32, volume as f32).girth(8).style(move |_| progress_bar::Style {
            background: DARK_800.into(),
            bar: bar.into(),
            border: Border { radius: 4.0.into(), ..Border::default() },
        });
        let meter = container(meter).center_y(40).width(Fill);
        let meter: Element<'a, Message> = if automatic {
            meter.into()
        } else {
            let thumb = slider(MIN as f64..=MAX as f64, threshold as f64, move |v| Message::ThresholdSlide(side, v))
                .step(1.0)
                .on_release(Message::ThresholdRelease(side))
                .height(40)
                .style(|_, status| slider::Style {
                    rail: slider::Rail { backgrounds: (Color::TRANSPARENT.into(), Color::TRANSPARENT.into()), width: 8.0, border: Border::default() },
                    handle: slider::Handle {
                        shape: slider::HandleShape::Rectangle { width: 4, border_radius: 2.0.into() },
                        background: if status == slider::Status::Active { PRIMARY_600 } else { PRIMARY_500 }.into(),
                        border_width: 0.0,
                        border_color: Color::TRANSPARENT,
                    },
                });
            stack![meter, thumb].width(Fill).into()
        };
        let shown = if automatic {
            env.t(&format!("config_page.device.{}.option_auto", keys.row))
        } else {
            typed.map_or_else(|| threshold.to_string(), str::to_string)
        };
        let input = entry("", &shown)
            .width(60)
            .on_input_maybe((!automatic).then_some(move |s| Message::ThresholdInput(side, s)))
            .on_submit_maybe((!automatic).then_some(Message::ThresholdSubmit(side)));
        row![volume_button(env, side), meter, input].spacing(20).align_y(Alignment::Center).into()
    }
}

/// SwitchBox with its "Auto Select" label above.
fn auto_select<'a>(env: &Env, key: &'static str) -> Element<'a, Message> {
    column![text(env.t("config_page.device.label_auto_select")).color(DARK_500), switch_for(env, key).map(Message::Setting)]
        .spacing(10)
        .align_x(Alignment::Center)
        .into()
}

/// DropdownMenu with its secondary label; greyed and closed while auto select is on.
fn device_dropdown<'a>(env: &Env, label: &str, list: &str, key: &'static str, locked: bool) -> Element<'a, Message> {
    let menu = dropdown_for(env, key, Choice::same(env.store.strings(list))).map(Message::Setting);
    let menu: Element<'a, Message> = if locked {
        let veil = container(space()).width(Fill).height(Fill).style(background(Color { a: 0.55, ..DARK_888 }, 4.0));
        stack![menu, opaque(veil)].into()
    } else {
        menu
    };
    column![text(env.t(&format!("config_page.device.{label}"))).color(DARK_500), menu].spacing(4).into()
}

/// VolumeCheckButton: green while checking, greyed while the answer is pending.
fn volume_button<'a>(env: &Env, side: Side) -> Element<'a, Message> {
    let keys = side.keys();
    let (checking, pending) = (env.store.bool(keys.check), env.store.is_pending(keys.check));
    let fg = if pending { DARK_500 } else { TEXT };
    let content = row![
        icon(side.icon(), 14.0, if pending { DARK_500 } else { DARK_350 }),
        text(env.t("config_page.device.check_volume")).size(12).color(fg)
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    button(content)
        .padding([8, 10])
        .on_press_maybe((!pending).then_some(Message::VolumeCheck(side)))
        .style(move |_, status| {
            let color = match (pending, checking, status) {
                (true, ..) => DARK_850,
                (_, true, button::Status::Hovered) => PRIMARY_450,
                (_, true, button::Status::Pressed) => PRIMARY_550,
                (_, true, _) => PRIMARY_500,
                (_, false, button::Status::Hovered) => DARK_775,
                (_, false, button::Status::Pressed) => DARK_850,
                _ => DARK_800,
            };
            button::Style { background: Some(color.into()), text_color: fg, border: Border { radius: 4.0.into(), ..Border::default() }, ..button::Style::default() }
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use vrct_ui_core::Response;

    #[test]
    fn typed_thresholds_are_clamped_or_refused() {
        assert_eq!(parse_threshold("0500"), Some(500));
        assert_eq!(parse_threshold("2500"), Some(2000));
        assert_eq!(parse_threshold("99999999999999999999999"), Some(2000));
        assert_eq!(parse_threshold(""), None);
        assert_eq!(parse_threshold("12a"), None);
    }

    #[test]
    fn typing_saves_after_a_pause_unless_above_the_max() {
        let mut page = ConfigGeneral::default();
        page.threshold_input(Side::Mic, "12x".into());
        assert_eq!(page.threshold_text[0], None);
        page.threshold_input(Side::Mic, "2500".into());
        assert!(page.threshold_save_at[0].is_none());
        page.threshold_input(Side::Mic, "250".into());
        assert!(page.threshold_save_at[0].is_some());
        let mut env = Env::new(None);
        page.threshold_commit(&mut env, Side::Mic);
        assert_eq!(env.unsent, [("/set/data/mic_threshold".to_string(), Some(json!("250")))]);
        assert!(page.threshold_save_at[0].is_none() && page.threshold_text[0].is_none());
    }

    #[test]
    fn sensitivity_modes_flip_the_right_switches() {
        let mut env = Env::new(None);
        for (endpoint, value) in [("/get/data/mic_vad_filter", true), ("/get/data/mic_automatic_threshold", false)] {
            env.receive(Response { status: 200, endpoint: endpoint.into(), result: json!(value) });
        }
        set_mode(&mut env, Side::Mic, "auto");
        let sent: Vec<&str> = env.unsent.iter().map(|(e, _)| e.as_str()).collect();
        assert_eq!(sent, ["/set/disable/mic_vad_filter", "/set/enable/mic_automatic_threshold"]);
        // the volume check sends a raw request and marks it pending
        volume_check(&mut env, Side::Speaker);
        assert_eq!(env.unsent.last().unwrap().0, "/set/enable/check_speaker_threshold");
        assert!(env.store.is_pending("check_speaker_threshold"));
    }
}
