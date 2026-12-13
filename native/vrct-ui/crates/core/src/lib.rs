//! vrct-ui-core: what every page of the iced UI shares. Frozen for the page crates: change it only
//! with the shell's owner.
//!
//! # The page contract
//!
//! A page crate (`main-page`, `config-general`, `config-models`, `config-info`) depends only on this
//! crate and exports one type implementing [`Page`]:
//!
//! ```ignore
//! use vrct_ui_core::{widget::*, Element, Env, Page, Response, Setting, Task};
//!
//! #[derive(Default)]
//! pub struct ConfigGeneral { /* page-local state only */ }
//!
//! #[derive(Debug, Clone)]
//! pub enum Message { Setting(Setting), /* the page's own */ }
//!
//! impl Page for ConfigGeneral {
//!     type Message = Message;
//!     const TABS: &'static [&'static str] = &["device", "appearance", "others", "hotkeys", "advanced_settings"];
//!
//!     fn update(&mut self, message: Message, env: &mut Env) -> Task<Message> {
//!         match message { Message::Setting(s) => env.setting(s) }
//!         Task::none()
//!     }
//!
//!     fn view<'a>(&'a self, tab: &'a str, env: &'a Env) -> Element<'a, Message> {
//!         column![setting(env, "device", "auto_mic_select", switch_for(env, "auto_mic_select").map(Message::Setting))].into()
//!     }
//! }
//! ```
//!
//! The shell (crate `app`) owns one value of each page, routes messages, and calls `on_response`
//! for every backend answer *after* the store took it. Pages never depend on each other; anything
//! two pages share goes through [`Env`].
//!
//! ## Reading the store
//! `env.store` holds every value the backend sent, under the name in its endpoint (`/get/data/osc_port`,
//! `/set/data/osc_port`, `/run/osc_port` all land in `"osc_port"`). Values are the backend's JSON as is:
//! `env.store.get(key) -> &Value`, `.bool(key)`, `.str(key)`, `.f64(key)`, `.strings(key)` (a list),
//! `.state(key) -> State::{Ok, Pending, Error}`, `.draft_or_value(key)` (an unsaved edit, else the value).
//! Weight download lists are under `"<kind>"` (e.g. `"whisper_weight"`) as
//! `{id: {is_downloaded, progress (0..100 or null), is_pending, error, awaiting_idle}}`.
//!
//! ## Talking to the backend
//! * `env.setting(Setting::…)` for settings (what the bound widgets emit): `Toggle(key)`,
//!   `Set(key, value)`, `Draft(key, value)`, `SaveDraft(key)`, `SaveDraftOrDelete(key)`, `Delete(key)`.
//!   The key turns pending, the answer updates it and shows "saved".
//! * `env.save(endpoint, Some(data))`: the same for any endpoint; `env.get(key)`: `/get/data/<key>`, pending.
//! * `env.send(endpoint, data)`: a raw request (no pending, no "saved"): `/run/…`, main-page toggles.
//!
//! ## Notifying, modals, the config page, links
//! * `env.notify(Notice::error(text))` / `Notice::success` / `Notice::warning`, then `.sticky()`,
//!   `.hide_after(Duration)`, `.category(id)` (one shown per category), `.link(url)`.
//! * `env.open_modal("tab_id")` shows that config tab over the pages (ModalController); `env.close_modal()`.
//! * `env.open_config(Some("device"))` / `env.close_config()`; `env.ui.config_open`, `env.ui.config_tab`.
//! * `env.open_url(url)` opens the browser; clipboard: return `iced::clipboard::write(text)` from update.
//! * `env.ui`: `is_break_point` (narrow window), `backend_ready`, `font_families`, `highlight`.
//!
//! ## Strings
//! `env.t("config_page.device.label")`, `env.t_with(key, &[("count", "3")])` (`{{count}}`),
//! `env.i18n.has(key)`, `env.i18n.language()`. Strings come from locales/*.yml, English as fallback.
//!
//! ## Look
//! [`theme`]: colours (`theme::DARK_900`, `theme::PRIMARY_400`, …, the React UI's `--*_color`), sizes in
//! `theme::size` (1rem = 10 px; UI scaling is applied by the shell to everything), `theme::font()`.
//! [`icons`]: the React assets (`icons::mic()` an SVG handle, `icons::chato_white_square()` a PNG).
//! Use [`widget::text`] (not iced's `text`) so the chosen font applies.
//!
//! ## Widgets ([`widget`])
//! * `text(s)`, `icon(handle, size, color)`, `divider()`, `scroll(content)`, `tip(content, label)`,
//!   `background(color, radius)` (a container style)
//! * `section_label(label)` — section heading with a line
//! * `label_block(label, desc)` — label + grey description; add `warning_line(text)` / `link_button(label, msg)`
//! * `setting_row(env, id, label, control)` — one setting row; `setting(env, tab, id, control)` takes the
//!   label/desc from `config_page.<tab>.<id>`; `id` is what the config search scrolls to
//! * `switch(on, state, msg)` / `switch_for(env, key)` — on/off switch
//! * `checkbox(on, state, Option<msg>)` / `checkbox_for(env, key)` — the settings' check box
//! * `dropdown(Vec<Choice>, selected, state, |id| msg)` / `dropdown_for(env, key, choices)`;
//!   `Choice::new(id, label)`, `Choice::same(ids)`
//! * `slider(range, value, step, |v| msg, release_msg)` / `slider_for(env, key, range, step)`
//! * `entry(placeholder, value)` — styled text input (chain `.on_input`, `.on_submit`, `.secure`)
//! * `entry_with_save(env, value, width, pending, |s| msg, save_msg)` / `entry_with_save_for(env, key, width, delete_if_empty)`
//! * `save_button(env, pending, msg)`, `primary_button(label, Option<msg>)`, `secondary_button(..)`,
//!   `flat_button(content, Option<msg>)`, `icon_button(handle, size, Option<msg>)`, `close_button(msg, small)`
//! * `radio_group(Vec<RadioOption>, selected, state, vertical, |id| msg)` / `radio_for(env, key, options, vertical)`
//! * `spinner(size)` (animates itself only while shown), `progress_ring(size, fraction, color)`
//!
//! ## Backend wiring (the shell's; pages do not touch it)
//! [`bridge`] spawns the sidecar (`$VRCT_SIDECAR`, else beside the executable), feeds the watchdog
//! from a thread (no UI wake-ups), and turns stdout lines into [`Response`]s.
//! [`Env::receive`] applies them: store rules, `/run/initialization_complete`, 400 error handling
//! ([`errors`], from _useBackendErrorHandling.js) and the shell-level notices.
pub mod bridge;
pub mod env;
pub mod errors;
pub mod i18n;
pub mod icons;
pub mod page;
pub mod store;
pub mod theme;
pub mod widget;

pub use bridge::Response;
pub use env::{Env, Notice, NoticeKind, Setting, Ui};
pub use page::Page;
pub use store::{State, Store};

pub use iced::{self, Element, Subscription, Task};
pub use serde_json::{self, json, Value};
