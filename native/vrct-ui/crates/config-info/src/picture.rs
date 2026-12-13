//! PNG decoding for the pictures of these tabs, straight to the size they are drawn at.
//!
//! iced decodes an image handle at its full size and keeps those pixels while it is drawn: 12 MB for
//! the Supporters banner (3520x880) alone. Here each source row is averaged into the output as it
//! streams out of the decoder, so neither the full-size picture nor a resize buffer ever exists.
use iced::widget::image::Handle;
use iced::Size;
use std::io::Cursor;
use std::sync::Arc;
use vrct_ui_core::iced;

/// PNG bytes: one of the React assets (in the binary) or a downloaded supporters picture.
#[derive(Debug, Clone)]
pub enum Png {
    Asset(&'static [u8]),
    Remote(Arc<[u8]>),
}

impl Png {
    fn bytes(&self) -> &[u8] {
        match self {
            Png::Asset(bytes) => bytes,
            Png::Remote(bytes) => bytes,
        }
    }
}

/// A decoded picture and its size in pixels.
#[derive(Debug, Clone)]
pub struct Picture {
    pub handle: Handle,
    pub size: Size,
}

/// Decodes `png` to fit in `max` pixels (aspect kept, never enlarged); `round` makes it a disc.
/// None when the bytes are not a PNG.
pub fn decode(png: &Png, max: Size, round: bool) -> Option<Picture> {
    let bytes = png.bytes();
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    // palette / tRNS to RGB(A), 16 to 8 bit: rows come out as 1 to 4 eight-bit channels
    decoder.set_transformations(png::Transformations::ALPHA | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let (width, height) = (reader.info().width as u64, reader.info().height as u64);
    if reader.info().interlaced {
        // shortcut: interlaced rows come in passes, so iced decodes those at full size; none of the assets is
        return Some(Picture { handle: Handle::from_bytes(bytes.to_vec()), size: Size::new(width as f32, height as f32) });
    }
    let channels = reader.output_color_type().0.samples();
    let scale = (max.width / width as f32).min(max.height / height as f32).min(1.0);
    let out_w = ((width as f32 * scale).round() as u64).clamp(1, width);
    let out_h = ((height as f32 * scale).round() as u64).clamp(1, height);

    let mut out = vec![0u8; (out_w * out_h * 4) as usize];
    // per output column of the current output row: premultiplied r, g, b, the alpha, the pixel count
    let mut sums = vec![[0u64; 5]; out_w as usize];
    let mut out_y = 0;
    let mut y = 0;
    while let Ok(Some(row)) = reader.next_row() {
        let target = y * out_h / height;
        if target != out_y {
            flush(&mut sums, &mut out, out_y, out_w);
            out_y = target;
        }
        for (x, pixel) in row.data().chunks_exact(channels).enumerate() {
            let [r, g, b, a] = match *pixel {
                [v] => [v, v, v, 255],
                [v, a] => [v, v, v, a],
                [r, g, b] => [r, g, b, 255],
                [r, g, b, a] => [r, g, b, a],
                _ => return None,
            };
            let a = u64::from(a);
            let sum = &mut sums[(x as u64 * out_w / width) as usize];
            sum[0] += u64::from(r) * a;
            sum[1] += u64::from(g) * a;
            sum[2] += u64::from(b) * a;
            sum[3] += a;
            sum[4] += 1;
        }
        y += 1;
    }
    flush(&mut sums, &mut out, out_y, out_w);
    if round {
        let radius = out_w.min(out_h) as f32 / 2.0;
        for (i, pixel) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (px, py) = ((i as u64 % out_w) as f32 + 0.5 - out_w as f32 / 2.0, (i as u64 / out_w) as f32 + 0.5 - out_h as f32 / 2.0);
            let coverage = (radius + 0.5 - (px * px + py * py).sqrt()).clamp(0.0, 1.0);
            pixel[3] = (f32::from(pixel[3]) * coverage) as u8;
        }
    }
    Some(Picture { handle: Handle::from_rgba(out_w as u32, out_h as u32, out), size: Size::new(out_w as f32, out_h as f32) })
}

/// Writes the averaged output row `out_y` and clears the sums.
fn flush(sums: &mut [[u64; 5]], out: &mut [u8], out_y: u64, out_w: u64) {
    for (x, sum) in sums.iter_mut().enumerate() {
        let [r, g, b, a, count] = std::mem::take(sum);
        if count == 0 {
            continue;
        }
        let i = ((out_y * out_w + x as u64) * 4) as usize;
        let color = |c: u64| c.checked_div(a).unwrap_or(0) as u8;
        out[i..i + 4].copy_from_slice(&[color(r), color(g), color(b), (a / count) as u8]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32, rgba: &[u8]) -> Png {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(rgba).unwrap();
        Png::Remote(bytes.into())
    }

    fn pixels(picture: &Picture) -> Vec<u8> {
        match &picture.handle {
            Handle::Rgba { pixels, .. } => pixels.to_vec(),
            other => panic!("not decoded: {other:?}"),
        }
    }

    #[test]
    fn rows_are_averaged_down_and_transparency_does_not_darken() {
        // 4x2: left half opaque red / transparent black, right half white
        let red = [255, 0, 0, 255];
        let clear = [0, 0, 0, 0];
        let white = [255, 255, 255, 255];
        let image: Vec<u8> = [red, red, white, white, clear, clear, white, white].concat();
        let picture = decode(&png(4, 2, &image), Size::new(2.0, 10.0), false).unwrap();
        assert_eq!(picture.size, Size::new(2.0, 1.0));
        // red keeps its colour at half alpha (not a dark red), white stays white
        assert_eq!(pixels(&picture), [255, 0, 0, 127, 255, 255, 255, 255]);
    }

    #[test]
    fn small_pictures_are_not_enlarged_and_discs_lose_their_corners() {
        let image = [200u8; 8 * 8 * 4];
        let picture = decode(&png(8, 8, &image), Size::new(40.0, 40.0), true).unwrap();
        assert_eq!(picture.size, Size::new(8.0, 8.0));
        let pixels = pixels(&picture);
        assert_eq!(pixels[3], 0, "corner is cut");
        assert_eq!(pixels[(4 * 8 + 4) * 4 + 3], 200, "middle stays");
        assert!(decode(&Png::Asset(b"not a png"), Size::new(1.0, 1.0), false).is_none());
    }
}
