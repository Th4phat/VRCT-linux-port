//! Colours, sizes and the font, from src-ui/views/app/_index_css/variables.css and the *.module.scss.
//!
//! Sizes are logical pixels at 100 % UI scaling, where the React UI's 1rem = 10px (root.css 62.5 %):
//! `1.4rem` is `14.0`. The Appearance tab's UI scaling is applied to the whole window through the
//! application's scale factor (UiSizeController.jsx scales the root font size the same way), so pages
//! never multiply sizes themselves.
use iced::{Color, Font};
use std::sync::RwLock;

macro_rules! colors {
    ($($name:ident = $r:literal, $g:literal, $b:literal;)*) => {
        $(pub const $name: Color = Color::from_rgb8($r, $g, $b);)*
    };
}

colors! {
    PRIMARY_100 = 0xb7, 0xde, 0xd8; PRIMARY_150 = 0xa1, 0xd4, 0xcc; PRIMARY_200 = 0x8a, 0xca, 0xc0;
    PRIMARY_250 = 0x76, 0xbf, 0xb4; PRIMARY_300 = 0x61, 0xb4, 0xa7; PRIMARY_350 = 0x55, 0xac, 0x9e;
    PRIMARY_400 = 0x48, 0xa4, 0x95; PRIMARY_450 = 0x42, 0x9c, 0x8c; PRIMARY_500 = 0x3b, 0x94, 0x83;
    PRIMARY_550 = 0x39, 0x8e, 0x7d; PRIMARY_600 = 0x36, 0x87, 0x77; PRIMARY_650 = 0x34, 0x7f, 0x6f;
    PRIMARY_700 = 0x31, 0x77, 0x67; PRIMARY_750 = 0x2f, 0x6f, 0x60; PRIMARY_800 = 0x2c, 0x67, 0x59;
    PRIMARY_900 = 0x21, 0x4b, 0x3f;
    SENT_400 = 0x61, 0x97, 0xb4; RECEIVED_300 = 0xa8, 0x61, 0xb4;
    ERROR = 0xbb, 0x44, 0x48; ERROR_ACTIVE = 0x9c, 0x39, 0x38;
    WARNING = 0xcb, 0x94, 0x4f; WARNING_BG = 0xcf, 0x7b, 0x1b;
    TEXT = 0xf2, 0xf2, 0xf2;
    DARK_100 = 0xf5, 0xf7, 0xfb; DARK_200 = 0xf1, 0xf2, 0xf6; DARK_300 = 0xe9, 0xea, 0xee;
    DARK_350 = 0xd8, 0xd9, 0xdd; DARK_400 = 0xc7, 0xc8, 0xcc; DARK_450 = 0xb8, 0xb9, 0xbd;
    DARK_500 = 0xa9, 0xaa, 0xae; DARK_550 = 0x94, 0x95, 0x99; DARK_600 = 0x7f, 0x80, 0x84;
    DARK_650 = 0x75, 0x76, 0x7a; DARK_700 = 0x6a, 0x6c, 0x6f; DARK_725 = 0x63, 0x64, 0x67;
    DARK_750 = 0x5b, 0x5c, 0x5f; DARK_775 = 0x53, 0x54, 0x57; DARK_800 = 0x4b, 0x4c, 0x4f;
    DARK_825 = 0x43, 0x44, 0x47; DARK_850 = 0x3a, 0x3b, 0x3e; DARK_863 = 0x36, 0x37, 0x3a;
    DARK_875 = 0x32, 0x33, 0x36; DARK_888 = 0x2e, 0x2f, 0x32; DARK_900 = 0x29, 0x2a, 0x2d;
    DARK_925 = 0x24, 0x25, 0x28; DARK_950 = 0x1f, 0x20, 0x22; DARK_975 = 0x1a, 0x1b, 0x1d;
    DARK_1000 = 0x15, 0x15, 0x17;
    SUPPORTERS_FUWA = 0x57, 0x88, 0xa2; SUPPORTERS_CROWN = 0xf0, 0xcb, 0x55;
}

/// `--primary_600_color_44`
pub const PRIMARY_600_44: Color = Color::from_rgba8(0x36, 0x87, 0x77, 0x44 as f32 / 255.0);
/// `--dark_1000_color_aa` (modal backdrop)
pub const DARK_1000_AA: Color = Color::from_rgba8(0x15, 0x15, 0x17, 0xaa as f32 / 255.0);
/// `--success_bc_color`
pub const SUCCESS: Color = PRIMARY_600;
/// Brand colour as the React UI writes it in messages (ui_configs.js brand_color_hex).
pub const BRAND_HEX: &str = "#48A495";

/// Font sizes (rem x 10).
pub mod size {
    /// A setting's label (LabelComponent .label)
    pub const LABEL: f32 = 16.0;
    /// A setting's description, small print
    pub const DESC: f32 = 12.0;
    /// Inputs, dropdowns, buttons
    pub const BODY: f32 = 14.0;
    /// Section headings (SectionLabelComponent)
    pub const SECTION: f32 = 20.0;
    /// Corner radius of inputs and buttons (0.4rem)
    pub const RADIUS: f32 = 4.0;
    /// Padding of a setting row (Templates .container: 2rem)
    pub const ROW_PADDING: f32 = 20.0;
    /// Height of the title bar (--title_bar_height + its 0.4rem top margin)
    pub const TITLE_BAR: f32 = 24.0;
    /// The config page's sidebar width, open and compact (SidebarSection: 12.8rem / 4rem)
    pub const CONFIG_SIDEBAR: f32 = 128.0;
    pub const CONFIG_SIDEBAR_COMPACT: f32 = 40.0;
    /// Space above the config page's content (--config_page_content_padding_top)
    pub const CONFIG_CONTENT_TOP: f32 = 80.0;
    /// The main page's top bar (--main_page_topbar_height)
    pub const MAIN_TOPBAR: f32 = 48.0;
    /// Window width at or below which layouts go compact (useWindow.js: 800 x UI scaling)
    pub const BREAK_POINT: f32 = 800.0;
}

static FONT: RwLock<Font> = RwLock::new(Font::DEFAULT);

/// The font every text in the UI uses: the Appearance tab's font family (FontFamilyController.jsx).
/// A family that is not installed (the default "Yu Gothic UI" on Linux) falls back to sans-serif.
pub fn font() -> Font {
    *FONT.read().unwrap_or_else(|e| e.into_inner())
}

/// Set by the shell when `font_family` changes. The name is leaked once per family chosen.
pub fn set_font_family(name: &str) {
    let current = font();
    if matches!(current.family, iced::font::Family::Name(n) if n == name) {
        return;
    }
    let font = if name.is_empty() { Font::DEFAULT } else { Font::with_name(Box::leak(name.to_string().into_boxed_str())) };
    *FONT.write().unwrap_or_else(|e| e.into_inner()) = font;
}

/// The same font, bold.
pub fn font_bold() -> Font {
    Font { weight: iced::font::Weight::Bold, ..font() }
}

/// The iced theme the shell runs with; widgets without their own style take these colours.
pub fn iced_theme() -> iced::Theme {
    iced::Theme::custom(
        "VRCT".to_string(),
        iced::theme::Palette { background: DARK_888, text: TEXT, primary: PRIMARY_400, success: SUCCESS, warning: WARNING, danger: ERROR },
    )
}

/// The families of the installed fonts, sorted case-insensitively (the Tauri command get_font_list,
/// with the font database iced already loaded instead of font-kit).
pub fn font_families() -> Vec<String> {
    let mut system = iced::advanced::graphics::text::font_system().write().unwrap_or_else(|e| e.into_inner());
    let mut families: Vec<String> =
        system.raw().db().faces().flat_map(|face| face.families.iter().map(|(name, _)| name.clone())).collect();
    families.sort_by_key(|name| name.to_lowercase());
    families.dedup();
    families
}
