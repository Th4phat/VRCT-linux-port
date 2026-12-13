//! Advanced tab (advanced_settings/AdvancedSettings.jsx): OSC, WebSocket, OBS browser source, and
//! the colour entry with its picker (color_entry_with_save_button/, react-colorful's HexColorPicker).
use crate::{plain, section, ConfigGeneral, Message};
use vrct_ui_core::iced::widget::canvas::{self, gradient, Frame, Path, Stroke};
use vrct_ui_core::iced::widget::{button, canvas as canvas_widget, column, container, row, space};
use vrct_ui_core::iced::{mouse, Alignment, Border, Color, Fill, Point, Rectangle, Renderer, Size, Theme};
use vrct_ui_core::store::value_text;
use vrct_ui_core::theme::*;
use vrct_ui_core::widget::{checkbox, checkbox_for, entry, entry_with_save, entry_with_save_for, label_block, save_button, section_label, setting, setting_row, warning_line};
use vrct_ui_core::{icons, Element, Env, Setting};

const SQUARE: f32 = 200.0;
const HUE_TOP: f32 = 212.0;
const HUE_HEIGHT: f32 = 24.0;

/// `#RRGGBB` (HEX_COLOR_RE) as bytes.
pub(crate) fn parse_hex(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#').filter(|d| d.len() == 6 && d.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let byte = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

/// As react-colorful writes it: lower case.
pub(crate) fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Hue 0..360, saturation and value 0..1. A grey keeps `hue` (it has none of its own).
pub(crate) fn rgb_to_hsv(rgb: [u8; 3], hue: f32) -> [f32; 3] {
    let [r, g, b] = rgb.map(|c| c as f32 / 255.0);
    let max = r.max(g).max(b);
    let delta = max - r.min(g).min(b);
    let h = if delta == 0.0 {
        hue
    } else if max == r {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    [h, if max == 0.0 { 0.0 } else { delta / max }, max]
}

pub(crate) fn hsv_to_rgb([h, s, v]: [f32; 3]) -> [u8; 3] {
    let f = |n: f32| {
        let k = (n + h / 60.0) % 6.0;
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    [f(5.0), f(3.0), f(1.0)].map(|c| (c * 255.0).round() as u8)
}

/// encodeURIComponent for the WebSocket token.
fn encode_uri_component(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The host the URLs show: a server on every address is reached through this computer.
fn host(env: &Env) -> String {
    let host = env.store.str("websocket_host");
    if host == "0.0.0.0" { "127.0.0.1".into() } else { host }
}

impl ConfigGeneral {
    pub(crate) fn advanced<'a>(&'a self, env: &'a Env) -> Element<'a, Message> {
        let t = |key: &str| env.t(&format!("config_page.advanced_settings.{key}"));
        let text_row = |id: &'static str, width: f32| plain(env, "advanced_settings", id, entry_with_save_for(env, id, width, false).map(Message::Setting));
        let number_row = |id: &'static str| plain(env, "advanced_settings", id, number_entry(env, id));
        let copy_row = |id: &'static str, url: String| {
            setting_row(env, id, label_block(t(&format!("{id}.label")), Some(url.clone())), self.action_button(id, icons::copy_thin(), Message::Copy(id, url)))
        };

        // EnableWebsocketContainer: the OBS browser source needs the WebSocket server, so it locks it on
        let locked = env.store.bool("obs_browser_source");
        let mut websocket_label = label_block(t("enable_websocket.label"), None);
        if locked {
            websocket_label = websocket_label.push(warning_line(t("enable_websocket.locked_by_obs_browser_source")));
        }
        let websocket = checkbox(env.store.bool("websocket_server"), env.store.state("websocket_server"), (!locked).then_some(Message::Setting(Setting::Toggle("websocket_server"))));

        let token = env.store.str("websocket_auth_token");
        let port = env.store.str("websocket_port");
        let websocket_url =
            if token.is_empty() { format!("ws://{}:{port}", host(env)) } else { format!("ws://{}:{port}/?token={}", host(env), encode_uri_component(&token)) };
        let obs_url = format!("http://{}:{}/obs", host(env), env.store.str("obs_browser_source_port"));

        column![
            column![
                text_row("osc_ip_address", 140.0),
                number_row("osc_port"),
                plain(env, "advanced_settings", "open_config_filepath", self.action_button("open_config_filepath", icons::open_folder(), Message::OpenFolder("open_config_filepath", "/run/open_filepath_config_file"))),
            ],
            column![
                section_label("WebSocket"),
                setting_row(env, "enable_websocket", websocket_label, websocket),
                text_row("websocket_host", 140.0),
                number_row("websocket_port"),
                copy_row("websocket_url", websocket_url),
            ],
            column![
                section("obs_browser_source", t("obs_browser_source.section_label")),
                setting(env, "advanced_settings", "enable_obs_browser_source", checkbox_for(env, "obs_browser_source").map(Message::Setting)),
                copy_row("obs_browser_source_url", obs_url),
                number_row("obs_browser_source_port"),
                number_row("obs_browser_source_max_messages"),
                number_row("obs_browser_source_display_duration"),
                number_row("obs_browser_source_fadeout_duration"),
                number_row("obs_browser_source_font_size"),
                plain(env, "advanced_settings", "obs_browser_source_font_color", self.color_entry(env, "obs_browser_source_font_color")),
                number_row("obs_browser_source_font_outline_thickness"),
                plain(env, "advanced_settings", "obs_browser_source_font_outline_color", self.color_entry(env, "obs_browser_source_font_outline_color")),
            ],
        ]
        .spacing(64)
        .into()
    }

    /// ColorEntryWithSaveButton: the hex entry, a swatch opening the picker, Save.
    fn color_entry<'a>(&'a self, env: &'a Env, key: &'static str) -> Element<'a, Message> {
        let value = value_text(env.store.draft_or_value(key));
        let pending = env.store.is_pending(key);
        let input = entry("", &value)
            .width(100)
            .on_input_maybe((!pending).then_some(move |s| Message::ColorInput(key, s)))
            .on_submit_maybe((!pending).then_some(Message::SaveColor(key)));
        let swatch_color = parse_hex(value.trim()).map(|[r, g, b]| Color::from_rgb8(r, g, b));
        let swatch = container(space()).width(Fill).height(Fill).style(move |_| container::Style {
            background: swatch_color.map(Into::into),
            border: Border { radius: 2.0.into(), width: 1.0, color: Color::from_rgba8(0, 0, 0, 0.45) },
            ..container::Style::default()
        });
        let swatch = button(swatch)
            .width(36)
            .height(36)
            .padding(4)
            .on_press_maybe((!pending).then_some(Message::OpenPicker(key)))
            .style(|_, status| button::Style {
                background: Some(DARK_925.into()),
                border: Border {
                    radius: 4.0.into(),
                    width: 1.0,
                    color: match status {
                        button::Status::Hovered => DARK_700,
                        button::Status::Pressed => DARK_650,
                        _ => DARK_800,
                    },
                },
                ..button::Style::default()
            });
        let mut control = column![row![input, swatch, save_button(env, pending, Message::SaveColor(key))].spacing(10).align_y(Alignment::Center)]
            .spacing(4)
            .align_x(Alignment::End);
        // shortcut: the picker opens under the entry in the page flow, not as a floating popover
        if let Some((_, hsv)) = self.picker.filter(|(k, _)| *k == key) {
            let picker = canvas_widget(Picker { key, hsv }).width(SQUARE).height(HUE_TOP + HUE_HEIGHT);
            control = control.push(container(picker).padding(12).style(|_| container::Style {
                background: Some(DARK_950.into()),
                border: Border { radius: 8.0.into(), width: 1.0, color: DARK_800 },
                ..container::Style::default()
            }));
        }
        control.into()
    }
}

/// An entry that takes digits only (the React `value.replace(/[^0-9]/g, "")`), saved as typed.
fn number_entry<'a>(env: &Env, key: &'static str) -> Element<'a, Message> {
    let value = value_text(env.store.draft_or_value(key));
    entry_with_save(env, &value, 100.0, env.store.is_pending(key), move |s| Message::Digits(key, s), Message::Setting(Setting::SaveDraft(key)))
}

/// HexColorPicker: saturation/value square and hue bar.
struct Picker {
    key: &'static str,
    hsv: [f32; 3],
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Drag {
    #[default]
    None,
    Square,
    Hue,
}

impl canvas::Program<Message> for Picker {
    type State = Drag;

    fn update(&self, drag: &mut Drag, event: &canvas::Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<canvas::Action<Message>> {
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                *drag = if p.y < SQUARE { Drag::Square } else if p.y >= HUE_TOP { Drag::Hue } else { return None };
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if *drag != Drag::None => {
                *drag = Drag::None;
                return Some(canvas::Action::capture());
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) if *drag != Drag::None => {}
            _ => return None,
        }
        let p = cursor.position_from(bounds.position())?;
        let unit = |v: f32, size: f32| (v / size).clamp(0.0, 1.0);
        let [h, s, v] = self.hsv;
        let hsv = match drag {
            Drag::Square => [h, unit(p.x, SQUARE), 1.0 - unit(p.y, SQUARE)],
            _ => [unit(p.x, SQUARE) * 360.0, s, v],
        };
        Some(canvas::Action::publish(Message::Pick(self.key, hsv)).and_capture())
    }

    fn draw(&self, _: &Drag, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<canvas::Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let [h, s, v] = self.hsv;
        let rgb = |hsv| {
            let [r, g, b] = hsv_to_rgb(hsv);
            Color::from_rgb8(r, g, b)
        };
        let square = Path::rounded_rectangle(Point::ORIGIN, Size::new(SQUARE, SQUARE), 8.0.into());
        frame.fill(&square, rgb([h, 1.0, 1.0]));
        let white = gradient::Linear::new(Point::ORIGIN, Point::new(SQUARE, 0.0)).add_stop(0.0, Color::WHITE).add_stop(1.0, Color::TRANSPARENT);
        frame.fill(&square, white);
        let black = gradient::Linear::new(Point::ORIGIN, Point::new(0.0, SQUARE)).add_stop(0.0, Color::TRANSPARENT).add_stop(1.0, Color::BLACK);
        frame.fill(&square, black);

        let bar = Path::rounded_rectangle(Point::new(0.0, HUE_TOP), Size::new(SQUARE, HUE_HEIGHT), 8.0.into());
        let hues = (0..=6).fold(gradient::Linear::new(Point::new(0.0, HUE_TOP), Point::new(SQUARE, HUE_TOP)), |g, i| {
            g.add_stop(i as f32 / 6.0, rgb([i as f32 * 60.0 % 360.0, 1.0, 1.0]))
        });
        frame.fill(&bar, hues);

        let pointer = |frame: &mut Frame, center: Point, color: Color| {
            let circle = Path::circle(center, 12.0);
            frame.fill(&circle, color);
            frame.stroke(&circle, Stroke::default().with_color(Color::WHITE).with_width(2.0));
        };
        pointer(&mut frame, Point::new(s * SQUARE, (1.0 - v) * SQUARE), rgb(self.hsv));
        pointer(&mut frame, Point::new(h / 360.0 * SQUARE, HUE_TOP + HUE_HEIGHT / 2.0), rgb([h, 1.0, 1.0]));
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(&self, _: &Drag, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if cursor.is_over(bounds) { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colours_round_trip() {
        assert_eq!(parse_hex("#48A495"), Some([0x48, 0xa4, 0x95]));
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("48A495"), None);
        for rgb in [[0x48, 0xa4, 0x95], [255, 255, 255], [0, 0, 0], [255, 0, 0], [12, 200, 7]] {
            assert_eq!(hsv_to_rgb(rgb_to_hsv(rgb, 0.0)), rgb);
        }
        assert_eq!(hex([255, 136, 0]), "#ff8800");
        // greys keep the hue the picker was on
        assert_eq!(rgb_to_hsv([0, 0, 0], 120.0)[0], 120.0);
    }

    #[test]
    fn tokens_are_url_encoded() {
        assert_eq!(encode_uri_component("a b/c?d=é"), "a%20b%2Fc%3Fd%3D%C3%A9");
    }
}
