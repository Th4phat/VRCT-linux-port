//! The overlay where SteamVR overlays are not supported (every platform but Windows): the public
//! API of overlay.rs, never connected. start() starts nothing, the updates are dropped and
//! `shared()` stays what new() made (SteamVR not connected), so the app runs without VR.
//! The types are overlay.rs's; keep them the same when that file changes.
use crate::image::Image;
use crate::layout::{self, Layout, Region, Tooltip};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The lasers' tilt up from the controllers' tips by default (degrees)
pub const LASER_PITCH_UP_DEG: f64 = 12.0;

/// A size's settings (OVERLAY_SMALL_LOG_SETTINGS and the like)
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// x, y, z, x rotation, y rotation, z rotation
    pub position: [f64; 6],
    pub tracker: String,
    pub opacity: f64,
    /// the width in metres
    pub ui_scaling: f64,
    pub display_duration: f64,
    /// 0: never fades
    pub fadeout_duration: f64,
    /// the log window's size (logical px; "width" / "height" of OVERLAY_VR_PANEL_SETTINGS)
    pub panel_size: Option<(u32, u32)>,
    /// a locked log window cannot be grabbed (the logs' "locked")
    pub locked: bool,
}

/// The launcher's intro (never plays here)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Intro {
    Idle,
    Pending,
    Playing,
}

impl Intro {
    pub fn name(self) -> &'static str {
        match self {
            Intro::Idle => "idle",
            Intro::Pending => "pending",
            Intro::Playing => "playing",
        }
    }
}

/// What the overlay tells the app (never sent here)
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Layout { layout: Layout, tooltip_epoch: u64 },
    Pointer(Option<(i32, i32)>, Option<(i32, i32)>),
    Position { size: String, settings: Settings, form: Option<String> },
    PanelOutOfView(bool),
    LauncherIntro(Intro),
    Shortcut,
    SteamVr(bool),
}

/// What callers can read at any time
#[derive(Clone, Debug)]
pub struct Shared {
    pub settings: Vec<(String, Settings)>,
    /// connected to SteamVR with the overlays made: never here
    pub initialized: bool,
    pub intro: Intro,
    pub layout: Layout,
    pub tooltip_epoch: u64,
    pub panel_form: String,
    pub layout_rendered: (u32, u32),
    pub trigger_level: Option<(Instant, u8)>,
}

/// The log window's form that is not a subtitle
pub const PANEL_FORM_HISTORY: &str = "history";

pub struct Overlay {
    shared: Arc<Mutex<Shared>>,
}

/// Overlay::keyboard_trigger_level
#[derive(Clone)]
pub struct TriggerLevel(Arc<Mutex<Shared>>);

impl TriggerLevel {
    /// The deeper of the two triggers now (percent): never read here
    pub fn get(&self) -> Option<u8> {
        self.0.lock().unwrap().trigger_level.filter(|(at, _)| at.elapsed() < Duration::from_secs(1)).map(|(_, level)| level)
    }
}

pub type Log = Arc<dyn Fn(String) + Send + Sync>;
pub type Events = Arc<dyn Fn(Event) + Send + Sync>;

impl Overlay {
    /// The sizes' settings and the VR view's first layout, as overlay.rs's worker makes them
    pub fn new(sizes: Vec<(String, Settings)>, _log: Log, _events: Events) -> Self {
        let panel = sizes.iter().find(|(name, _)| Region::from_name(name) == Some(Region::Panel)).and_then(|(_, s)| s.panel_size)
            .unwrap_or(layout::PANEL_DEFAULT_SIZE);
        let (w, h) = layout::clamp_panel_size(panel.0 as f64, panel.1 as f64, layout::SUBTITLE_MIN_HEIGHT);
        let shared = Shared {
            settings: sizes, initialized: false, intro: Intro::Idle, layout: Layout::new(w, h),
            // shortcut: a fixed epoch (no VR view here to tell tooltips apart), random as overlay.rs once a VR UI runs here
            tooltip_epoch: 1,
            panel_form: PANEL_FORM_HISTORY.into(), layout_rendered: layout::PANEL_DEFAULT_SIZE, trigger_level: None,
        };
        Self { shared: Arc::new(Mutex::new(shared)) }
    }

    pub fn start(&mut self) {}
    pub fn stop(&mut self) {}

    pub fn shared(&self) -> Shared {
        self.shared.lock().unwrap().clone()
    }

    pub fn update_image(&self, _size: &str, _image: Image) {}
    pub fn clear_image(&self, _size: &str) {}
    pub fn update_opacity(&self, _size: &str, _opacity: f64, _with_fade: bool) {}
    pub fn update_ui_scaling(&self, _size: &str, _ui_scaling: f64) {}
    pub fn update_position(&self, _size: &str, _position: [f64; 6], _tracker: &str) {}
    pub fn update_display_duration(&self, _size: &str, _seconds: f64) {}
    pub fn update_fadeout_duration(&self, _size: &str, _seconds: f64) {}
    pub fn update_locked(&self, _size: &str, _locked: bool) {}
    pub fn set_vr_windows(&self, _log: bool, _popup: bool, _keyboard: bool) {}
    pub fn set_vr_panel_enabled(&self, _enabled: bool) {}
    pub fn set_panel_locked(&self, _locked: bool) {}
    pub fn set_keyboard_locked(&self, _locked: bool) {}
    pub fn set_launcher_auto_hide(&self, _enabled: bool) {}
    pub fn set_laser_pitch(&self, _degrees: f64) {}
    pub fn set_shortcut(&self, _shortcut: crate::shortcut::Shortcut) {}
    pub fn set_keyboard_trigger_depth(&self, _percent: Option<u8>) {}

    pub fn keyboard_trigger_level(&self) -> TriggerLevel {
        TriggerLevel(self.shared.clone())
    }

    pub fn set_launcher_defaults(&self, _settings: Settings) {}
    pub fn reset_launcher(&self, _keep_hand: bool) {}
    pub fn request_anchor(&self, _anchor: &str) {}
    pub fn recall_panel(&self) {}
    pub fn recall_keyboard(&self) {}
    pub fn set_tooltip(&self, _tooltip: Tooltip) {}
    pub fn set_layout_rendered(&self, _panel_size: (u32, u32)) {}
    pub fn set_panel_form(&self, _form: &str, _settings: Settings, _locked: bool, _first_use: bool) {}
    pub fn reveal_panel(&self) {}
}
