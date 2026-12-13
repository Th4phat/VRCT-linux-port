//! What the shell draws: title bar, splash, updating screen, config page frame, modal, snackbar.
use crate::{App, Message};
use iced::widget::{button, column, container, image, mouse_area, opaque, progress_bar, row, space, stack, text_input};
use iced::{mouse, window, Alignment, Border, Color, Element, Fill, Length};
use vrct_ui_config_general::ConfigGeneral;
use vrct_ui_config_info::ConfigInfo;
use vrct_ui_config_models::ConfigModels;
use vrct_ui_core::theme::{self, size, *};
use vrct_ui_core::widget::{self as w, background, text};
use vrct_ui_core::{icons, Env, NoticeKind, Page};

/// The config page's scrollable content (the search scrolls it to a row).
pub const CONTENT_ID: &str = "config_content";
const FAQ_URL: &str = "https://misyaguziya.github.io/VRCT-Docs//docs/faq";
/// SidebarSection.jsx order on Linux (no ocr, vr, updater).
const TABS: [&str; 8] = ["device", "appearance", "translation", "transcription", "models", "others", "hotkeys", "advanced_settings"];
const SEPARATED_TABS: [&str; 2] = ["supporters", "about_vrct"];

impl App {
    pub fn view(&self) -> Element<'_, Message> {
        let env = &self.env;
        let splash = !env.ui.backend_ready || env.store.get("enable_ai_models") == &serde_json::json!(false);
        let body: Element<'_, Message> = if splash {
            self.splash()
        } else if env.ui.software_updating {
            column![title_bar(), updating(env)].into()
        } else {
            let pages = if env.ui.config_open { self.config_page() } else { self.main.view("main", env).map(Message::Main) };
            let pages: Element<'_, Message> = match env.ui.modal {
                Some(tab) => stack![pages, opaque(self.modal(tab))].into(),
                None => pages,
            };
            column![title_bar(), pages].into()
        };
        let root = stack![body, self.snackbar(), resize_edges()];
        container(root).width(Fill).height(Fill).style(background(DARK_900, 0.0)).into()
    }

    /// The pages of the crate owning `tab`.
    fn tab_view<'a>(&'a self, tab: &'a str) -> Element<'a, Message> {
        let env = &self.env;
        if ConfigGeneral::TABS.contains(&tab) {
            self.general.view(tab, env).map(Message::General)
        } else if ConfigModels::TABS.contains(&tab) {
            self.models.view(tab, env).map(Message::Models)
        } else if ConfigInfo::TABS.contains(&tab) {
            self.info.view(tab, env).map(Message::Info)
        } else {
            text(format!("unknown tab {tab}")).into()
        }
    }

    // ------------------------------------------------------------------------------- splash

    /// SplashComponent.jsx: start-up progress, model downloads, the FAQ link, close.
    fn splash(&self) -> Element<'_, Message> {
        let env = &self.env;
        let progress = env.store.f64("initialization_progress") as usize;
        let bars = row((0..4).map(|i| {
            let done = i < progress;
            let color = if i == 3 { PRIMARY_400 } else { DARK_200 };
            let bar = container(space().width(60).height(2)).style(background(if done { color } else { Color::TRANSPARENT }, 0.0));
            if i == 3 && done {
                column![image(icons::chato_white_square()).width(28), bar].spacing(8).align_x(Alignment::Center).width(60).into()
            } else {
                column![space().height(if i == 3 { 36 } else { 0 }), bar].width(60).into()
            }
        }))
        .spacing(36)
        .align_y(Alignment::End);
        let downloads = self.downloads();
        let middle: Element<'_, Message> = match downloads {
            Some(downloads) => downloads,
            None => column![bars, image(icons::vrct_starting_up()).width(100)].spacing(24).align_x(Alignment::Center).into(),
        };
        let faq = button(w::icon(icons::megaphone(), 20.0, DARK_600))
            .padding([4, 8])
            .on_press(Message::OpenUrl(FAQ_URL.into()))
            .style(|_, status| button::Style {
                background: matches!(status, button::Status::Hovered).then(|| DARK_825.into()),
                border: Border { radius: 4.0.into(), ..Border::default() },
                ..button::Style::default()
            });
        let top = row![w::tip(faq, "Check the Latest Status"), space::horizontal(), w::close_button(Message::Close, false)].padding(10);
        let explanation = container(image(icons::vrchat_chatbox_translator_transcription()).width(280)).align_right(Fill).padding([4, 10]);
        let content = column![top, container(middle).center_x(Fill).height(Fill).align_y(Alignment::Center), explanation];
        mouse_area(content).on_press(Message::Drag).into()
    }

    /// DownloadModelsContainer.jsx: weights downloading at start-up.
    fn downloads(&self) -> Option<Element<'_, Message>> {
        let env = &self.env;
        let mut rows = Vec::new();
        for (kind, label) in [("ctranslate2_weight", "Translation"), ("whisper_weight", "Transcription")] {
            for (id, state) in env.store.get(kind).as_object().into_iter().flatten() {
                let Some(progress) = state.get("progress").and_then(|p| p.as_f64()) else { continue };
                let t = (progress / 5.0).floor() as f32 * 5.0 / 100.0;
                let color = Color::from_rgb(
                    (242.0 + (72.0 - 242.0) * t) / 255.0,
                    (242.0 + (164.0 - 242.0) * t) / 255.0,
                    (242.0 + (149.0 - 242.0) * t) / 255.0,
                );
                rows.push(
                    column![
                        progress_bar(0.0..=100.0, progress as f32).length(300).girth(4).style(move |_| progress_bar::Style {
                            background: DARK_800.into(),
                            bar: color.into(),
                            border: Border { radius: 2.0.into(), ..Border::default() },
                        }),
                        text(format!("{label}: {id}: {}%", progress.round())).size(12).color(DARK_400),
                    ]
                    .spacing(4)
                    .into(),
                );
            }
        }
        if rows.is_empty() {
            return None;
        }
        Some(
            column![image(icons::vrct_now_downloading()).width(160), column(rows).spacing(10)]
                .spacing(16)
                .align_x(Alignment::Center)
                .into(),
        )
    }

    // ------------------------------------------------------------------------------- config page

    /// ConfigPage.jsx: sidebar, the tab's settings, the go-back bar, the search bar.
    fn config_page(&self) -> Element<'_, Message> {
        let env = &self.env;
        let compact = env.ui.is_break_point && !self.sidebar_hovered;
        let tab_button = |tab: &'static str| -> Element<'_, Message> {
            let selected = env.ui.config_tab == tab;
            let label = match tab {
                "supporters" => "Supporters".to_string(),
                "about_vrct" => "About VRCT".to_string(),
                _ => env.t(&format!("config_page.side_menu_labels.{tab}")),
            };
            let color = if selected { PRIMARY_200 } else { DARK_400 };
            let icon: Element<'_, Message> = match tab {
                "about_vrct" => image(icons::chato_white_square()).width(16).into(),
                _ => w::icon(tab_icon(tab), 18.0, if tab == "supporters" { SUPPORTERS_CROWN } else { color }).into(),
            };
            let mut content = row![container(icon).center(24)].spacing(4).align_y(Alignment::Center);
            if !compact {
                content = content.push(text(label).size(12).color(if selected { PRIMARY_200 } else { TEXT }).wrapping(iced::widget::text::Wrapping::None));
            }
            let indicator = container(space().width(2).height(20)).style(background(if selected { PRIMARY_300 } else { Color::TRANSPARENT }, 1.0));
            row![indicator, button(content).padding([6, 6]).width(Fill).on_press_maybe((!selected).then_some(Message::Tab(tab))).style(
                |_, status| button::Style {
                    background: matches!(status, button::Status::Hovered).then(|| DARK_800.into()),
                    text_color: TEXT,
                    ..button::Style::default()
                }
            )]
            .align_y(Alignment::Center)
            .into()
        };
        let sidebar = column![
            space().height(size::CONFIG_CONTENT_TOP),
            column(TABS.into_iter().map(tab_button)).spacing(1),
            column(SEPARATED_TABS.into_iter().map(tab_button)).spacing(1).padding(iced::Padding { top: 8.0, ..Default::default() }),
            space::vertical(),
            self.version_label(compact),
        ]
        .padding(iced::Padding { bottom: 8.0, ..Default::default() })
        .width(if env.ui.is_break_point && !self.sidebar_hovered { size::CONFIG_SIDEBAR_COMPACT } else { size::CONFIG_SIDEBAR });
        let sidebar = mouse_area(sidebar).on_enter(Message::SidebarHover(true)).on_exit(Message::SidebarHover(false));

        let tab = env.ui.config_tab;
        let content = w::scroll(container(self.tab_view(tab)).padding(iced::Padding { top: 0.0, right: 20.0, bottom: 160.0, left: 6.0 }))
            .id(CONTENT_ID)
            .height(Fill);
        let content = column![space().height(size::CONFIG_CONTENT_TOP), content].width(Fill);
        let page = row![sidebar, content];
        stack![page, go_back_bar(env), self.search_bar()].into()
    }

    /// VersionLabel.jsx: `v<version>` (+ Beta / CUDA / AMD), click copies it.
    fn version_label(&self, compact: bool) -> Element<'_, Message> {
        let env = &self.env;
        let version = env.store.str("version");
        let gpu = match env.store.str("compute_mode").as_str() {
            "cuda" => Some("CUDA"),
            "amd" => Some("AMD"),
            _ => None,
        };
        let beta = version.to_lowercase().contains("beta");
        let badge = |label: &'static str| container(text(label).size(9).color(DARK_300)).padding([1, 3]).style(background(DARK_800, 2.0));
        let label: Element<'_, Message> = if compact {
            let mut col = column![text(format!("v{}", version.split('-').next().unwrap_or(""))).size(9).color(DARK_500)].spacing(2).align_x(Alignment::Center);
            if beta {
                col = col.push(badge("Beta"));
            }
            if let Some(gpu) = gpu {
                col = col.push(badge(gpu));
            }
            col.into()
        } else {
            let copied = self.copied_until.is_some();
            let label = match gpu {
                Some(gpu) => format!("v{version} {gpu}"),
                None => format!("v{version}"),
            };
            let mark = if copied { w::icon(icons::check_mark(), 12.0, PRIMARY_400) } else { w::icon(icons::copy(), 12.0, DARK_600) };
            button(row![text(label).size(11).color(DARK_500), mark].spacing(6).align_y(Alignment::Center))
                .padding([4, 8])
                .on_press(Message::CopyVersion)
                .style(|_, status| button::Style {
                    background: matches!(status, button::Status::Hovered).then(|| DARK_850.into()),
                    border: Border { radius: 4.0.into(), ..Border::default() },
                    ..button::Style::default()
                })
                .into()
        };
        container(label).center_x(Fill).into()
    }

    /// SearchBar.jsx: a box over the sidebar, the hits under it.
    fn search_bar(&self) -> Element<'_, Message> {
        let env = &self.env;
        let width = if env.ui.is_break_point { 120.0 } else { 240.0 };
        let input = text_input(&env.t("config_page.search.placeholder"), &self.search.query)
            .on_input(Message::Query)
            .on_submit(Message::Pick(self.search.selected))
            .font(theme::font())
            .size(12.5)
            .padding([5, 0])
            .style(|_, _| text_input::Style {
                background: Color::TRANSPARENT.into(),
                border: Border::default(),
                icon: DARK_550,
                placeholder: DARK_600,
                value: TEXT,
                selection: PRIMARY_600_44,
            });
        let mut field = row![w::icon(icons::search(), 15.0, DARK_550), input].spacing(7).align_y(Alignment::Center);
        if !self.search.query.is_empty() {
            field = field.push(w::flat_button(w::icon(icons::x_mark(), 12.0, DARK_500), Some(Message::Query(String::new()))).padding(2));
        }
        let field = container(field).padding([0, 8]).height(28).width(width).align_y(Alignment::Center).style(|_| iced::widget::container::Style {
            background: Some(DARK_875.into()),
            border: Border { radius: 6.0.into(), width: 1.0, color: DARK_750 },
            ..Default::default()
        });
        let mut layer = column![field].spacing(4);
        if !self.search.query.trim().is_empty() {
            let results = self.search.results();
            let list: Element<'_, Message> = if results.is_empty() {
                container(text(env.t("config_page.search.no_results")).size(12).color(DARK_500)).padding(12).into()
            } else {
                let items = results.into_iter().enumerate().map(|(i, entry)| {
                    let selected = i == self.search.selected;
                    let tab_label = env.t(&format!("config_page.side_menu_labels.{}", entry.tab));
                    let mut head = row![
                        container(text(tab_label).size(10).color(DARK_300)).padding([1, 4]).style(background(DARK_750, 3.0)),
                        text(entry.label.clone()).size(13),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center);
                    if let Some((_, needs)) = entry.prereq {
                        head = head.push(container(text(format!("要: {needs}")).size(10).color(WARNING)).padding([1, 4]).style(background(DARK_800, 3.0)));
                    }
                    let mut body = column![head].spacing(2);
                    if !entry.desc.is_empty() {
                        body = body.push(text(entry.desc.clone()).size(11).color(DARK_500).wrapping(iced::widget::text::Wrapping::None));
                    }
                    button(body)
                        .width(Fill)
                        .padding([6, 10])
                        .on_press(Message::Pick(i))
                        .style(move |_, status| button::Style {
                            background: (selected || matches!(status, button::Status::Hovered)).then(|| DARK_800.into()),
                            text_color: TEXT,
                            ..button::Style::default()
                        })
                        .into()
                });
                w::scroll(column(items)).height(Length::Shrink).into()
            };
            layer = layer.push(container(list).width(360).max_height(320).style(|_| iced::widget::container::Style {
                background: Some(DARK_875.into()),
                border: Border { radius: 6.0.into(), width: 1.0, color: DARK_700 },
                ..Default::default()
            }));
        }
        container(opaque(layer)).padding(iced::Padding { top: 28.0, left: 16.0, ..Default::default() }).into()
    }

    // ------------------------------------------------------------------------------- modal, snackbar

    /// ModalController.jsx: a config tab over the pages.
    fn modal(&self, tab: &'static str) -> Element<'_, Message> {
        let header = row![space::horizontal(), w::close_button(Message::CloseModal, false)];
        let card = container(column![header, w::scroll(self.tab_view(tab))].spacing(4))
            .padding(12)
            .max_width(720)
            .style(background(DARK_888, 8.0));
        container(card).center(Fill).padding(24).style(background(DARK_1000_AA, 0.0)).into()
    }

    /// SnackbarController.jsx: notices at the bottom left.
    // shortcut: no drop shadows here, tiny-skia left the shadow behind when a notice closed (iced 0.14 damage tracking); retry on an iced upgrade
    fn snackbar(&self) -> Element<'_, Message> {
        let toasts = self.toasts.iter().map(|toast| {
            let notice = &toast.notice;
            let icon = match notice.kind {
                NoticeKind::Success => w::icon(icons::check_mark(), 20.0, PRIMARY_400),
                NoticeKind::Warning => w::icon(icons::warning(), 24.0, WARNING),
                NoticeKind::Error => w::icon(icons::error(), 24.0, ERROR),
            };
            let mut message = column![text(notice.message.clone())].spacing(6);
            if let Some(link) = &notice.link {
                message = message.push(w::link_button(link.clone(), Message::OpenUrl(link.clone())));
            }
            let content = row![icon, container(message).width(Fill), w::close_button(Message::CloseNotice(toast.id), true)]
                .spacing(12)
                .align_y(Alignment::Center);
            container(content).padding([12, 16]).width(Length::Fixed(380.0)).style(|_| iced::widget::container::Style {
                background: Some(DARK_850.into()),
                text_color: Some(TEXT),
                border: Border { radius: 8.0.into(), width: 1.0, color: DARK_750 },
                ..Default::default()
            })
            .into()
        });
        container(column(toasts).spacing(8)).align_bottom(Fill).padding(16).into()
    }
}

fn tab_icon(tab: &str) -> iced::widget::svg::Handle {
    match tab {
        "device" => icons::mic(),
        "appearance" => icons::palette(),
        "translation" => icons::translation(),
        "transcription" => icons::graphic_eq(),
        "models" => icons::open_folder(),
        "others" => icons::discover_tune(),
        "hotkeys" => icons::keyboard_alt(),
        "advanced_settings" => icons::code_blocks(),
        _ => icons::crown(),
    }
}

/// `v<version>` (+ the GPU) as VersionLabel.jsx copies it.
pub fn version_text(env: &Env) -> String {
    let version = env.store.str("version");
    match env.store.str("compute_mode").as_str() {
        "cuda" => format!("{version} CUDA"),
        "amd" => format!("{version} AMD"),
        _ => version,
    }
}

/// WindowTitleBar.jsx: logo (drag area), minimize, maximize, close.
fn title_bar<'a>() -> Element<'a, Message> {
    let control = |handle, width: f32, message, close: bool| {
        button(container(w::icon(handle, width, DARK_450).height(Fill)).center(Fill))
            .width(28)
            .height(Fill)
            .padding(0)
            .on_press(message)
            .style(move |_, status| button::Style {
                background: match status {
                    button::Status::Hovered => Some(if close { ERROR } else { DARK_800 }.into()),
                    button::Status::Pressed => Some(if close { ERROR_ACTIVE } else { DARK_950 }.into()),
                    _ => None,
                },
                ..button::Style::default()
            })
    };
    let logo = mouse_area(container(w::icon(icons::vrct(), 40.0, DARK_800).height(Fill)).padding(iced::Padding { left: 10.0, ..Default::default() }).width(Fill).height(Fill))
        .on_press(Message::Drag)
        .on_double_click(Message::ToggleMaximize);
    container(row![
        logo,
        control(icons::line(), 18.0, Message::Minimize, false),
        control(icons::square(), 12.0, Message::ToggleMaximize, false),
        control(icons::cancel(), 18.0, Message::Close, true),
    ])
    .height(size::TITLE_BAR)
    .padding(iced::Padding { top: 4.0, ..Default::default() })
    .style(background(DARK_900, 0.0))
    .into()
}

/// Topbar.jsx: the strip at the top that goes back to the main page.
fn go_back_bar(env: &Env) -> Element<'_, Message> {
    let label = row![w::icon(icons::arrow_left(), 20.0, DARK_600), text(env.t("common.go_back_button_label")).size(size::LABEL).color(DARK_650)]
        .spacing(8)
        .align_y(Alignment::Center);
    let tab = button(label).padding([6, 14]).on_press(Message::GoBack).style(|_, status| button::Style {
        background: Some(if matches!(status, button::Status::Hovered) { DARK_800 } else { DARK_850 }.into()),
        border: Border { radius: iced::border::Radius { bottom_left: 12.0, ..Default::default() }, ..Border::default() },
        ..button::Style::default()
    });
    let strip = mouse_area(container(space().height(10).width(Fill)).style(background(DARK_850, 0.0)))
        .on_press(Message::GoBack)
        .interaction(mouse::Interaction::Pointer);
    column![strip, container(tab).align_right(Fill)].into()
}

/// UpdatingComponent.jsx.
fn updating(env: &Env) -> Element<'_, Message> {
    container(column![image(icons::chato_white()).width(80), w::spinner(40.0), text(env.t("main_page.updating"))].spacing(16).align_x(Alignment::Center))
        .center(Fill)
        .into()
}

/// 4 px edges and corners that resize the undecorated window.
fn resize_edges<'a>() -> Element<'a, Message> {
    use window::Direction::*;
    const EDGE: f32 = 4.0;
    let zone = |direction, interaction, width: Length, height: Length| -> Element<'a, Message> {
        mouse_area(space().width(width).height(height)).on_press(Message::Resize(direction)).interaction(interaction).into()
    };
    let (h, v) = (mouse::Interaction::ResizingHorizontally, mouse::Interaction::ResizingVertically);
    let (up, down) = (mouse::Interaction::ResizingDiagonallyUp, mouse::Interaction::ResizingDiagonallyDown);
    let e = Length::Fixed(EDGE);
    column![
        row![zone(NorthWest, down, e, e), zone(North, v, Fill, e), zone(NorthEast, up, e, e)],
        row![zone(West, h, e, Fill), space().width(Fill).height(Fill), zone(East, h, e, Fill)].height(Fill),
        row![zone(SouthWest, up, e, e), zone(South, v, Fill, e), zone(SouthEast, down, e, e)],
    ]
    .into()
}
