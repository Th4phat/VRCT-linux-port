//! Global hotkeys on X11 (GlobalHotKeyController.jsx, useHotkeys.js registerShortcuts and the Tauri
//! global-shortcut plugin): the combinations in the store key "hotkeys" are grabbed on the root
//! window while the main page can be used; a thread waits on the X connection for their presses.
//!
//! The value is `{action: ["Ctrl", "Shift", "V"] | null}` as HotkeysEntry.jsx records it: modifiers
//! Ctrl / Shift / Alt / Super, then a KeyboardEvent.key (letters upper case). "Ctrl+Shift+V" strings,
//! which the backend also keeps, are read too.
use iced::futures::channel::mpsc;
use serde_json::Value;
use std::sync::Arc;
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{ConnectionExt as _, GrabMode, Keycode, ModMask, Window};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

/// The actions, in the Hotkeys tab's order.
pub const ACTIONS: [&str; 4] = ["toggle_vrct_visibility", "toggle_translation", "toggle_transcription_send", "toggle_transcription_receive"];

/// A grabbed key went down: (keycode, modifier state).
pub type Pressed = (Keycode, u16);

const SHIFT: u16 = 1;
const LOCK: u16 = 2;
const CONTROL: u16 = 4;
const ALT: u16 = 8; // Mod1
const NUM_LOCK: u16 = 16; // Mod2
const SUPER: u16 = 64; // Mod4
/// Caps Lock and Num Lock must not stop a hotkey, so each combination is grabbed with them too.
const LOCKS: [u16; 4] = [0, LOCK, NUM_LOCK, LOCK | NUM_LOCK];

/// src-tauri global_shortcuts_available: a root-window grab sees keys only on X11 (on Xwayland only
/// while an X11 window has focus), so hotkeys are offered only there.
pub fn available() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_none() && std::env::var_os("DISPLAY").is_some()
}

pub struct Hotkeys {
    connection: Arc<RustConnection>,
    root: Window,
    /// The store value that is grabbed (None: nothing is).
    applied: Option<Value>,
    grabbed: Vec<(Keycode, u16, &'static str)>,
}

impl Hotkeys {
    /// Connects to `$DISPLAY` (X11 only) and starts the thread that waits for presses: it blocks on
    /// the socket, so an idle UI never wakes up for it.
    pub fn connect() -> Option<(Self, mpsc::UnboundedReceiver<Pressed>)> {
        if !available() {
            return None;
        }
        let (connection, screen) = x11rb::connect(None).ok()?;
        let connection = Arc::new(connection);
        let root = connection.setup().roots.get(screen)?.root;
        let (sender, receiver) = mpsc::unbounded();
        let reader = connection.clone();
        std::thread::Builder::new()
            .name("hotkeys".into())
            .spawn(move || {
                // auto-repeat sends a release and a press with the same time: one press per hold,
                // as the plugin does with detectable auto-repeat
                let mut released = None;
                while let Ok(event) = reader.wait_for_event() {
                    match event {
                        Event::KeyPress(e) if released != Some((e.detail, e.time)) => {
                            if sender.unbounded_send((e.detail, u16::from(e.state))).is_err() {
                                return;
                            }
                        }
                        Event::KeyRelease(e) => released = Some((e.detail, e.time)),
                        _ => {}
                    }
                }
            })
            .ok()?;
        Some((Self { connection, root, applied: None, grabbed: Vec::new() }, receiver))
    }

    /// Grabs the combinations of `wanted` (the store's "hotkeys"; None: none) instead of the ones
    /// grabbed before. Returns the (action, "Ctrl + Shift + V") another client already holds.
    pub fn sync(&mut self, wanted: Option<&Value>) -> Vec<(&'static str, String)> {
        if wanted == self.applied.as_ref() {
            return Vec::new();
        }
        self.applied = wanted.cloned();
        for (keycode, _, _) in std::mem::take(&mut self.grabbed) {
            let _ = self.connection.ungrab_key(keycode, self.root, ModMask::ANY);
        }
        let mut failed = Vec::new();
        let Some(wanted) = wanted else {
            let _ = self.connection.flush();
            return failed;
        };
        let mapping = self.keyboard_mapping();
        for action in ACTIONS {
            let Some(value) = wanted.get(action).filter(|v| !keys(v).is_empty()) else { continue };
            // like the plugin's register(): a key it cannot read or find fails as one in use does
            let key = parse(value).and_then(|(modifiers, keysym)| {
                let (min, per, syms) = mapping.as_ref()?;
                Some((keycode(*min, *per, syms, keysym)?, modifiers))
            });
            match key {
                Some((keycode, modifiers)) if self.grab(keycode, modifiers) => self.grabbed.push((keycode, modifiers, action)),
                _ => failed.push((action, display(value))),
            }
        }
        let _ = self.connection.flush();
        failed
    }

    /// Grabs `keycode` + `modifiers` with every lock state; false (and nothing grabbed) when another
    /// client holds it.
    fn grab(&self, keycode: Keycode, modifiers: u16) -> bool {
        let grabbed = LOCKS.into_iter().all(|lock| {
            self.connection
                .grab_key(false, self.root, ModMask::from(modifiers | lock), keycode, GrabMode::ASYNC, GrabMode::ASYNC)
                .is_ok_and(|cookie| cookie.check().is_ok())
        });
        if !grabbed {
            for lock in LOCKS {
                let _ = self.connection.ungrab_key(keycode, self.root, ModMask::from(modifiers | lock));
            }
        }
        grabbed
    }

    /// (first keycode, keysyms per keycode, keysyms) of the current keyboard layout.
    fn keyboard_mapping(&self) -> Option<(Keycode, usize, Vec<u32>)> {
        let setup = self.connection.setup();
        let (min, max) = (setup.min_keycode, setup.max_keycode);
        let reply = self.connection.get_keyboard_mapping(min, max - min + 1).ok()?.reply().ok()?;
        Some((min, usize::from(reply.keysyms_per_keycode), reply.keysyms))
    }

    /// The action a press is for.
    pub fn action(&self, (keycode, state): Pressed) -> Option<&'static str> {
        let modifiers = state & (SHIFT | CONTROL | ALT | SUPER);
        self.grabbed.iter().find(|(k, m, _)| *k == keycode && *m == modifiers).map(|(_, _, action)| *action)
    }
}

/// The keycode whose keysyms include `keysym` (any shift level: "!" is Shift + the 1 key).
// shortcut: the layout is read when the hotkeys are grabbed; a layout switch afterwards is not followed (MappingNotify)
fn keycode(min: Keycode, per: usize, keysyms: &[u32], keysym: u32) -> Option<Keycode> {
    let index = keysyms.chunks(per.max(1)).position(|syms| syms.contains(&keysym))?;
    Keycode::try_from(usize::from(min) + index).ok()
}

/// The keys as the React UI shows them: "Ctrl + Shift + V".
pub fn display(value: &Value) -> String {
    keys(value).join(" + ")
}

fn keys(value: &Value) -> Vec<String> {
    match value {
        Value::Array(keys) => keys.iter().filter_map(Value::as_str).map(String::from).collect(),
        // "Ctrl++" is Ctrl and the plus key
        Value::String(s) if s.is_empty() => Vec::new(),
        Value::String(s) => match s.strip_suffix("++") {
            Some(rest) => rest.split('+').map(String::from).chain(["+".to_string()]).collect(),
            None => s.split('+').map(String::from).collect(),
        },
        _ => Vec::new(),
    }
}

/// (modifier mask, keysym) of a stored hotkey; None without exactly one non-modifier key.
pub fn parse(value: &Value) -> Option<(u16, u32)> {
    let mut modifiers = 0;
    let mut key = None;
    for name in keys(value) {
        match name.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => modifiers |= CONTROL,
            "shift" => modifiers |= SHIFT,
            "alt" | "option" => modifiers |= ALT,
            "super" | "meta" | "command" | "cmd" => modifiers |= SUPER,
            _ if key.is_none() => key = Some(keysym(&name)?),
            _ => return None,
        }
    }
    Some((modifiers, key?))
}

/// The X keysym of a KeyboardEvent.key (or a code / Tauri name such as "KeyV", "Digit1", "Space").
fn keysym(name: &str) -> Option<u32> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        // printable ASCII keysyms are the character; keyboard maps list letters in lower case
        return (c.is_ascii_graphic() || c == ' ').then(|| u32::from(c.to_ascii_lowercase()));
    }
    let upper = name.to_ascii_uppercase();
    let number = |prefix: &str| upper.strip_prefix(prefix).and_then(|n| n.parse::<u32>().ok());
    if let Some(n) = number("F").filter(|n| (1..=35).contains(n)) {
        return Some(0xffbe + n - 1);
    }
    if let Some(n) = number("NUMPAD").filter(|n| *n <= 9) {
        return Some(0xffb0 + n);
    }
    if let Some(rest) = upper.strip_prefix("KEY").or_else(|| upper.strip_prefix("DIGIT")).filter(|r| r.len() == 1) {
        return keysym(rest);
    }
    Some(match upper.as_str() {
        "SPACE" => 0x20,
        "ENTER" | "RETURN" => 0xff0d,
        "TAB" => 0xff09,
        "ESCAPE" | "ESC" => 0xff1b,
        "BACKSPACE" => 0xff08,
        "DELETE" => 0xffff,
        "INSERT" => 0xff63,
        "HOME" => 0xff50,
        "END" => 0xff57,
        "PAGEUP" => 0xff55,
        "PAGEDOWN" => 0xff56,
        "ARROWLEFT" | "LEFT" => 0xff51,
        "ARROWUP" | "UP" => 0xff52,
        "ARROWRIGHT" | "RIGHT" => 0xff53,
        "ARROWDOWN" | "DOWN" => 0xff54,
        "PRINTSCREEN" => 0xff61,
        "PAUSE" => 0xff13,
        "SCROLLLOCK" => 0xff14,
        "NUMLOCK" => 0xff7f,
        "CAPSLOCK" => 0xffe5,
        "CONTEXTMENU" => 0xff67,
        "MINUS" => 0x2d,
        "EQUAL" => 0x3d,
        "BRACKETLEFT" => 0x5b,
        "BRACKETRIGHT" => 0x5d,
        "BACKSLASH" => 0x5c,
        "SEMICOLON" => 0x3b,
        "QUOTE" => 0x27,
        "COMMA" => 0x2c,
        "PERIOD" => 0x2e,
        "SLASH" => 0x2f,
        "BACKQUOTE" => 0x60,
        "NUMPADADD" => 0xffab,
        "NUMPADSUBTRACT" => 0xffad,
        "NUMPADMULTIPLY" => 0xffaa,
        "NUMPADDIVIDE" => 0xffaf,
        "NUMPADDECIMAL" => 0xffae,
        "NUMPADENTER" => 0xff8d,
        "AUDIOVOLUMEDOWN" => 0x1008ff11,
        "AUDIOVOLUMEMUTE" => 0x1008ff12,
        "AUDIOVOLUMEUP" => 0x1008ff13,
        "MEDIAPLAYPAUSE" => 0x1008ff14,
        "MEDIASTOP" => 0x1008ff15,
        "MEDIATRACKPREVIOUS" => 0x1008ff16,
        "MEDIATRACKNEXT" => 0x1008ff17,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stored_hotkeys_parse_to_a_grab() {
        assert_eq!(parse(&json!(["Ctrl", "Shift", "V"])), Some((CONTROL | SHIFT, 'v' as u32)));
        assert_eq!(parse(&json!("Ctrl+Shift+V")), Some((CONTROL | SHIFT, 'v' as u32)));
        assert_eq!(parse(&json!(["Alt", "F5"])), Some((ALT, 0xffc2)));
        assert_eq!(parse(&json!(["Super", "ArrowUp"])), Some((SUPER, 0xff52)));
        assert_eq!(parse(&json!(["Ctrl", " "])), Some((CONTROL, 0x20)));
        assert_eq!(parse(&json!(["Shift", "!"])), Some((SHIFT, '!' as u32)));
        assert_eq!(parse(&json!(["Control", "KeyT"])), Some((CONTROL, 't' as u32)));
        assert_eq!(parse(&json!("Ctrl++")), Some((CONTROL, '+' as u32)));
        // modifiers only, two keys, an unknown key, nothing: no grab
        assert_eq!(parse(&json!(["Ctrl", "Shift"])), None);
        assert_eq!(parse(&json!(["Ctrl", "A", "B"])), None);
        assert_eq!(parse(&json!(["Ctrl", "Hyper"])), None);
        assert_eq!(parse(&json!([])), None);
        assert!(keys(&json!("")).is_empty() && keys(&json!([])).is_empty() && keys(&json!(null)).is_empty());
        assert_eq!(display(&json!(["Ctrl", "Shift", "V"])), "Ctrl + Shift + V");
    }

    #[test]
    fn keysyms_find_their_keycode_at_any_level() {
        // keycodes 10, 11, 12: "1 !", "a A", "F1"
        let syms = [0x31, 0x21, 0x61, 0x41, 0xffbe, 0];
        assert_eq!(keycode(10, 2, &syms, 0x21), Some(10));
        assert_eq!(keycode(10, 2, &syms, 0x61), Some(11));
        assert_eq!(keycode(10, 2, &syms, 0xffbe), Some(12));
        assert_eq!(keycode(10, 2, &syms, 0x62), None);
    }
}
