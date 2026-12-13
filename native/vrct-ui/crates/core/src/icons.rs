//! The React UI's assets (src-ui/views/assets), read in at compile time by path, not copied.
//!
//! `icons::mic()` gives an [`svg::Handle`]; colour it with [`crate::widget::icon`] (the SVGs use
//! `fill: currentColor` in the React UI). Images used by a single page (about_vrct/, supporters/) are
//! included by that page's crate: `image::Handle::from_bytes(&include_bytes!(...)[..])`.
use iced::widget::{image, svg};
use std::sync::LazyLock;

macro_rules! svgs {
    ($($name:ident = $file:literal;)*) => {$(
        pub fn $name() -> svg::Handle {
            static HANDLE: LazyLock<svg::Handle> =
                LazyLock::new(|| svg::Handle::from_memory(&include_bytes!(concat!("../../../../../src-ui/views/assets/", $file))[..]));
            HANDLE.clone()
        }
    )*};
}

/// `$width`: four times the widest the UI draws it. The pixels are kept at most that wide: the logo
/// is 3200x850 (11 MB decoded) and drawn 120 wide.
macro_rules! pngs {
    ($($name:ident = $file:literal, $width:literal;)*) => {$(
        pub fn $name() -> image::Handle {
            static HANDLE: LazyLock<image::Handle> =
                LazyLock::new(|| scaled(include_bytes!(concat!("../../../../../src-ui/views/assets/", $file)), $width));
            HANDLE.clone()
        }
    )*};
}

fn scaled(bytes: &'static [u8], max_width: u32) -> image::Handle {
    let Ok(decoded) = ::image::load_from_memory_with_format(bytes, ::image::ImageFormat::Png) else {
        return image::Handle::from_bytes(bytes);
    };
    let mut rgba = decoded.into_rgba8();
    if rgba.width() > max_width {
        // averaged with the alpha multiplied in, so transparent pixels do not darken the edges
        for p in rgba.pixels_mut() {
            let a = u32::from(p[3]);
            (0..3).for_each(|c| p[c] = (u32::from(p[c]) * a / 255) as u8);
        }
        let height = (u64::from(rgba.height()) * u64::from(max_width) / u64::from(rgba.width())).max(1) as u32;
        rgba = ::image::imageops::resize(&rgba, max_width, height, ::image::imageops::FilterType::Triangle);
        for p in rgba.pixels_mut() {
            let a = u32::from(p[3]);
            if a > 0 {
                (0..3).for_each(|c| p[c] = (u32::from(p[c]) * 255 / a).min(255) as u8);
            }
        }
    }
    let (width, height) = rgba.dimensions();
    image::Handle::from_rgba(width, height, rgba.into_raw())
}

svgs! {
    add = "add.svg"; arrow_left = "arrow_left.svg"; cancel = "cancel.svg"; chat_transcribe = "chat_transcribe.svg";
    check_mark = "check_mark.svg"; configuration = "configuration.svg"; copy = "copy.svg"; copy_thin = "copy_thin.svg";
    error = "error.svg"; external_link = "external_link.svg"; foreground = "foreground.svg"; headphones = "headphones.svg";
    help = "help.svg"; line = "line.svg"; lock = "lock.svg"; megaphone = "megaphone.svg"; mic = "mic.svg";
    code_blocks = "mui_code_blocks.svg"; crown = "mui_crown.svg"; discover_tune = "mui_discover_tune.svg";
    document_scanner = "mui_document_scanner.svg"; extension = "mui_extension.svg"; graphic_eq = "mui_graphic_eq.svg";
    head_mounted_device = "mui_head_mounted_device.svg"; keyboard_alt = "mui_keyboard_alt.svg"; language = "mui_language.svg";
    palette = "mui_palette.svg"; narrow_arrow_down = "narrow_arrow_down.svg"; open_folder = "open_folder.svg"; redo = "redo.svg";
    refresh_2 = "refresh_2.svg"; refresh = "refresh.svg"; remove = "remove.svg"; search = "search.svg";
    send_message = "send_message.svg"; square = "square.svg"; translation = "translation.svg"; triangle = "triangle.svg";
    unlock = "unlock.svg"; vrct = "VRCT.svg"; warning = "warning.svg"; x_mark = "x_mark.svg";
}

pngs! {
    chato_icon_fill = "chato_icon_fill.png", 320; chato_white = "chato_white.png", 320;
    chato_white_square = "chato_white_square.png", 112; document = "document.png", 240; swap_icon = "swap_icon.png", 80;
    vrct_logo_for_dark_mode = "vrct_logo_for_dark_mode.png", 480; vrct_now_downloading = "VRCT_now_downloading.png", 640;
    vrct_starting_up = "vrct_starting_up.png", 400;
    vrchat_chatbox_translator_transcription = "vrchat_chatbox_trasnlator_transcription.png", 1120;
}

#[cfg(test)]
mod tests {
    #[test]
    fn large_pictures_are_kept_small() {
        let iced::widget::image::Handle::Rgba { width, height, .. } = super::vrct_logo_for_dark_mode() else { panic!("not decoded") };
        assert_eq!((width, height), (480, 127));
    }
}
