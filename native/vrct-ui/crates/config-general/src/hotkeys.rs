//! Hotkeys tab (hotkeys/Hotkeys.jsx, hotkeys_entry/HotkeysEntry.jsx, useHotkeys.js setHotkeys).
//!
//! Only records and saves: `/set/data/hotkeys` with the whole object (store key `"hotkeys"`),
//! `{"toggle_vrct_visibility" | "toggle_translation" | "toggle_transcription_send" |
//! "toggle_transcription_receive": ["Ctrl", "Shift", "A"] | null}`. Modifiers come first in the order
//! Ctrl, Shift, Alt, Super; the last item is the key as a browser names it (`KeyboardEvent.key`:
//! letters upper case, "F1", "ArrowUp", "Enter"; "Space" for the space bar). The shell registers them.
use crate::{ConfigGeneral, Message};
use std::collections::HashSet;
use vrct_ui_core::iced::keyboard::{self, key::Named, Key, Modifiers};
use vrct_ui_core::iced::widget::{button, column, row, space};
use vrct_ui_core::iced::{Alignment, Border, Length};
use vrct_ui_core::theme::*;
use vrct_ui_core::widget::{icon, label_block, setting_row, spinner, text};
use vrct_ui_core::serde_json::Map;
use vrct_ui_core::{icons, Element, Env, Notice, Value};

const IDS: [&str; 4] = ["toggle_vrct_visibility", "toggle_translation", "toggle_transcription_send", "toggle_transcription_receive"];
const MODIFIERS: [&str; 4] = ["Ctrl", "Shift", "Alt", "Super"];

/// The Tauri command global_shortcuts_available: global hotkeys only fire in an X11 session.
fn available() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_none() && std::env::var_os("DISPLAY").is_some()
}

/// A key as HotkeysEntry stores it (processKey) and whether it is a modifier.
fn key_name(key: &Key) -> Option<(String, bool)> {
    Some(match key {
        Key::Named(Named::Control) => ("Ctrl".into(), true),
        Key::Named(Named::Shift) => ("Shift".into(), true),
        Key::Named(Named::Alt) => ("Alt".into(), true),
        Key::Named(Named::Super | Named::Meta) => ("Super".into(), true),
        Key::Named(Named::Space) => ("Space".into(), false),
        Key::Named(named) => (format!("{named:?}"), false),
        Key::Character(c) => (c.to_uppercase(), false),
        Key::Unidentified => return None,
    })
}

/// The entry being recorded (HotkeysEntry's focus, pressed keys and display).
#[derive(Default)]
pub(crate) struct Recorder {
    pub id: Option<&'static str>,
    /// What the entry shows while recording; None: the saved combination.
    display: Option<String>,
    keys: Vec<String>,
    pressed: HashSet<String>,
    modifier_only: bool,
}

impl Recorder {
    pub fn start(&mut self, id: &'static str) {
        *self = Self { id: Some(id), display: Some(String::new()), ..Self::default() };
    }

    pub fn stop(&mut self) {
        *self = Self::default();
    }

    fn press(&mut self, name: String, modifier: bool, modifiers: Modifiers) {
        let held = [modifiers.control(), modifiers.shift(), modifiers.alt(), modifiers.logo()];
        let mut keys: Vec<String> = MODIFIERS.iter().zip(held).filter(|(m, on)| *on || **m == name).map(|(m, _)| m.to_string()).collect();
        if !modifier {
            keys.push(name.clone());
        }
        self.pressed.insert(name);
        self.display = Some(keys.join(" + "));
        self.modifier_only = modifier;
        self.keys = keys;
    }

    /// Some(keys) when the last key is let go after a combination with a non-modifier key.
    fn release(&mut self, name: &str) -> Option<Vec<String>> {
        self.pressed.remove(name);
        if self.modifier_only {
            self.display = Some(String::new());
        }
        if !self.pressed.is_empty() {
            return None;
        }
        if self.keys.iter().any(|k| !MODIFIERS.contains(&k.as_str())) {
            return Some(std::mem::take(&mut self.keys));
        }
        self.display = None;
        None
    }
}

/// parseHotkey: the shortcut a combination registers as (two entries clash when these are equal).
fn shortcut(keys: &Value) -> Option<String> {
    let keys = keys.as_array()?;
    let names: Vec<&str> = keys.iter().filter_map(Value::as_str).map(|k| if k == "Ctrl" { "Control" } else if k == "Meta" { "Super" } else { k }).collect();
    (!names.is_empty()).then(|| names.join("+"))
}

fn action_label(env: &Env, id: &str) -> String {
    let base = format!("config_page.hotkeys.{id}.label");
    match id.strip_prefix("toggle_") {
        Some(name @ ("translation" | "transcription_send" | "transcription_receive")) => env.t_with(&base, &[(name, &env.t(&format!("main_page.{name}")))]),
        _ => env.t(&base),
    }
}

/// setHotkeys: refuses a combination another action has; else stores and sends the whole object.
/// shortcut: React also test-registers the combination to catch one taken by another program; that needs the shell's registrar
pub(crate) fn save(env: &mut Env, id: &'static str, keys: Option<Vec<String>>) {
    let mut all: Map<String, Value> = IDS.iter().map(|k| (k.to_string(), Value::Null)).collect();
    if let Some(saved) = env.store.get("hotkeys").as_object() {
        all.extend(saved.clone());
    }
    let value = keys.map_or(Value::Null, Value::from);
    if let Some(target) = shortcut(&value) {
        if all.iter().any(|(other, keys)| other != id && shortcut(keys).as_ref() == Some(&target)) {
            let hotkey = value.as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(" + ");
            let text = env.t_with("config_page.hotkeys.error_in_use", &[("action_name", &action_label(env, id)), ("hotkey", &hotkey)]);
            env.notify(Notice::error(text));
            return;
        }
    }
    all.insert(id.to_string(), value);
    let all = Value::Object(all);
    env.store.set("hotkeys", all.clone());
    env.save("/set/data/hotkeys", Some(all));
}

impl ConfigGeneral {
    pub(crate) fn hotkey_event(&mut self, event: keyboard::Event, env: &mut Env) {
        let Some(id) = self.hotkey.id else { return };
        match event {
            keyboard::Event::KeyPressed { key, modifiers, repeat: false, .. } => {
                if let Some((name, modifier)) = key_name(&key) {
                    self.hotkey.press(name, modifier, modifiers);
                }
            }
            keyboard::Event::KeyReleased { key, .. } => {
                let Some((name, _)) = key_name(&key) else { return };
                if let Some(keys) = self.hotkey.release(&name) {
                    self.hotkey.stop();
                    save(env, id, Some(keys));
                }
            }
            _ => {}
        }
    }

    pub(crate) fn hotkeys<'a>(&'a self, env: &'a Env) -> Element<'a, Message> {
        // shortcut: React's weight 300 is left out; cosmic-text falls back to a serif face for a missing light weight
        let notice = |s: String| text(s).size(12).color(DARK_500);
        if !available() {
            // the React text has no locale key either
            return notice("Global hotkeys are not available in a Wayland session. Log in to an X11 session to use them.".into()).into();
        }
        let rows = IDS.map(|id| setting_row(env, id, label_block(action_label(env, id), None), self.hotkey_entry(env, id)));
        column![notice(env.t("config_page.hotkeys.disabled_notice"))].extend(rows).spacing(0).into()
    }

    /// HotkeysEntry: click to record, a delete button beside it.
    fn hotkey_entry<'a>(&'a self, env: &'a Env, id: &'static str) -> Element<'a, Message> {
        let pending = env.store.is_pending("hotkeys");
        let recording = self.hotkey.id == Some(id);
        let saved = env.store.get("hotkeys").get(id).cloned().unwrap_or(Value::Null);
        let saved = match &saved {
            Value::Array(keys) => keys.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" + "),
            Value::String(s) => s.clone(),
            _ => String::new(),
        };
        let shown = if recording { self.hotkey.display.clone().unwrap_or(saved) } else { saved };
        let label = if recording && shown.is_empty() {
            text(env.t("config_page.hotkeys.input_placeholder")).color(DARK_600)
        } else {
            text(shown).color(if pending { DARK_500 } else { TEXT })
        };
        let field = button(label)
            .width(200)
            .padding(6)
            .on_press_maybe((!pending).then_some(Message::Record(id)))
            .style(move |_, _| button::Style {
                background: Some(DARK_875.into()),
                text_color: TEXT,
                border: Border { radius: 4.0.into(), width: 1.0, color: if recording { PRIMARY_400 } else { DARK_750 } },
                ..button::Style::default()
            });
        let delete = button(icon(icons::cancel(), 22.0, if pending { DARK_600 } else { ERROR }))
            .padding(4)
            .on_press_maybe((!pending).then_some(Message::DeleteHotkey(id)))
            .style(|_, status| button::Style {
                background: match status {
                    button::Status::Hovered => Some(DARK_850.into()),
                    button::Status::Pressed => Some(DARK_900.into()),
                    _ => None,
                },
                border: Border { radius: 2.0.into(), ..Border::default() },
                ..button::Style::default()
            });
        let slot: Element<'a, Message> = if pending { spinner(20.0) } else { space().width(Length::Fixed(20.0)).into() };
        row![slot, field, delete].spacing(10).align_y(Alignment::Center).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vrct_ui_core::json;

    fn press(r: &mut Recorder, key: Key, modifiers: Modifiers) {
        let (name, modifier) = key_name(&key).unwrap();
        r.press(name, modifier, modifiers);
    }

    #[test]
    fn a_combination_is_kept_when_the_last_key_is_let_go() {
        let mut r = Recorder::default();
        r.start("toggle_translation");
        press(&mut r, Key::Named(Named::Control), Modifiers::empty());
        assert_eq!(r.display.as_deref(), Some("Ctrl"));
        press(&mut r, Key::Character("t".into()), Modifiers::CTRL | Modifiers::SHIFT);
        assert_eq!(r.display.as_deref(), Some("Ctrl + Shift + T"));
        assert_eq!(r.release("Ctrl"), None);
        assert_eq!(r.release("T"), Some(vec!["Ctrl".to_string(), "Shift".into(), "T".into()]));
        // modifiers alone are not a hotkey: the saved one shows again
        r.start("toggle_translation");
        press(&mut r, Key::Named(Named::Alt), Modifiers::ALT);
        assert_eq!(r.release("Alt"), None);
        assert_eq!(r.display, None);
        assert_eq!(key_name(&Key::Named(Named::F5)), Some(("F5".into(), false)));
    }

    #[test]
    fn clashing_hotkeys_are_refused() {
        let mut env = Env::new(None);
        save(&mut env, "toggle_translation", Some(vec!["Ctrl".into(), "T".into()]));
        assert_eq!(env.unsent[0].1.as_ref().unwrap(), &json!({
            "toggle_vrct_visibility": null, "toggle_translation": ["Ctrl", "T"],
            "toggle_transcription_send": null, "toggle_transcription_receive": null
        }));
        save(&mut env, "toggle_transcription_send", Some(vec!["Ctrl".into(), "T".into()]));
        assert_eq!(env.unsent.len(), 1);
        assert!(env.take_notices().iter().any(|n| n.message.contains("Ctrl + T")));
        save(&mut env, "toggle_translation", None);
        assert_eq!(env.unsent[1].1.as_ref().unwrap()["toggle_translation"], Value::Null);
    }
}
