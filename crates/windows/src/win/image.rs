//! Between Windows bitmaps and PNG.

use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP,
};

/// About two 8K screens. Larger pictures aren't recorded.
const MAX_PIXELS: u64 = 64_000_000;
const HEADER: usize = std::mem::size_of::<BITMAPINFOHEADER>();

/// Frees the bitmap when dropped.
pub struct Bitmap(pub HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: whoever builds this owns the handle.
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}

/// RGBA rows from the top, whatever layout the bitmap has.
pub fn pixels(bitmap: HBITMAP) -> Option<(Vec<u8>, (u32, u32))> {
    let mut info = BITMAP::default();
    // SAFETY: the buffers passed are as large as the sizes given.
    unsafe {
        let got = GetObjectW(bitmap.into(), std::mem::size_of::<BITMAP>() as i32, Some((&raw mut info).cast()));
        let (width, height) = (info.bmWidth, info.bmHeight.checked_abs()?);
        if got == 0 || width <= 0 || height <= 0 || width as u64 * height as u64 > MAX_PIXELS {
            return None;
        }
        let mut data = vec![0u8; width as usize * height as usize * 4];
        let mut layout = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: HEADER as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let screen = GetDC(None);
        let rows =
            GetDIBits(screen, bitmap, 0, height as u32, Some(data.as_mut_ptr().cast()), &mut layout, DIB_RGB_COLORS);
        ReleaseDC(None, screen);
        if rows != height {
            return None;
        }
        for p in data.chunks_exact_mut(4) {
            p.swap(0, 2);
        }
        Some((data, (width as u32, height as u32)))
    }
}

/// Shell icons come with colours multiplied by alpha, and old ones with no alpha at all.
pub fn restore_alpha(rgba: &mut [u8]) {
    if rgba.chunks_exact(4).all(|p| p[3] == 0) {
        return make_opaque(rgba);
    }
    for p in rgba.chunks_exact_mut(4) {
        let alpha = u32::from(p[3]);
        if alpha > 0 && alpha < 255 {
            for c in &mut p[..3] {
                *c = (u32::from(*c) * 255 / alpha).min(255) as u8;
            }
        }
    }
}

/// The size of a small icon drawn in the middle of a much larger square, alone or in a thin frame.
/// None for an icon that fills its square. A wrong guess costs only sharpness.
pub fn small_inside(rgba: &[u8], (width, height): (u32, u32)) -> Option<u32> {
    if width != height || width < 24 {
        return None;
    }
    let size = width as usize;
    let drawn = |x: usize, y: usize| rgba[(y * size + x) * 4 + 3] > 8;
    // Square rings, from the edge inwards.
    let ring = |inset: usize| {
        let far = size - 1 - inset;
        (inset..=far).any(|n| drawn(n, inset) || drawn(n, far) || drawn(inset, n) || drawn(far, n))
    };
    let rings: Vec<bool> = (0..size / 2).map(ring).collect();
    // The picture starts at the first drawn ring past the edge, where a frame would be.
    let edge = size / 8;
    let picture = edge + rings[edge..].iter().position(|&r| r)?;
    let real = size - 2 * picture;
    // Between the two there must be clear space, and the picture must be far smaller than the square.
    let gap = rings[..picture].iter().rev().take_while(|&&r| !r).count();
    (gap >= 2 && real * 4 <= size * 3).then_some(real as u32)
}

pub fn make_opaque(rgba: &mut [u8]) {
    rgba.chunks_exact_mut(4).for_each(|p| p[3] = 255);
}

pub fn encode(rgba: &[u8], (width, height): (u32, u32)) -> Option<Vec<u8>> {
    let mut out = vec![];
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(rgba).ok()?;
    writer.finish().ok()?;
    Some(out)
}

pub fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    let reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().ok()?;
    let (w, h) = reader.info().size();
    (u64::from(w) * u64::from(h) <= MAX_PIXELS).then_some((w, h))
}

/// The picture as `CF_DIB` data, for programs that don't read PNG.
pub fn png_to_dib(png: &[u8]) -> Option<Vec<u8>> {
    png_size(png)?;
    let limits = png::Limits { bytes: MAX_PIXELS as usize * 8 };
    let mut decoder = png::Decoder::new_with_limits(std::io::Cursor::new(png), limits);
    decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let mut data = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut data).ok()?;
    let samples = frame.color_type.samples();
    let (width, height) = (frame.width as usize, frame.height as usize);

    let mut dib = Vec::with_capacity(HEADER + width * height * 4);
    dib.extend((HEADER as u32).to_le_bytes());
    dib.extend((width as i32).to_le_bytes());
    dib.extend((height as i32).to_le_bytes());
    dib.extend(1u16.to_le_bytes());
    dib.extend(32u16.to_le_bytes());
    dib.extend([0; 24]);
    // Rows go from the bottom up. Transparency becomes white, as this format has no agreed alpha.
    for row in data[..frame.buffer_size()].chunks_exact(frame.line_size).rev() {
        for p in row[..width * samples].chunks_exact(samples) {
            let (rgb, alpha) = match p {
                [g, a] => ([*g; 3], *a),
                [r, g, b, a] => ([*r, *g, *b], *a),
                _ => return None,
            };
            let over_white = |c: u8| ((u32::from(c) * u32::from(alpha) + 255 * (255 - u32::from(alpha))) / 255) as u8;
            dib.extend([over_white(rgb[2]), over_white(rgb[1]), over_white(rgb[0]), 0]);
        }
    }
    Some(dib)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_becomes_a_bottom_up_dib() {
        // Red over a half-transparent black pixel.
        let png = encode(&[255, 0, 0, 255, 0, 0, 0, 127], (1, 2)).unwrap();
        assert_eq!(png_size(&png), Some((1, 2)));
        let dib = png_to_dib(&png).unwrap();
        assert_eq!(dib.len(), HEADER + 8);
        assert_eq!(dib[HEADER..], [128, 128, 128, 0, 0, 0, 255, 0]);
        assert_eq!(png_to_dib(b"not a png"), None);
    }

    #[test]
    fn a_small_icon_in_a_frame_is_noticed() {
        // A square of `side` in the middle of 64, with or without a frame one pixel from the edge.
        let icon = |side: usize, frame: bool| -> Vec<u8> {
            let inside = |n: usize, side: usize| n >= (64 - side) / 2 && n < (64 + side) / 2;
            let at = |x: usize, y: usize| {
                let square = inside(x, side) && inside(y, side);
                let border = inside(x, 62) && inside(y, 62) && !(inside(x, 60) && inside(y, 60));
                if square || (frame && border) { [9, 9, 9, 255] } else { [0; 4] }
            };
            (0..64 * 64).flat_map(|n| at(n % 64, n / 64)).collect()
        };
        let check = |side, frame| small_inside(&icon(side, frame), (64, 64));
        assert_eq!(check(32, true), Some(32));
        assert_eq!(check(16, true), Some(16));
        assert_eq!(check(32, false), Some(32));
        assert_eq!(check(48, true), Some(48));
        assert_eq!(check(56, false), None);
        assert_eq!(check(64, false), None);
        assert_eq!(check(0, false), None);
    }

    #[test]
    fn alpha_is_restored() {
        let mut half = [64, 0, 0, 128];
        restore_alpha(&mut half);
        assert_eq!(half, [127, 0, 0, 128]);
        let mut none = [9, 9, 9, 0];
        restore_alpha(&mut none);
        assert_eq!(none, [9, 9, 9, 255]);
    }
}
