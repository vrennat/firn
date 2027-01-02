//! The picture of a note, made small enough to send.
use std::io::Cursor;

/// The longer side of the picture that is sent.
const LONGEST: usize = 1280;
/// The receiver takes no more.
const MOST: usize = 2 << 20;

/// Averages blocks of `n` by `n` pixels and leaves out transparency.
fn shrink(rgba: &[u8], [w, h]: [usize; 2], n: usize) -> (Vec<u8>, [usize; 2]) {
    let size = [w / n, h / n];
    let mut out = Vec::with_capacity(size[0] * size[1] * 3);
    for y in 0..size[1] {
        for x in 0..size[0] {
            for c in 0..3 {
                let sum: usize = (0..n * n)
                    .map(|i| {
                        let at = ((y * n + i / n) * w + x * n + i % n) * 4 + c;
                        usize::from(rgba[at])
                    })
                    .sum();
                out.push((sum / (n * n)) as u8);
            }
        }
    }
    (out, size)
}

/// Reads the picture written for a note and packs it again without any of
/// the file's other contents. None if there is no such picture.
pub(super) fn small(png: &[u8]) -> Option<Vec<u8>> {
    let mut decoder = png::Decoder::new(Cursor::new(png));
    decoder.set_limits(png::Limits { bytes: 256 << 20 });
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    let full = [info.width as usize, info.height as usize];
    let mut rgba = vec![0; reader.output_buffer_size()?];
    reader.next_frame(&mut rgba).ok()?;
    let first = full[0].max(full[1]).div_ceil(LONGEST).max(1);
    for n in first..first + 4 {
        let (rgb, [w, h]) = shrink(&rgba, full, n);
        if w == 0 || h == 0 {
            return None;
        }
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, w as u32, h as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().ok()?.write_image_data(&rgb).ok()?;
        if out.len() <= MOST {
            return Some(out);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: u32, h: u32, noise: bool) -> Vec<u8> {
        let mut seed = 1_u32;
        let rgba: Vec<_> = (0..w * h)
            .flat_map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let v = if noise {
                    (seed >> 24) as u8
                } else {
                    (i % w / 8) as u8
                };
                [v, v / 2, 255 - v, 9]
            })
            .collect();
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder
            .add_text_chunk("Path".into(), "SECRET".into())
            .unwrap();
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&rgba).unwrap();
        drop(writer);
        out
    }

    #[test]
    fn a_picture_fits_the_receiver_and_loses_its_other_contents() {
        for (w, h, noise) in [
            (960, 540, false),
            (2560, 1440, false),
            (1920, 1080, true),
            (3840, 2160, true),
        ] {
            let small = small(&picture(w, h, noise)).unwrap();
            assert!(small.len() <= MOST, "{w}x{h}: {}", small.len());
            assert!(!small.windows(6).any(|w| w == b"SECRET"));
            let reader = png::Decoder::new(Cursor::new(&small)).read_info().unwrap();
            let info = reader.info();
            assert!(info.width <= 1280 && info.height <= 1280);
            assert_eq!(info.color_type, png::ColorType::Rgb);
            // The receiver looks for a header and an end without extras.
            assert!(small.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"));
            assert!(small.ends_with(b"\0\0\0\0IEND\xaeB`\x82"));
        }
        assert!(small(b"SECRET").is_none());
        assert!(small(&[]).is_none());
    }
}
