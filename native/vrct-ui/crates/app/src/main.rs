//! VRCT's iced UI: the window and everything around the pages (App.jsx and its controllers).
//! The pages live in their own crates; see vrct-ui-core's docs for the contract.
mod hotkeys;
mod search;
mod view;

use iced::{keyboard, window, Point, Size, Subscription, Task};
use std::time::{Duration, Instant};
use vrct_ui_config_general::ConfigGeneral;
use vrct_ui_config_info::ConfigInfo;
use vrct_ui_config_models::ConfigModels;
use vrct_ui_core::bridge::{self, Sidecar};
use vrct_ui_core::{json, theme, Env, Notice, Page, Response, State};
use vrct_ui_main_page::MainPage;

/// The main functions the config page turns off while it is open (ConfigPageCloseTriggerController.jsx).
const MAIN_FUNCTIONS: [&str; 3] = ["translation", "transcription_send", "transcription_receive"];
/// How long the shell waits for `/run/shutdown` before it closes (useWindow.js asyncCloseApp).
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);
/// The main page's message box (main-page's INPUT_ID): the visibility hotkey focuses it.
const CHAT_BOX_ID: &str = "main_message_input";

fn main() -> iced::Result {
    startup_log("VRCT startup began");
    let result = iced::application(App::boot, App::update, App::view)
        .title("VRCT")
        .subscription(App::subscription)
        .theme(|_: &App| theme::iced_theme())
        .scale_factor(App::scale)
        .window(window::Settings {
            // the splash size; the saved geometry is restored once the backend is ready (tauri.conf.json)
            size: Size::new(450.0, 220.0),
            min_size: Some(Size::new(400.0, 200.0)),
            position: window::Position::Centered,
            decorations: false,
            // WM_CLASS / Wayland app_id, else empty: lets docks match VRCT.desktop (StartupWMClass=VRCT)
            platform_specific: window::settings::PlatformSpecific { application_id: "VRCT".into(), ..Default::default() },
            ..window::Settings::default()
        })
        .exit_on_close_request(false)
        .run();
    match &result {
        Ok(()) => startup_log("VRCT event loop ended"),
        Err(error) => startup_log(&format!("VRCT startup failed: {error}")),
    }
    result
}

#[derive(Debug, Clone)]
pub enum Message {
    Backend(bridge::Event),
    Main(vrct_ui_main_page::Message),
    General(vrct_ui_config_general::Message),
    Models(vrct_ui_config_models::Message),
    Info(vrct_ui_config_info::Message),
    Window(window::Id, window::Event),
    SystemScale(f32),
    RawId(u64),
    Monitor(Option<Size>),
    /// The window's outer position when a geometry save is due (None: minimized or unknown).
    SaveGeometry(Option<Point>),
    Key(keyboard::Event),
    /// A global hotkey went down (hotkeys.rs).
    Hotkey(hotkeys::Pressed),
    Tick,
    // title bar and window edges
    Drag,
    Minimize,
    ToggleMaximize,
    Close,
    Resize(window::Direction),
    // config page frame
    Tab(&'static str),
    GoBack,
    SidebarHover(bool),
    CopyVersion,
    Query(String),
    Pick(usize),
    Scrolled(Option<f32>),
    // splash, snackbar, modal
    OpenUrl(String),
    CloseNotice(u64),
    CloseModal,
}

pub struct Toast {
    pub id: u64,
    pub notice: Notice,
    until: Option<Instant>,
}

#[derive(Default)]
pub struct Search {
    pub query: String,
    pub selected: usize,
    index: Vec<search::Entry>,
    index_language: &'static str,
    /// (hit, attempts, the attempt that first found its row): a picked hit whose row is being looked for.
    scroll: Option<(search::Entry, u32, Option<u32>)>,
}

impl Search {
    pub fn results(&self) -> Vec<&search::Entry> {
        search::find(&self.index, &self.query)
    }
}

/// The window's place in physical pixels, as `/set/data/main_window_geometry` stores it.
#[derive(Default)]
struct Geometry {
    window: Option<window::Id>,
    system_scale: f32,
    size: Size,
    position: Point,
    restored: bool,
    save_at: Option<Instant>,
}

pub struct App {
    pub env: Env,
    sidecar: Option<Sidecar>,
    pub main: MainPage,
    pub general: ConfigGeneral,
    pub models: ConfigModels,
    pub info: ConfigInfo,
    pub toasts: Vec<Toast>,
    next_toast: u64,
    pub search: Search,
    pub sidebar_hovered: bool,
    pub copied_until: Option<Instant>,
    /// When to hand freed memory back to the system (a moment after the config page closed).
    trim_at: Option<Instant>,
    highlight_until: Option<Instant>,
    geometry: Geometry,
    raw_window: Option<u64>,
    opacity: Option<f64>,
    /// translation / transcription_send / transcription_receive before the config page opened
    memory: [bool; 3],
    close_at: Option<Instant>,
    /// None off X11 (no global hotkeys there) or when the X server could not be reached.
    hotkeys: Option<hotkeys::Hotkeys>,
}

impl App {
    fn boot() -> (Self, Task<Message>) {
        let mut env = Env::new(None);
        let path = bridge::sidecar_path();
        let (sidecar, task) = match Sidecar::spawn(path.clone()) {
            Ok((sidecar, events)) => {
                env.set_writer(Some(sidecar.writer.clone()));
                (Some(sidecar), Task::run(events, Message::Backend))
            }
            Err(error) => {
                env.notify(Notice::error(format!("Could not start the backend ({}): {error}", path.display())).sticky());
                (None, Task::none())
            }
        };
        let (hotkeys, hotkey_presses) = match hotkeys::Hotkeys::connect() {
            Some((hotkeys, presses)) => (Some(hotkeys), Task::run(presses, Message::Hotkey)),
            None => (None, Task::none()),
        };
        let mut app = Self {
            env,
            sidecar,
            main: MainPage::default(),
            general: ConfigGeneral::default(),
            models: ConfigModels::default(),
            info: ConfigInfo::default(),
            toasts: Vec::new(),
            next_toast: 0,
            search: Search::default(),
            sidebar_hovered: false,
            copied_until: None,
            trim_at: None,
            highlight_until: None,
            geometry: Geometry { system_scale: 1.0, ..Geometry::default() },
            raw_window: None,
            opacity: None,
            memory: [false; 3],
            close_at: None,
            hotkeys,
        };
        app.drain_notices();
        (app, Task::batch([task, hotkey_presses]))
    }

    /// UI scaling (Appearance tab, percent) as the iced scale factor (UiSizeController.jsx scales the root rem).
    fn scale(&self) -> f32 {
        let scaling = self.env.store.f64("ui_scaling");
        if scaling > 0.0 { scaling as f32 / 100.0 } else { 1.0 }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        let before = (self.env.ui.config_open, self.env.ui.config_tab, self.env.ui.modal);
        let mut tasks = vec![self.handle(message)];
        // config-info decodes its pictures for the window's pixels
        let scale = self.geometry.system_scale * self.scale();
        self.info.scale = scale;
        self.info.window = self.geometry.size * (1.0 / scale);
        let ui = &self.env.ui;
        if ui.config_open != before.0 {
            tasks.push(if ui.config_open { self.config_opened() } else { self.config_closed() });
        }
        let ui = &self.env.ui;
        if ui.config_open && (!before.0 || ui.config_tab != before.1) {
            // each tab starts at its top (the scrollable is shared and would keep the last tab's offset)
            tasks.push(iced::widget::operation::scroll_to(
                view::CONTENT_ID,
                iced::widget::scrollable::AbsoluteOffset { x: None, y: Some(0.0) },
            ));
            tasks.push(self.opened(self.env.ui.config_tab));
        }
        // here and not only on a resize: the UI size setting moves the break point too
        if self.geometry.size.width > 0.0 {
            self.env.ui.is_break_point = self.geometry.size.width <= theme::size::BREAK_POINT * self.scale();
        }
        if let Some(tab) = self.env.ui.modal.filter(|tab| before.2 != Some(*tab)) {
            tasks.push(self.opened(tab));
        }
        let ui = &self.env.ui;
        let info_shown = |open: bool, tab: &str, modal: Option<&str>| {
            (open && ConfigInfo::TABS.contains(&tab)) || modal.is_some_and(|m| ConfigInfo::TABS.contains(&m))
        };
        if info_shown(before.0, before.1, before.2) && !info_shown(ui.config_open, ui.config_tab, ui.modal) {
            self.info.hidden();
        }
        self.sync_hotkeys();
        self.drain_notices();
        Task::batch(tasks)
    }

    fn handle(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Backend(event) => return self.backend(event),
            Message::Main(m) => return self.main.update(m, &mut self.env).map(Message::Main),
            Message::General(m) => return self.general.update(m, &mut self.env).map(Message::General),
            Message::Models(m) => return self.models.update(m, &mut self.env).map(Message::Models),
            Message::Info(m) => return self.info.update(m, &mut self.env).map(Message::Info),
            Message::Window(id, event) => return self.window_event(id, event),
            Message::SystemScale(scale) => self.geometry.system_scale = scale,
            Message::RawId(raw) => {
                self.raw_window = Some(raw);
                self.apply_opacity();
            }
            Message::Monitor(monitor) => return self.restore_geometry(monitor),
            Message::SaveGeometry(position) => {
                if let Some(position) = position {
                    // GetPosition is logical in the system scale only (iced_winit)
                    self.geometry.position = Point::new(position.x * self.geometry.system_scale, position.y * self.geometry.system_scale);
                    self.save_geometry();
                }
            }
            Message::Key(keyboard::Event::KeyPressed { key, .. }) => return self.search_key(key),
            Message::Key(_) => {}
            Message::Hotkey(pressed) => return self.hotkey(pressed),
            Message::Tick => return self.tick(),
            Message::Drag => return self.on_window(window::drag),
            Message::Minimize => return self.on_window(|id| window::minimize(id, true)),
            Message::ToggleMaximize => return self.on_window(window::toggle_maximize),
            Message::Resize(direction) => return self.on_window(move |id| window::drag_resize(id, direction)),
            Message::Close => return self.close(),
            Message::Tab(tab) => self.env.ui.config_tab = tab,
            Message::GoBack => self.env.close_config(),
            Message::SidebarHover(hovered) => self.sidebar_hovered = hovered,
            Message::CopyVersion => {
                self.copied_until = Some(Instant::now() + Duration::from_secs(2));
                return iced::clipboard::write(view::version_text(&self.env));
            }
            Message::Query(query) => {
                self.search.query = query;
                self.search.selected = 0;
                if self.search.index_language != self.env.i18n.language() || self.search.index.is_empty() {
                    self.search.index = search::index(&self.env.i18n);
                    self.search.index_language = self.env.i18n.language();
                }
            }
            Message::Pick(i) => return self.pick(i),
            Message::Scrolled(offset) => {
                if let Some(y) = offset {
                    // kept for a few more ticks: a tab just opened still grows as its values arrive
                    if let Some((_, attempts, found)) = &mut self.search.scroll {
                        found.get_or_insert(*attempts);
                    }
                    return iced::widget::operation::scroll_to(
                        view::CONTENT_ID,
                        iced::widget::scrollable::AbsoluteOffset { x: None, y: Some(y) },
                    );
                }
            }
            Message::OpenUrl(url) => self.env.open_url(&url),
            Message::CloseNotice(id) => self.toasts.retain(|t| t.id != id),
            Message::CloseModal => self.env.close_modal(),
        }
        Task::none()
    }

    fn on_window(&self, f: impl FnOnce(window::Id) -> Task<Message>) -> Task<Message> {
        self.geometry.window.map_or_else(Task::none, f)
    }

    // ------------------------------------------------------------------------------- backend

    fn backend(&mut self, event: bridge::Event) -> Task<Message> {
        match event {
            bridge::Event::Response(response) => {
                let was_ready = self.env.ui.backend_ready;
                let parts = self.env.receive(response);
                let mut tasks: Vec<Task<Message>> = parts.iter().map(|r| self.on_response(r)).collect();
                if self.env.ui.backend_ready && !was_ready {
                    // Contents mounts: WindowGeometryController restores the window, fonts are listed
                    self.env.ui.font_families = theme::font_families();
                    tasks.push(self.on_window(|id| window::monitor_size(id).map(Message::Monitor)));
                    tasks.push(self.opened("main"));
                }
                self.apply_opacity();
                Task::batch(tasks)
            }
            // StartPythonController.jsx: stderr that is not a warning is an error the user sees
            bridge::Event::Stderr(line) => {
                self.env.notify(Notice::error(line).sticky().category("backend_stderr"));
                Task::none()
            }
            bridge::Event::Closed => {
                if self.close_at.is_some() {
                    return self.exit();
                }
                let status = self.sidecar.as_mut().and_then(Sidecar::exit_status);
                let detail = match status {
                    Some((Some(code), _)) => format!("exit code {code}"),
                    Some((_, Some(signal))) => format!("signal {signal}"),
                    _ => "closed its output".to_string(),
                };
                self.env.notify(Notice::error(format!("The backend stopped ({detail}). Please restart VRCT.")).sticky());
                Task::none()
            }
        }
    }

    fn on_response(&mut self, response: &Response) -> Task<Message> {
        Task::batch([
            self.main.on_response(response, &mut self.env).map(Message::Main),
            self.general.on_response(response, &mut self.env).map(Message::General),
            self.models.on_response(response, &mut self.env).map(Message::Models),
            self.info.on_response(response, &mut self.env).map(Message::Info),
        ])
    }

    /// Tells the crate owning `tab` that it is shown ("main": the main page).
    fn opened(&mut self, tab: &'static str) -> Task<Message> {
        let env = &mut self.env;
        if ConfigGeneral::TABS.contains(&tab) {
            self.general.opened(tab, env).map(Message::General)
        } else if ConfigModels::TABS.contains(&tab) {
            self.models.opened(tab, env).map(Message::Models)
        } else if ConfigInfo::TABS.contains(&tab) {
            self.info.opened(tab, env).map(Message::Info)
        } else {
            self.main.opened(tab, env).map(Message::Main)
        }
    }

    /// ConfigPageCloseTriggerController.jsx: remember the main functions and turn them off.
    fn config_opened(&mut self) -> Task<Message> {
        for (i, key) in MAIN_FUNCTIONS.into_iter().enumerate() {
            self.memory[i] = self.env.store.bool(key);
            if self.memory[i] {
                self.env.store.set_state(key, State::Pending);
                self.env.send(&format!("/set/disable/{key}"), None);
            }
        }
        Task::none()
    }

    /// ... and when it closes: stop the volume checks, turn the main functions back on.
    fn config_closed(&mut self) -> Task<Message> {
        self.trim_at = Some(Instant::now() + Duration::from_millis(500));
        for key in ["check_mic_threshold", "check_speaker_threshold"] {
            if self.env.store.bool(key) {
                self.env.send(&format!("/set/disable/{key}"), None);
            }
        }
        for (i, key) in MAIN_FUNCTIONS.into_iter().enumerate() {
            if std::mem::take(&mut self.memory[i]) {
                self.env.store.set_state(key, State::Pending);
                self.env.send(&format!("/set/enable/{key}"), None);
            }
        }
        self.search.query.clear();
        self.opened("main")
    }

    fn drain_notices(&mut self) {
        let now = Instant::now();
        for notice in self.env.take_notices() {
            // react-toastify toastId: one notice per category (or per text when there is none)
            let id = |n: &Notice| n.category.clone().unwrap_or_else(|| n.message.clone());
            self.toasts.retain(|t| id(&t.notice) != id(&notice));
            self.next_toast += 1;
            self.toasts.push(Toast { id: self.next_toast, until: notice.hide_after.map(|d| now + d), notice });
        }
    }

    // ------------------------------------------------------------------------------- window

    fn window_event(&mut self, id: window::Id, event: window::Event) -> Task<Message> {
        let scale = self.geometry.system_scale * self.scale();
        match event {
            window::Event::Opened { position, size } => {
                startup_log("Main window is ready");
                self.geometry.window = Some(id);
                self.geometry.size = size * scale;
                self.geometry.position = position.map(|p| Point::new(p.x * scale, p.y * scale)).unwrap_or_default();
                return Task::batch([
                    window::scale_factor(id).map(Message::SystemScale),
                    window::raw_id::<Message>(id).map(Message::RawId),
                ]);
            }
            window::Event::Resized(size) => {
                self.geometry.size = size * scale;
                self.geometry_changed();
            }
            window::Event::Moved(position) => {
                self.geometry.position = Point::new(position.x * scale, position.y * scale);
                self.geometry_changed();
            }
            window::Event::CloseRequested => return self.close(),
            _ => {}
        }
        Task::none()
    }

    fn geometry_changed(&mut self) {
        if self.geometry.restored {
            self.geometry.save_at = Some(Instant::now() + Duration::from_millis(200));
        }
    }

    /// useWindow.js restoreWindowGeometry: the saved place, the size clamped to the monitor.
    fn restore_geometry(&mut self, monitor: Option<Size>) -> Task<Message> {
        self.geometry.restored = true;
        let saved = self.env.store.get("main_window_geometry").clone();
        let number = |key: &str| saved.get(key).and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse().ok()));
        let (Some(x), Some(y), Some(width), Some(height)) = (number("x_pos"), number("y_pos"), number("width"), number("height")) else {
            return Task::none();
        };
        let (system, scale) = (self.geometry.system_scale, self.geometry.system_scale * self.scale());
        let monitor = monitor.map(|m| m * scale).unwrap_or(Size::new(f32::MAX, f32::MAX));
        // shortcut: iced lists no monitors, so the position is not moved back onto one; add x11rb/RandR if windows get lost off-screen
        let size = Size::new((width as f32).min(monitor.width), (height as f32).min(monitor.height));
        self.on_window(|id| {
            Task::batch([
                window::resize(id, Size::new(size.width / scale, size.height / scale)),
                window::move_to(id, Point::new(x as f32 / system, y as f32 / system)),
            ])
        })
    }

    fn save_geometry(&mut self) {
        let Geometry { size, position, .. } = self.geometry;
        let data = json!({
            "x_pos": position.x.round() as i64,
            "y_pos": position.y.round() as i64,
            "width": size.width.round() as i64,
            "height": size.height.round() as i64,
        });
        self.env.send("/set/data/main_window_geometry", Some(data));
    }

    /// TransparencyController.jsx sets the page opacity; here the X11 compositor does it for the window.
    fn apply_opacity(&mut self) {
        let Some(raw) = self.raw_window else { return };
        let value = self.env.store.get("transparency");
        let opacity = if value.is_null() { 1.0 } else { (self.env.store.f64("transparency") / 100.0).clamp(0.05, 1.0) };
        if self.opacity == Some(opacity) {
            return;
        }
        self.opacity = Some(opacity);
        // shortcut: Wayland has no window opacity protocol, transparency is ignored there; draw with alpha if it is wanted
        if std::env::var_os("WAYLAND_DISPLAY").is_none() {
            if let Err(error) = x11_opacity(raw as u32, opacity) {
                eprintln!("transparency: {error}");
            }
        }
    }

    fn close(&mut self) -> Task<Message> {
        if self.close_at.is_some() {
            return Task::none();
        }
        if self.sidecar.is_none() || !self.env.send("/run/shutdown", None) {
            return self.exit();
        }
        self.close_at = Some(Instant::now() + SHUTDOWN_GRACE);
        Task::none()
    }

    fn exit(&mut self) -> Task<Message> {
        if let Some(mut sidecar) = self.sidecar.take() {
            sidecar.kill();
        }
        iced::exit()
    }

    // ------------------------------------------------------------------------------- hotkeys

    /// GlobalHotKeyController.jsx + ConfigPageCloseTriggerController.jsx: hotkeys are grabbed while the
    /// main page can be used (backend ready, AI models there, not updating, config page closed) and
    /// grabbed again when the stored ones change; one that another application holds is reported.
    fn sync_hotkeys(&mut self) {
        let Some(hotkeys) = &mut self.hotkeys else { return };
        let ui = &self.env.ui;
        let active = ui.backend_ready && !ui.software_updating && !ui.config_open && self.env.store.get("enable_ai_models") != &json!(false);
        for (action, keys) in hotkeys.sync(active.then(|| self.env.store.get("hotkeys"))) {
            let message = self.env.t_with(
                "config_page.hotkeys.error_failed_to_register_at_launch",
                &[("action_name", &hotkey_label(&self.env, action)), ("hotkey", &keys)],
            );
            self.env.notify(Notice::error(message).hide_after(Duration::from_secs(8)));
        }
    }

    /// useHotkeys.js registerShortcuts: what each hotkey does.
    fn hotkey(&mut self, pressed: hotkeys::Pressed) -> Task<Message> {
        let Some(action) = self.hotkeys.as_ref().and_then(|h| h.action(pressed)) else { return Task::none() };
        match action {
            // minimized: back, focused, the message box focused; else minimize
            "toggle_vrct_visibility" => self.on_window(|id| {
                window::is_minimized(id).then(move |minimized| match minimized {
                    Some(true) => Task::batch([
                        window::minimize(id, false),
                        window::gain_focus(id),
                        iced::widget::operation::focus(CHAT_BOX_ID),
                    ]),
                    _ => window::minimize(id, true),
                })
            }),
            // useMainFunction.js toggleFn: only from a settled state, pending until the answer
            action => {
                let key = action.trim_start_matches("toggle_");
                if self.env.store.state(key) == State::Ok {
                    let verb = if self.env.store.bool(key) { "disable" } else { "enable" };
                    self.env.store.set_state(key, State::Pending);
                    self.env.send(&format!("/set/{verb}/{key}"), None);
                }
                Task::none()
            }
        }
    }

    // ------------------------------------------------------------------------------- search

    fn search_key(&mut self, key: keyboard::Key) -> Task<Message> {
        use keyboard::key::Named;
        let count = self.search.results().len();
        if count == 0 {
            return Task::none();
        }
        match key {
            keyboard::Key::Named(Named::ArrowDown) => self.search.selected = (self.search.selected + 1) % count,
            keyboard::Key::Named(Named::ArrowUp) => self.search.selected = (self.search.selected + count - 1) % count,
            keyboard::Key::Named(Named::Enter) => return self.pick(self.search.selected),
            keyboard::Key::Named(Named::Escape) => self.search.query.clear(),
            _ => {}
        }
        Task::none()
    }

    fn pick(&mut self, i: usize) -> Task<Message> {
        let Some(entry) = self.search.results().get(i).map(|e| (*e).clone()) else { return Task::none() };
        self.search.query.clear();
        self.env.ui.config_tab = entry.tab;
        self.env.ui.highlight = Some(entry.setting_id.clone());
        self.highlight_until = Some(Instant::now() + Duration::from_millis(2500));
        self.search.scroll = Some((entry, 0, None));
        Task::none() // the row is looked for on the next ticks, once the tab is drawn
    }

    /// Finds the picked row (or its parent when it is hidden) and the offset that centres it.
    fn find_row(&mut self) -> Task<Message> {
        let Some((entry, attempts, found)) = &mut self.search.scroll else { return Task::none() };
        *attempts += 1;
        if *attempts > 25 || found.is_some_and(|at| *attempts > at + 6) {
            self.search.scroll = None;
            return Task::none();
        }
        // the row itself for three tries, then its parent; the one that was found stays
        let parent = found.unwrap_or(*attempts) > 3;
        let id = match entry.prereq {
            Some((parent_id, _)) if parent => parent_id.to_string(),
            _ => entry.setting_id.clone(),
        };
        if parent && entry.prereq.is_some() {
            self.env.ui.highlight = Some(id.clone());
        }
        use iced::widget::selector::{self, Target};
        selector::find(selector::id(id)).then(|row| {
            let Some(row) = row else { return Task::done(Message::Scrolled(None)) };
            selector::find(selector::id(view::CONTENT_ID)).map(move |content| {
                let Some(Target::Scrollable { bounds, content_bounds, .. }) = content else { return Message::Scrolled(None) };
                let row = row.bounds();
                let y = row.y - content_bounds.y - (bounds.height - row.height) / 2.0;
                Message::Scrolled(Some(y.max(0.0)))
            })
        })
    }

    // ------------------------------------------------------------------------------- timers

    fn tick(&mut self) -> Task<Message> {
        let now = Instant::now();
        self.toasts.retain(|t| t.until.is_none_or(|until| until > now));
        if self.highlight_until.is_some_and(|t| t <= now) {
            self.highlight_until = None;
            self.env.ui.highlight = None;
        }
        if self.copied_until.is_some_and(|t| t <= now) {
            self.copied_until = None;
        }
        if self.trim_at.is_some_and(|t| t <= now) {
            self.trim_at = None;
            // glibc keeps the config page's freed memory otherwise (measured idle RSS: 35 MB without, 30 MB with)
            #[cfg(target_env = "gnu")]
            unsafe {
                libc::malloc_trim(0);
            }
        }
        if self.close_at.is_some_and(|t| t <= now) {
            return self.exit();
        }
        let mut tasks = vec![self.find_row()];
        if self.geometry.save_at.is_some_and(|t| t <= now) {
            self.geometry.save_at = None;
            // useWindow.js: not while minimized; the position is asked for (Moved does not always come)
            tasks.push(self.on_window(|id| {
                window::is_minimized(id).then(move |minimized| match minimized {
                    Some(true) => Task::done(Message::SaveGeometry(None)),
                    _ => window::position(id).map(Message::SaveGeometry),
                })
            }));
        }
        Task::batch(tasks)
    }

    fn subscription(&self) -> Subscription<Message> {
        let timers = self.toasts.iter().any(|t| t.until.is_some())
            || self.highlight_until.is_some()
            || self.copied_until.is_some()
            || self.trim_at.is_some()
            || self.close_at.is_some()
            || self.geometry.save_at.is_some()
            || self.search.scroll.is_some();
        let mut subscriptions = vec![
            window::events().map(|(id, event)| Message::Window(id, event)),
            self.main.subscription(&self.env).map(Message::Main),
            self.general.subscription(&self.env).map(Message::General),
            self.models.subscription(&self.env).map(Message::Models),
            self.info.subscription(&self.env).map(Message::Info),
        ];
        // timers only while something waits on one: an idle window wakes up for nothing
        if timers {
            subscriptions.push(iced::time::every(Duration::from_millis(50)).map(|_| Message::Tick));
        }
        if !self.search.query.is_empty() {
            subscriptions.push(keyboard::listen().map(Message::Key));
        }
        Subscription::batch(subscriptions)
    }
}

/// useHotkeys.js getHotkeyActionLabel.
fn hotkey_label(env: &Env, action: &str) -> String {
    let base = format!("config_page.hotkeys.{action}.label");
    match action.strip_prefix("toggle_") {
        Some(function @ ("translation" | "transcription_send" | "transcription_receive")) => {
            env.t_with(&base, &[(function, &env.t(&format!("main_page.{function}")))])
        }
        _ => env.t(&base),
    }
}

/// src-tauri startup_log: a line in `<data dir>/logs/startup.log` (nothing when it cannot be written).
fn startup_log(message: &str) {
    use std::io::Write as _;
    let Some(dir) = data_dir(|name| std::env::var_os(name)).map(|dir| dir.join("logs")) else { return };
    let file = std::fs::create_dir_all(&dir).and_then(|()| std::fs::OpenOptions::new().create(true).append(true).open(dir.join("startup.log")));
    if let Ok(mut file) = file {
        let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let _ = writeln!(file, "[{time}] {message}");
    }
}

/// The backend's config::data_dir(): $VRCT_DATA_DIR if set and non-empty, else $XDG_DATA_HOME/vrct if
/// absolute, else $HOME/.local/share/vrct.
fn data_dir(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<std::path::PathBuf> {
    if let Some(dir) = var("VRCT_DATA_DIR").filter(|dir| !dir.is_empty()) {
        return Some(dir.into());
    }
    if let Some(dir) = var("XDG_DATA_HOME").map(std::path::PathBuf::from).filter(|dir| dir.is_absolute()) {
        return Some(dir.join("vrct"));
    }
    var("HOME").filter(|home| !home.is_empty()).map(|home| std::path::Path::new(&home).join(".local/share/vrct"))
}

/// Sets `_NET_WM_WINDOW_OPACITY` (1.0 removes it), which X11 compositors apply to the whole window.
fn x11_opacity(window: u32, opacity: f64) -> Result<(), Box<dyn std::error::Error>> {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, PropMode};
    use x11rb::wrapper::ConnectionExt as _;
    let (connection, _) = x11rb::connect(None)?;
    let atom = connection.intern_atom(false, b"_NET_WM_WINDOW_OPACITY")?.reply()?.atom;
    if opacity >= 1.0 {
        connection.delete_property(window, atom)?;
    } else {
        let value = (opacity * f64::from(u32::MAX)) as u32;
        connection.change_property32(PropMode::REPLACE, window, atom, AtomEnum::CARDINAL, &[value])?;
    }
    connection.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    #[test]
    fn data_dir_follows_the_override_then_xdg_then_home() {
        fn dir(env: &[(&str, &str)]) -> Option<std::path::PathBuf> {
            super::data_dir(|name| env.iter().find(|(key, _)| *key == name).map(|(_, value)| (*value).into()))
        }
        assert_eq!(dir(&[("VRCT_DATA_DIR", "rel/data"), ("XDG_DATA_HOME", "/x"), ("HOME", "/h")]).unwrap(), Path::new("rel/data"));
        assert_eq!(dir(&[("VRCT_DATA_DIR", ""), ("XDG_DATA_HOME", "/x"), ("HOME", "/h")]).unwrap(), Path::new("/x/vrct"));
        assert_eq!(dir(&[("XDG_DATA_HOME", "relative"), ("HOME", "/h")]).unwrap(), Path::new("/h/.local/share/vrct"));
        assert_eq!(dir(&[]), None);
    }
}
