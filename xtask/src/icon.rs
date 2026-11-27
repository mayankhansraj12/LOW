//! The app icon: one 1024 x 1024 PNG to an `.icns` holding the ten images `iconutil`
//! writes for a full `.iconset` (16, 32, 128, 256 and 512 points at 1x and 2x). Smaller
//! sizes are averaged down from the large one, so there is one file to maintain.

use icns::{IconFamily, IconType, Image, PixelFormat};
use std::io::Cursor;

/// The source image, relative to the repository root. Without it the app has no icon
/// and macOS shows the generic one.
pub const SOURCE: &str = "apps/macos/Support/AppIcon.png";

/// Width and height of the source image, in pixels.
pub const SOURCE_SIZE: u32 = 1024;

/// Each image in the `.icns`, with its size in pixels: the set `iconutil` writes, so
/// Finder, the Dock and Spotlight each find the size they draw.
pub const IMAGES: [(IconType, u32); 10] = [
    (IconType::RGBA32_16x16_ARGB, 16),    // ic04: 16 pt
    (IconType::RGBA32_16x16_2x_ARGB, 32), // ic05: 32 pt
    (IconType::RGBA32_16x16_2x, 32),      // ic11: 16 pt @2x
    (IconType::RGBA32_32x32_2x, 64),      // ic12: 32 pt @2x
    (IconType::RGBA32_128x128, 128),      // ic07
    (IconType::RGBA32_128x128_2x, 256),   // ic13
    (IconType::RGBA32_256x256, 256),      // ic08
    (IconType::RGBA32_256x256_2x, 512),   // ic14
    (IconType::RGBA32_512x512, 512),      // ic09
    (IconType::RGBA32_512x512_2x, 1024),  // ic10
];

/// The `.icns` for a 1024 x 1024 PNG.
pub fn icns_from_png(png: &[u8]) -> Result<Vec<u8>, String> {
    let image = Image::read_png(Cursor::new(png)).map_err(|e| format!("not a PNG image: {e}"))?;
    if (image.width(), image.height()) != (SOURCE_SIZE, SOURCE_SIZE) {
        return Err(format!(
            "the icon must be {SOURCE_SIZE} x {SOURCE_SIZE} pixels, not {} x {}",
            image.width(),
            image.height()
        ));
    }
    let rgba = image.convert_to(PixelFormat::RGBA).into_data().into_vec();
    let mut size = SOURCE_SIZE;
    let mut levels = vec![(size, rgba)];
    while size > 16 {
        let smaller = halve(&levels[levels.len() - 1].1, size);
        size /= 2;
        levels.push((size, smaller));
    }
    let mut family = IconFamily::new();
    for (kind, size) in IMAGES {
        let (_, pixels) = levels
            .iter()
            .find(|(s, _)| *s == size)
            .ok_or_else(|| format!("no {size} px level"))?;
        let image = Image::from_data(PixelFormat::RGBA, size, size, pixels.clone())
            .map_err(|e| format!("{size} px: {e}"))?;
        family
            .add_icon_with_type(&image, kind)
            .map_err(|e| format!("{size} px: {e}"))?;
    }
    let mut out = Vec::new();
    family
        .write(&mut out)
        .map_err(|e| format!("cannot write the icon: {e}"))?;
    Ok(out)
}

/// Half the width and height: each output pixel is the average of a 2 x 2 block,
/// weighted by alpha so that transparent pixels lend no colour to the edges.
fn halve(rgba: &[u8], size: u32) -> Vec<u8> {
    let (size, half) = (size as usize, size as usize / 2);
    let mut out = vec![0u8; half * half * 4];
    for y in 0..half {
        for x in 0..half {
            let mut sum = [0u32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let i = ((2 * y + dy) * size + 2 * x + dx) * 4;
                let alpha = u32::from(rgba[i + 3]);
                for c in 0..3 {
                    sum[c] += u32::from(rgba[i + c]) * alpha;
                }
                sum[3] += alpha;
            }
            let o = (y * half + x) * 4;
            let weight = sum[3];
            for c in 0..3 {
                // A fully transparent block stays black.
                out[o + c] = (sum[c] + weight / 2).checked_div(weight).unwrap_or(0) as u8;
            }
            out[o + 3] = ((weight + 2) / 4) as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test picture: a colour gradient inside a transparent border.
    fn picture(size: u32) -> Vec<u8> {
        let mut rgba = Vec::with_capacity((size * size * 4) as usize);
        for y in 0..size {
            for x in 0..size {
                let inside =
                    x >= size / 8 && x < size - size / 8 && y >= size / 8 && y < size - size / 8;
                let alpha = if inside { 255 } else { 0 };
                rgba.extend_from_slice(&[
                    (x * 255 / size) as u8,
                    (y * 255 / size) as u8,
                    128,
                    alpha,
                ]);
            }
        }
        rgba
    }

    fn png(size: u32, format: PixelFormat) -> Vec<u8> {
        let image = Image::from_data(PixelFormat::RGBA, size, size, picture(size)).unwrap();
        let mut out = Vec::new();
        image.convert_to(format).write_png(&mut out).unwrap();
        out
    }

    #[test]
    fn every_size_iconutil_writes_is_in_the_icns() {
        let icns = icns_from_png(&png(SOURCE_SIZE, PixelFormat::RGBA)).unwrap();
        assert_eq!(&icns[..4], b"icns");
        let length = u32::from_be_bytes(icns[4..8].try_into().unwrap()) as usize;
        assert_eq!(length, icns.len(), "the header carries the file length");

        let family = IconFamily::read(Cursor::new(&icns)).unwrap();
        let mut types: Vec<String> = family
            .available_icons()
            .iter()
            .map(|t| t.ostype().to_string())
            .collect();
        types.sort();
        assert_eq!(
            types,
            [
                "ic04", "ic05", "ic07", "ic08", "ic09", "ic10", "ic11", "ic12", "ic13", "ic14"
            ]
        );
        for (kind, size) in IMAGES {
            let image = family.get_icon_with_type(kind).unwrap();
            assert_eq!((image.width(), image.height()), (size, size), "{kind:?}");
            assert_eq!(
                kind.pixel_width(),
                size,
                "{kind:?} is listed with its pixel size"
            );
        }
        // The transparent border stays transparent at every size; the middle stays opaque.
        let small = family
            .get_icon_with_type(IconType::RGBA32_16x16_ARGB)
            .unwrap()
            .convert_to(PixelFormat::RGBA);
        let alpha = |x: usize, y: usize| small.data()[(y * 16 + x) * 4 + 3];
        assert_eq!((alpha(0, 0), alpha(8, 8)), (0, 255));
    }

    #[test]
    fn any_png_colour_type_works() {
        for format in [PixelFormat::RGB, PixelFormat::GrayAlpha, PixelFormat::Gray] {
            assert!(
                icns_from_png(&png(SOURCE_SIZE, format)).is_ok(),
                "{format:?}"
            );
        }
    }

    #[test]
    fn only_a_1024_px_png_is_taken() {
        let err = icns_from_png(&png(512, PixelFormat::RGBA)).unwrap_err();
        assert!(
            err.contains("1024 x 1024") && err.contains("512 x 512"),
            "{err}"
        );
        assert!(icns_from_png(b"GIF89a").unwrap_err().contains("not a PNG"));
    }

    #[test]
    fn halving_averages_by_alpha() {
        // One 2 x 2 block: opaque red, half-transparent blue, and two transparent pixels
        // whose green must not bleed in.
        let block = [
            [255, 0, 0, 255],
            [0, 0, 255, 128],
            [0, 255, 0, 0],
            [0, 255, 0, 0],
        ];
        let rgba: Vec<u8> = [block[0], block[1], block[2], block[3]].concat();
        let out = halve(&rgba, 2);
        // Red weighs 255, blue 128: (255*255)/383 = 170, (255*128)/383 = 85.
        assert_eq!(out, vec![170, 0, 85, 96]);
        // A fully transparent block stays fully transparent black.
        assert_eq!(halve(&[9, 9, 9, 0].repeat(4), 2), vec![0, 0, 0, 0]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn iconutil_reads_the_icns() {
        let dir = std::env::temp_dir().join(format!("xtask-icon-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let icns = dir.join("AppIcon.icns");
        std::fs::write(
            &icns,
            icns_from_png(&png(SOURCE_SIZE, PixelFormat::RGBA)).unwrap(),
        )
        .unwrap();
        let iconset = dir.join("AppIcon.iconset");
        let status = std::process::Command::new("iconutil")
            .args(["-c", "iconset", "-o"])
            .arg(&iconset)
            .arg(&icns)
            .status()
            .unwrap();
        assert!(status.success());
        let mut names: Vec<String> = std::fs::read_dir(&iconset)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            names,
            [
                "icon_128x128.png",
                "icon_128x128@2x.png",
                "icon_16x16.png",
                "icon_16x16@2x.png",
                "icon_256x256.png",
                "icon_256x256@2x.png",
                "icon_32x32.png",
                "icon_32x32@2x.png",
                "icon_512x512.png",
                "icon_512x512@2x.png",
            ]
        );
    }
}
