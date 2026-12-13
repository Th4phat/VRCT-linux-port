//! Config tabs Supporters and About VRCT (src-ui/views/app/config_page/setting_section/setting_box/
//! {supporters,about_vrct}). The Updater tab is Windows-only (SidebarSection.jsx hides it on Linux).
//!
//! Both tabs are mostly pictures. They are decoded in a thread when their tab is shown, at the size
//! they are drawn at ([`picture`]), and dropped when no tab of this crate is shown any more
//! ([`ConfigInfo::hidden`], called by the shell). Left out of the React look: the entrance animations,
//! the shine over the top plan's cards, the turning icon on hover.
mod picture;
mod supporters;

use iced::widget::{button, canvas, column, container, hover, image, mouse_area, pin, row, space, stack};
use iced::{mouse, Alignment, Border, Color, Fill, Length, Padding, Rectangle, Size, Subscription};
use picture::{Picture, Png};
use std::collections::HashMap;
use std::sync::Arc;
use supporters::{Fetched, Load, Supporters};
use vrct_ui_core::iced;
use vrct_ui_core::theme::*;
use vrct_ui_core::widget::{background, icon, text, tip};
use vrct_ui_core::{Element, Env, Page, Task};

/// The shell's scrollable config content (view::CONTENT_ID): "and you" scrolls it back to the top.
const CONTENT_ID: &str = "config_content";
const DOCUMENTS: &str = "https://misyaguziya.github.io/VRCT-Docs";
const DISCLAIMER: &str = "VRCT is not endorsed by VRChat and does not reflect the views or opinions of VRChat or anyone officially involved in producing or managing VRChat properties. VRChat and all associated properties are trademarks or registered trademarks of VRChat Inc. VRChat © VRChat Inc.";
const THANKS: &str = "みなさんのおかげで、みしゃ社長は布団で寝ることを許され(in開発室) しいなは喜び庭駆け回っています！！！ふわもちもぐもぐです！ありがとうございます。これからもまだまだ進化するVRCTをどうかよろしくお願いします！\nThanks to everyone, Misha has been granted the privilege of sleeping in a proper bed (in the development room), and Shiina is so happy, running around the yard! Fuwa-mochi-mogu-mogu! Thank you so much! We hope you'll continue to support the ever-evolving VRCT!";
/// The supporter cards are 140x44 pictures drawn 180 wide.
const CARD: Size = Size::new(180.0, 180.0 * 44.0 / 140.0);

macro_rules! asset {
    ($dir:literal / $name:literal) => {
        ($name, Png::Asset(include_bytes!(concat!("../../../../../src-ui/views/assets/", $dir, "/", $name, ".png"))))
    };
}

/// The pictures of a tab and the box (UI units) each is decoded for; INFINITY: that side follows the
/// aspect. f32::NAN as a width: as wide as the tab's content.
fn assets(tab: &str) -> Vec<(&'static str, Png, f32, f32)> {
    const ANY: f32 = f32::INFINITY;
    const FULL: f32 = f32::NAN;
    let list = match tab {
        "about_vrct" => vec![
            (asset!("about_vrct" / "dev_section_title"), ANY, 12.0),
            (asset!("about_vrct" / "dev_misya"), 346.0, ANY),
            (asset!("about_vrct" / "dev_shiina"), 346.0, ANY),
            (asset!("about_vrct" / "dev_x_icon"), 20.0, 20.0),
            (asset!("about_vrct" / "dev_github_icon"), 20.0, 20.0),
            (asset!("about_vrct" / "vrct_logo_for_about_vrct"), 200.0, ANY),
            (asset!("about_vrct" / "project_link_booth"), ANY, 18.0),
            (asset!("about_vrct" / "project_link_documents"), ANY, 18.0),
            (asset!("about_vrct" / "project_link_vrct_github"), ANY, 18.0),
            (asset!("about_vrct" / "project_link_contact_us"), ANY, 18.0),
            (asset!("about_vrct" / "contributors_section_title"), ANY, 12.0),
            (asset!("about_vrct" / "contributor_done"), 220.0, ANY),
            (asset!("about_vrct" / "contributor_iya"), 220.0, ANY),
            (asset!("about_vrct" / "contributor_rera"), 220.0, ANY),
            (asset!("about_vrct" / "contributor_poposuke"), 220.0, ANY),
            (asset!("about_vrct" / "contributor_kumaguma"), 220.0, ANY),
            (asset!("about_vrct" / "contributor_riku"), 220.0, ANY),
            (asset!("about_vrct" / "contributors_x_icon"), 16.0, 16.0),
            (asset!("about_vrct" / "contributors_github_icon"), 16.0, 16.0),
            (asset!("about_vrct" / "special_thanks_section_title"), ANY, 12.0),
            (asset!("about_vrct" / "special_thanks_members"), FULL, ANY),
            (asset!("about_vrct" / "special_thanks_message_en"), FULL, ANY),
            (asset!("about_vrct" / "special_thanks_message_ja"), FULL, ANY),
        ],
        _ => vec![
            (asset!("supporters" / "patreon_1600x400px"), FULL, ANY),
            (asset!("supporters" / "fanbox_logo"), ANY, 18.0),
            (asset!("supporters" / "patreon_logo"), ANY, 22.0),
            (asset!("supporters" / "vrct_supporters_title"), ANY, 42.0),
        ],
    };
    list.into_iter().map(|((name, png), w, h)| (name, png, w, h)).collect()
}

/// The box a downloaded supporters picture is decoded for, and whether it is round.
fn remote_box(name: &str) -> (f32, f32, bool) {
    match name {
        n if n.starts_with("supporter_icon_") => (40.0, 40.0, true),
        n if n.starts_with("chato_expression_") => (28.0, f32::INFINITY, false),
        n if n.ends_with("_card") => (CARD.width, CARD.height, false),
        "calc_period_label" => (f32::INFINITY, 16.0, false),
        _ => (f32::INFINITY, 20.0, false), // labels
    }
}

#[derive(Default)]
pub struct ConfigInfo {
    /// Physical pixels per UI unit (system scale x UI scaling) and the window size in UI units, kept
    /// current by the shell: pictures are decoded for them.
    pub scale: f32,
    pub window: Size,
    /// The decoded pictures of the tab shown, by name.
    pictures: HashMap<String, Picture>,
    /// Bumped whenever the pictures are dropped: decodes started before are thrown away.
    generation: u64,
    shown: Option<&'static str>,
    supporters: Supporters,
}

#[derive(Debug, Clone)]
pub enum Message {
    OpenUrl(String),
    Decoded(u64, Vec<(String, Picture)>),
    Fetched(Option<Arc<Fetched>>),
    /// The shuffle every 20 s, while Supporters is shown.
    Tick,
    /// "And you": back up to the Patreon / FANBOX buttons.
    ToSupportUs,
}

impl Page for ConfigInfo {
    type Message = Message;
    const TABS: &'static [&'static str] = &["supporters", "about_vrct"];

    fn update(&mut self, message: Message, env: &mut Env) -> Task<Message> {
        match message {
            Message::OpenUrl(url) => env.open_url(&url),
            Message::Decoded(generation, pictures) => {
                if generation == self.generation {
                    self.pictures.extend(pictures);
                }
            }
            Message::Fetched(fetched) => {
                self.supporters.load = if fetched.is_some() { Load::Ready } else { Load::Error };
                self.supporters.data = fetched;
                self.supporters.shuffle();
                if self.shown == Some("supporters") {
                    return self.decode_remote();
                }
            }
            Message::Tick => self.supporters.shuffle(),
            Message::ToSupportUs => {
                return iced::widget::operation::scroll_to(CONTENT_ID, iced::widget::scrollable::AbsoluteOffset { x: None, y: Some(0.0) });
            }
        }
        Task::none()
    }

    fn view<'a>(&'a self, tab: &'a str, env: &'a Env) -> Element<'a, Message> {
        match tab {
            "about_vrct" => self.about(env),
            _ => self.supporters(),
        }
    }

    fn opened(&mut self, tab: &'static str, _env: &mut Env) -> Task<Message> {
        if self.shown == Some(tab) {
            return Task::none();
        }
        self.hidden();
        self.shown = Some(tab);
        let content = self.content_width();
        let list = assets(tab).into_iter().map(|(name, png, w, h)| (name.to_string(), png, if w.is_nan() { content } else { w }, h, false));
        let mut tasks = vec![self.decode(list.collect())];
        if tab == "supporters" {
            match self.supporters.load {
                // SupportersWrapper mounts: shuffled again, the bars start over
                Load::Ready => {
                    self.supporters.shuffle();
                    tasks.push(self.decode_remote());
                }
                Load::Pending => {}
                // useSupporters.js fetches on every mount; here once per run (again after a failure)
                Load::None | Load::Error => {
                    self.supporters.load = Load::Pending;
                    tasks.push(in_thread(|| Message::Fetched(supporters::fetch().map(Arc::new))));
                }
            }
        }
        Task::batch(tasks)
    }

    fn subscription(&self, env: &Env) -> Subscription<Message> {
        let shown = (env.ui.config_open && env.ui.config_tab == "supporters") || env.ui.modal == Some("supporters");
        if shown && self.supporters.load == Load::Ready {
            iced::time::every(supporters::SHUFFLE_EVERY).map(|_| Message::Tick)
        } else {
            Subscription::none()
        }
    }
}

/// ProgressBar (SupportersWrapper.jsx): fills in the 20 s until the next shuffle. It redraws itself
/// 10 times a second while shown, so the page is not rebuilt for it.
struct Bar(Option<std::time::Instant>);

impl<M> canvas::Program<M> for Bar {
    type State = ();

    fn update(&self, _: &mut (), event: &iced::Event, _: Rectangle, _: mouse::Cursor) -> Option<canvas::Action<M>> {
        let iced::Event::Window(iced::window::Event::RedrawRequested(now)) = event else { return None };
        Some(canvas::Action::request_redraw_at(*now + std::time::Duration::from_millis(100)))
    }

    fn draw(&self, _: &(), renderer: &iced::Renderer, _: &iced::Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<canvas::Geometry> {
        let fraction = self.0.map_or(0.0, |at| (at.elapsed().as_secs_f32() / supporters::SHUFFLE_EVERY.as_secs_f32()).min(1.0));
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        frame.fill_rectangle(iced::Point::ORIGIN, Size::new(bounds.width * fraction, bounds.height), PRIMARY_400);
        vec![frame.into_geometry()]
    }
}

/// arrow_left.svg turned up. In the SVG itself: tiny-skia (iced 0.14) draws a rotated SVG with no size.
fn arrow_up() -> iced::widget::svg::Handle {
    static HANDLE: std::sync::LazyLock<iced::widget::svg::Handle> = std::sync::LazyLock::new(|| {
        let svg = include_str!("../../../../../src-ui/views/assets/arrow_left.svg");
        let svg = svg.replacen("<path", r#"<g transform="rotate(90 12 12)"><path"#, 1).replacen("</svg>", "</g></svg>", 1);
        iced::widget::svg::Handle::from_memory(svg.into_bytes())
    });
    HANDLE.clone()
}

/// Runs `job` on a thread of its own (decoding and downloading must not hold up the UI).
fn in_thread(job: impl FnOnce() -> Message + Send + 'static) -> Task<Message> {
    let (sender, receiver) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || sender.send(job()));
    Task::perform(receiver, |result| result.unwrap_or(Message::Decoded(u64::MAX, Vec::new())))
}

impl ConfigInfo {
    /// No tab of this crate is shown any more: drops the decoded pictures.
    pub fn hidden(&mut self) {
        self.pictures = HashMap::new();
        self.generation += 1;
        self.shown = None;
    }

    /// The config page's content width (window - sidebar - paddings and scroll bar), for full-width pictures.
    fn content_width(&self) -> f32 {
        if self.window.width > 0.0 { (self.window.width - size::CONFIG_SIDEBAR - 36.0).max(200.0) } else { 720.0 }
    }

    /// Decodes `(name, png, width, height, round)` in a thread, for the current scale.
    fn decode(&self, list: Vec<(String, Png, f32, f32, bool)>) -> Task<Message> {
        let (generation, scale) = (self.generation, if self.scale > 0.0 { self.scale } else { 1.0 });
        in_thread(move || {
            let pictures = list
                .into_iter()
                .filter_map(|(name, png, w, h, round)| Some((name, picture::decode(&png, Size::new(w * scale, h * scale), round)?)))
                .collect();
            Message::Decoded(generation, pictures)
        })
    }

    fn decode_remote(&self) -> Task<Message> {
        let Some(data) = &self.supporters.data else { return Task::none() };
        let list = data.images.keys().filter_map(|name| {
            let (w, h, round) = remote_box(name);
            Some((name.clone(), supporters::remote(data, name)?, w, h, round))
        });
        self.decode(list.collect())
    }

    /// The decoded picture `name` drawn `width` x `height` (None: from its aspect; both None: as wide
    /// as there is room). An empty box of the known size until it is decoded.
    fn pic(&self, name: &str, width: Option<f32>, height: Option<f32>) -> Element<'_, Message> {
        let Some(Picture { handle, size }) = self.pictures.get(name) else {
            return space().width(width.unwrap_or(0.0)).height(height.unwrap_or(0.0)).into();
        };
        let aspect = size.width / size.height;
        let (w, h) = match (width, height) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, w / aspect),
            (None, Some(h)) => (h * aspect, h),
            (None, None) => return image(handle.clone()).width(Fill).into(),
        };
        image(handle.clone()).width(w).height(h).into()
    }

    // ----------------------------------------------------------------------------- About VRCT

    /// AboutVrct.jsx: developers, logo and project links, contributors, special thanks, disclaimer.
    fn about<'a>(&'a self, env: &'a Env) -> Element<'a, Message> {
        let ja = env.i18n.language() == "ja";
        // OpenLinkContainer: a picture button, darker on hover and press
        let link = |name: &str, url: &str, w: f32, h: f32, pad: Padding, hovered: Color, pressed: Color| -> Element<'a, Message> {
            button(self.pic(name, Some(w), Some(h)))
                .padding(pad)
                .on_press(Message::OpenUrl(url.to_string()))
                .style(move |_, status| button::Style {
                    background: match status {
                        button::Status::Hovered => Some(hovered.into()),
                        button::Status::Pressed => Some(pressed.into()),
                        _ => None,
                    },
                    border: Border { radius: 4.0.into(), ..Border::default() },
                    ..button::Style::default()
                })
                .into()
        };
        let title = |name: &str| self.pic(name, None, Some(12.0));
        // a picture with SNS buttons pinned on it at (x, y)
        let card = |name: &str, w: f32, h: f32, links: Vec<(f32, f32, &str, &str)>, sns: f32, hovered: Color, pressed: Color| -> Element<'a, Message> {
            let mut layers = stack![self.pic(name, Some(w), Some(h))];
            for (x, y, icon_name, url) in links {
                layers = layers.push(pin(link(icon_name, url, sns, sns, Padding::new(4.0), hovered, pressed)).x(x).y(y));
            }
            layers.into()
        };
        // dev_sns_styles: 28 px buttons 6 px above the bottom, `right` from the right edge of a 346x150 card
        let dev = |name, links: &[(f32, &'static str, &'static str)]| {
            card(name, 346.0, 150.0, links.iter().map(|(right, icon, url)| (346.0 - right - 28.0, 116.0, *icon, *url)).collect(), 20.0, DARK_800, DARK_900)
        };
        // contributors_sns_styles: 24 px buttons centred 16 % above the bottom of a 220x99 card, `left` + 12
        let contributor = |name, links: &[(f32, &'static str, &'static str)]| {
            card(name, 220.0, 99.0, links.iter().map(|(left, icon, url)| (left + 12.0, 71.0, *icon, *url)).collect(), 16.0, DARK_825, DARK_888)
        };
        let x = "contributors_x_icon";
        let documents = format!("{DOCUMENTS}/{}", if ja { "ja" } else { "" });
        // the picture's width follows its aspect once decoded
        let project = |name: &'static str, url: &str| -> Element<'a, Message> {
            let w = self.pictures.get(name).map_or(0.0, |p| 18.0 * p.size.width / p.size.height);
            link(name, url, w, 18.0, Padding::from([4, 10]), DARK_850, DARK_900)
        };

        let content = column![
            column![
                title("dev_section_title"),
                row![
                    dev("dev_misya", &[(60.0, "dev_x_icon", "https://twitter.com/misya_ai"), (30.0, "dev_github_icon", "https://github.com/misyaguziya")]),
                    dev("dev_shiina", &[(24.0, "dev_x_icon", "https://twitter.com/Shiina_12siy")]),
                ]
                .spacing(20)
                .wrap()
                .align_x(Alignment::Center),
            ]
            .spacing(8),
            column![
                container(self.pic("vrct_logo_for_about_vrct", Some(200.0), None)).center_x(Fill).padding([20, 0]),
                row![
                    project("project_link_booth", "https://misyaguziya.booth.pm/items/5155325"),
                    project("project_link_documents", &documents),
                    project("project_link_vrct_github", "https://github.com/misyaguziya/VRCT"),
                    project(
                        "project_link_contact_us",
                        "https://docs.google.com/forms/d/e/1FAIpQLSei-xoydOY60ivXqhOjaTzNN8PiBQIDcNhzfy6cw2sjYkcg_g/viewform"
                    ),
                ]
                .spacing(2)
                .wrap(),
            ]
            .spacing(10)
            .padding([0, 55])
            .width(Fill),
            column![
                title("contributors_section_title"),
                row![
                    contributor("contributor_done", &[(8.0, x, "https://twitter.com/done_vrc")]),
                    contributor("contributor_iya", &[(8.0, x, "https://twitter.com/IYAA_HHHH")]),
                    contributor(
                        "contributor_rera",
                        &[(-6.0, x, "https://twitter.com/rerassi"), (22.0, "contributors_github_icon", "https://github.com/soumt-r")]
                    ),
                    contributor("contributor_poposuke", &[(8.0, x, "https://twitter.com/sig_popo")]),
                    contributor("contributor_kumaguma", &[(8.0, x, "https://twitter.com/K_kumaguma_A")]),
                    contributor("contributor_riku", &[(8.0, x, "https://twitter.com/Riku7302")]),
                ]
                .spacing(10)
                .wrap()
                .align_x(Alignment::Center),
            ]
            .spacing(8),
            column![
                title("special_thanks_section_title"),
                self.pic("special_thanks_members", None, None),
                self.pic(if ja { "special_thanks_message_ja" } else { "special_thanks_message_en" }, None, None),
            ]
            .spacing(4)
            .width(Fill),
            container(text(DISCLAIMER).size(12).color(DARK_600)).padding(Padding { top: 58.0, ..Padding::ZERO }),
        ]
        .spacing(22)
        .align_x(Alignment::Center)
        .max_width(720);
        container(content).center_x(Fill).into()
    }

    // ----------------------------------------------------------------------------- Supporters

    /// Supporters.jsx: the Patreon / FANBOX buttons, then the supporters.
    fn supporters(&self) -> Element<'_, Message> {
        // the spiral frame a support button gets on hover: one colour per side
        let line = |w: Length, h: Length, color: Color| container(space().width(w).height(h)).style(background(color, 0.0));
        let frame = || {
            stack![
                column![line(Fill, Length::Fixed(1.0), SUPPORTERS_FUWA), space::vertical(), line(Fill, Length::Fixed(1.0), RECEIVED_300)],
                row![line(Length::Fixed(1.0), Fill, DARK_800), space::horizontal(), line(Length::Fixed(1.0), Fill, TEXT)],
            ]
            .width(Fill)
            .height(Fill)
        };
        let support = |name: &'static str, height: f32, url: &'static str| -> Element<'_, Message> {
            let logo = button(self.pic(name, None, Some(height))).padding([12, 16]).on_press(Message::OpenUrl(url.into())).style(|_, _| button::Style::default());
            hover(logo, frame())
        };
        let lines = row([DARK_800, SUPPORTERS_FUWA, RECEIVED_300, TEXT].map(|c| line(Length::Fixed(86.0), Length::Fixed(2.0), c).into())).spacing(36);
        let support_us = column![
            self.pic("patreon_1600x400px", None, None),
            column![
                row![support("fanbox_logo", 18.0, "https://vrct-dev.fanbox.cc"), support("patreon_logo", 22.0, "https://www.patreon.com/vrct_dev")]
                    .spacing(36)
                    .wrap()
                    .align_x(Alignment::Center),
                lines,
            ]
            .spacing(12)
            .align_x(Alignment::Center),
        ]
        .spacing(14)
        .align_x(Alignment::Center);
        column![support_us, self.supporters_list()].spacing(32).align_x(Alignment::Center).width(Fill).into()
    }

    /// SupportersContainer.jsx + SupportersWrapper.jsx.
    fn supporters_list(&self) -> Element<'_, Message> {
        let list = &self.supporters;
        let data = match (list.load, &list.data) {
            (Load::Error, _) => return text("Failed to retrieve data.").into(),
            (Load::Ready, Some(data)) => data,
            _ => return text("Loading...").into(),
        };
        let progress = || canvas(Bar(list.shuffled_at)).width(Fill).height(2);
        let cards = list.cards.iter().map(|(i, chato)| self.card(&data.supporters[*i], *chato)).chain([self.and_you()]);
        column![
            column![
                self.pic("vrct_supporters_title", None, Some(42.0)),
                self.pic("calc_period_label", None, Some(16.0)),
                text(format!("Last updated date: {}", data.last_updated)).size(12).color(DARK_600).width(Fill).align_x(Alignment::End),
            ]
            .spacing(2)
            .align_x(Alignment::Center),
            column![progress(), row(cards).spacing(18).wrap().align_x(Alignment::Center), progress()].spacing(20).align_x(Alignment::Center),
            container(text(THANKS).size(14).color(DARK_300)).padding(Padding { top: 10.0, ..Padding::ZERO }),
        ]
        .spacing(10)
        .align_x(Alignment::Center)
        .into()
    }

    /// One supporter: the plan's card, the label (with the icon or a chato face for the top two
    /// plans), the months under it (a dot each, the month as tooltip).
    fn card<'a>(&'a self, supporter: &'a supporters::Supporter, chato: u32) -> Element<'a, Message> {
        let plan = supporter.plan.as_str();
        let card = match plan {
            "mogu_2000" => "mogu_card",
            "mochi_1000" => "mochi_card",
            "fuwa_500" => "fuwa_card",
            _ => "basic_card",
        };
        let label = self.pic(&format!("supporter_{}", supporter.id), None, Some(20.0));
        let label: Element<'a, Message> = if matches!(plan, "mogu_2000" | "mochi_1000") {
            let face: Element<'a, Message> = if supporter.icon.is_empty() {
                match self.pictures.get(&format!("chato_expression_{chato}")) {
                    Some(p) => image(p.handle.clone()).width(28).height(28.0 * p.size.height / p.size.width).rotation(10f32.to_radians()).opacity(0.8f32).into(),
                    None => space().into(),
                }
            } else {
                self.pic(&format!("supporter_icon_{}", supporter.icon), Some(40.0), Some(40.0))
            };
            let disc = container(face).center(40).style(background(TEXT, 20.0));
            container(row![disc, label].spacing(4).align_y(Alignment::Center)).padding(Padding { left: 6.0, ..Padding::ZERO }).center_y(Fill).into()
        } else {
            container(label).padding(Padding { top: 4.0, left: 6.0, ..Padding::ZERO }).into()
        };
        let dots = supporter.periods.iter().map(|(month, plan)| {
            let color = match plan.as_str() {
                "mogu_2000" => TEXT,
                "mochi_1000" => RECEIVED_300,
                "fuwa_500" => SUPPORTERS_FUWA,
                _ => DARK_800,
            };
            tip(container(space().width(5).height(5)).style(background(color, 2.5)), month.as_str())
        });
        let dots = container(row(dots).spacing(2).wrap().vertical_spacing(4)).padding(Padding { top: 3.0, right: 4.0, bottom: 4.0, left: 4.0 }).height(26);
        column![stack![self.pic(card, Some(CARD.width), Some(CARD.height)), label], dots].width(CARD.width).into()
    }

    /// The last card, "and you": a plus that turns into the platforms and an arrow up on hover.
    fn and_you(&self) -> Element<'_, Message> {
        let base = || stack![self.pic("basic_card", Some(CARD.width), Some(CARD.height)), container(self.pic("and_you", None, Some(20.0))).padding(Padding { top: 4.0, left: 6.0, ..Padding::ZERO })];
        let bar = |w: f32, h: f32| container(container(space().width(w).height(h)).style(background(DARK_400, 1.0))).center(22);
        let plus = container(stack![space().width(22).height(22), bar(22.0, 2.0), bar(2.0, 22.0)]).center(Fill);
        let hovered = column![
            space().height(CARD.height * 0.36 - 10.0),
            icon(arrow_up(), 20.0, DARK_400),
            space().height(4),
            text("FANBOX Ko-fi Patreon").size(12).color(DARK_400),
        ]
        .align_x(Alignment::Center)
        .width(Fill);
        let card = hover(stack![base(), plus], stack![base(), hovered]);
        let card = mouse_area(card).on_press(Message::ToSupportUs).interaction(mouse::Interaction::Pointer);
        column![card, space().height(26)].width(CARD.width).into()
    }
}
