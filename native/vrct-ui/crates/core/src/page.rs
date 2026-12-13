//! The interface every page crate implements (see the crate docs for how to use it).
use crate::bridge::Response;
use crate::env::Env;
use iced::{Element, Subscription, Task};

/// One page crate: the main page, or a group of config tabs.
///
/// The shell owns one value of each page, maps its messages into its own, and calls:
/// `update` for the page's messages, `view` to draw it, `on_response` for every backend answer
/// (after the core store took it), `opened` when one of its tabs (or the main page) is shown.
pub trait Page: Default {
    type Message: Clone + std::fmt::Debug + Send + 'static;

    /// The config tab ids this crate draws ("device", "appearance", ...); empty for the main page.
    const TABS: &'static [&'static str] = &[];

    fn update(&mut self, message: Self::Message, env: &mut Env) -> Task<Self::Message>;

    /// Draws `tab` (one of `TABS`; `"main"` for the main page). Config tabs are put inside the shell's
    /// scrollable content area: return the tab's column, not a scrollable of your own.
    fn view<'a>(&'a self, tab: &'a str, env: &'a Env) -> Element<'a, Self::Message>;

    /// Every backend answer and push (status 200 and errors), after `env.store` took it. Endpoints with
    /// special handling (message logs, language presets, model lists) are handled here.
    fn on_response(&mut self, _response: &Response, _env: &mut Env) -> Task<Self::Message> {
        Task::none()
    }

    /// `tab` was just shown (`"main"`: the config page closed / the backend became ready).
    fn opened(&mut self, _tab: &'static str, _env: &mut Env) -> Task<Self::Message> {
        Task::none()
    }

    fn subscription(&self, _env: &Env) -> Subscription<Self::Message> {
        Subscription::none()
    }
}
