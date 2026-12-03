//! The app icon: one 1024 x 1024 PNG to every format the installers need.
//!
//! - macOS: an `.icns` holding the ten images `iconutil` writes for a full `.iconset` (16,
//!   32, 128, 256 and 512 points at 1x and 2x).
//! - Windows: an `.ico` ([`crate::ico`]) with the sizes Explorer and the Start menu draw.
//! - Linux: one PNG per size of the `hicolor` theme, named after the app id (`low`).
//!
//! Smaller sizes are averaged down from the large one, so there is one file to maintain.
//! Without a PNG, [`crate::brandicon`] draws the icon from the brand's geometry, and draws
//! the two smallest sizes at their own size.

use crate::brandicon;
use crate::fsx::{megabytes, read, write};
use crate::ico;
use icns::{IconFamily, IconType, Image, PixelFormat};
use std::io::Cursor;
use std::path::{Path, PathBuf};

/// The source image, relative to the repository root. Without it every package uses the
/// icon [`crate::brandicon`] draws.
pub const SOURCE: &str = "apps/macos/Support/AppIcon.png";

/// Width and height of the source image, in pixels.
pub const SOURCE_SIZE: u32 = 1024;

/// The name the Linux icons and desktop entry carry: the app id `low-app` sets
/// (`with_app_id("low")`), so a Wayland compositor finds them.
pub const APP_ID: &str = "low";

/// The PNG sizes of the `hicolor` icon theme that desktops look up.
pub const LINUX_SIZES: [u32; 8] = [16, 24, 32, 48, 64, 128, 256, 512];

/// The sizes in the Windows `.ico`: the small icons (16, 24), the taskbar (32), Explorer's
/// lists (48, 64) and its large icons and the Start menu (256).
pub const ICO_SIZES: [u32; 6] = [16, 24, 32, 48, 64, 256];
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

/// Where the icon comes from: a PNG a maintainer chose, or the brand's drawing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    File(PathBuf),
    Brand,
}

impl Source {
    /// `--png` or `LOW_ICON_PNG` when given (it must exist), else [`SOURCE`] when it
    /// exists, else the brand's drawing.
    pub fn pick(root: &Path, chosen: Option<&Path>) -> Source {
        match chosen {
            Some(path) => Source::File(path.to_path_buf()),
            None if root.join(SOURCE).is_file() => Source::File(root.join(SOURCE)),
            None => Source::Brand,
        }
    }

    /// A size drawn at that size instead of averaged down: the brand's 16 and 24 px.
    pub fn small(&self, size: u32) -> Option<Vec<u8>> {
        match self {
            Source::File(_) => None,
            Source::Brand => brandicon::small(size),
        }
    }

    /// The 1024 x 1024 RGBA pixels.
    pub fn load(&self) -> Result<Vec<u8>, String> {
        match self {
            Source::File(path) => {
                decode(&read(path)?).map_err(|e| format!("{}: {e}", path.display()))
            }
            Source::Brand => Ok(brandicon::draw(SOURCE_SIZE)),
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Source::File(path) => path.display().to_string(),
            Source::Brand => {
                format!("the brand's drawing, docs/design/brand/mark.toml (no {SOURCE})")
            }
        }
    }
}

/// Every icon file, made from one source image.
pub struct Icons {
    pub icns: Vec<u8>,
    pub ico: Vec<u8>,
    /// One PNG per [`LINUX_SIZES`] entry, in that order.
    pub pngs: Vec<(u32, Vec<u8>)>,
    /// The source itself as a PNG (the brand's drawing has no file of its own).
    pub source_png: Vec<u8>,
}

impl Icons {
    /// Every icon from 1024 x 1024 pixels, each size averaged down from them.
    #[cfg(test)]
    pub fn render(rgba: &[u8]) -> Result<Icons, String> {
        Icons::render_with(rgba, &|_| None)
    }

    /// Every icon of a source: the brand's smallest sizes are drawn at their size.
    pub fn from_source(source: &Source) -> Result<Icons, String> {
        Icons::render_with(&source.load()?, &|size| source.small(size))
    }

    /// Every icon from 1024 x 1024 pixels; a size `small` has pixels for takes those.
    pub fn render_with(
        rgba: &[u8],
        small: &dyn Fn(u32) -> Option<Vec<u8>>,
    ) -> Result<Icons, String> {
        let sized = |size: u32| small(size).unwrap_or_else(|| resize(rgba, SOURCE_SIZE, size));
        let pngs = LINUX_SIZES
            .iter()
            .map(|&size| Ok((size, png(&sized(size), size)?)))
            .collect::<Result<Vec<_>, String>>()?;
        let ico_images: Vec<(u32, Vec<u8>)> =
            ICO_SIZES.iter().map(|&size| (size, sized(size))).collect();
        Ok(Icons {
            icns: icns_from_rgba_with(rgba, small)?,
            ico: ico::encode(&ico_images),
            pngs,
            source_png: png(rgba, SOURCE_SIZE)?,
        })
    }

    /// The PNG of one [`LINUX_SIZES`] size.
    pub fn png(&self, size: u32) -> Option<&[u8]> {
        self.pngs
            .iter()
            .find(|(s, _)| *s == size)
            .map(|(_, png)| png.as_slice())
    }

    /// Where each Linux PNG goes under `usr/share/icons`.
    pub fn hicolor_path(size: u32) -> String {
        format!("hicolor/{size}x{size}/apps/{APP_ID}.png")
    }
}

/// `cargo xtask icon`: the `.icns` at `icns_out`, and the `.ico`, the Linux PNG set and
/// the source image under `dir`.
pub fn run(source: &Source, icns_out: &Path, dir: &Path) -> Result<(), String> {
    let icons = Icons::from_source(source)?;
    println!("icon from {}", source.describe());
    write(icns_out, &icons.icns)?;
    println!(
        "  {}: {} images, {}",
        icns_out.display(),
        IMAGES.len(),
        megabytes(icons.icns.len() as u64)
    );
    let ico = dir.join(format!("{APP_ID}.ico"));
    write(&ico, &icons.ico)?;
    println!(
        "  {}: {} images, {}",
        ico.display(),
        ICO_SIZES.len(),
        megabytes(icons.ico.len() as u64)
    );
    for (size, png) in &icons.pngs {
        write(&dir.join(Icons::hicolor_path(*size)), png)?;
    }
    println!(
        "  {}: {} sizes",
        dir.join("hicolor").display(),
        icons.pngs.len()
    );
    write(&dir.join(format!("{APP_ID}-1024.png")), &icons.source_png)?;
    Ok(())
}

/// The RGBA pixels of a 1024 x 1024 PNG, whatever its colour type.
pub fn decode(png: &[u8]) -> Result<Vec<u8>, String> {
    let image = Image::read_png(Cursor::new(png)).map_err(|e| format!("not a PNG image: {e}"))?;
    if (image.width(), image.height()) != (SOURCE_SIZE, SOURCE_SIZE) {
        return Err(format!(
            "the icon must be {SOURCE_SIZE} x {SOURCE_SIZE} pixels, not {} x {}",
            image.width(),
            image.height()
        ));
    }
    Ok(image.convert_to(PixelFormat::RGBA).into_data().into_vec())
}

/// A square RGBA image as a PNG.
pub fn png(rgba: &[u8], size: u32) -> Result<Vec<u8>, String> {
    let image = Image::from_data(PixelFormat::RGBA, size, size, rgba.to_vec())
        .map_err(|e| format!("{size} px: {e}"))?;
    let mut out = Vec::new();
    image
        .write_png(&mut out)
        .map_err(|e| format!("cannot write a {size} px PNG: {e}"))?;
    Ok(out)
}

/// The `.icns` for a 1024 x 1024 PNG.
#[cfg(test)]
pub fn icns_from_png(png: &[u8]) -> Result<Vec<u8>, String> {
    icns_from_rgba(&decode(png)?)
}

/// The `.icns` of a source.
pub fn icns(source: &Source) -> Result<Vec<u8>, String> {
    icns_from_rgba_with(&source.load()?, &|size| source.small(size))
}

/// The `.icns` for 1024 x 1024 RGBA pixels.
#[cfg(test)]
pub fn icns_from_rgba(rgba: &[u8]) -> Result<Vec<u8>, String> {
    icns_from_rgba_with(rgba, &|_| None)
}

/// The `.icns` for 1024 x 1024 RGBA pixels; a size `small` has pixels for takes those.
pub fn icns_from_rgba_with(
    rgba: &[u8],
    small: &dyn Fn(u32) -> Option<Vec<u8>>,
) -> Result<Vec<u8>, String> {
    let mut size = SOURCE_SIZE;
    let mut levels = vec![(size, rgba.to_vec())];
    while size > 16 {
        let smaller = halve(&levels[levels.len() - 1].1, size);
        size /= 2;
        levels.push((size, smaller));
    }
    for (size, pixels) in &mut levels {
        if let Some(drawn) = small(*size) {
            *pixels = drawn;
        }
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

/// Any size from a square RGBA image: each output pixel averages the block of source
/// pixels it covers, weighted by alpha like [`halve`].
pub fn resize(rgba: &[u8], from: u32, to: u32) -> Vec<u8> {
    let (from, to) = (from as usize, to as usize);
    // The source pixels `[start, end)` that output pixel `i` covers.
    let span = |i: usize| (i * from / to, ((i + 1) * from).div_ceil(to));
    let mut out = vec![0u8; to * to * 4];
    for oy in 0..to {
        let (y0, y1) = span(oy);
        for ox in 0..to {
            let (x0, x1) = span(ox);
            let mut sum = [0u64; 4];
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = (y * from + x) * 4;
                    let alpha = u64::from(rgba[i + 3]);
                    for c in 0..3 {
                        sum[c] += u64::from(rgba[i + c]) * alpha;
                    }
                    sum[3] += alpha;
                }
            }
            let count = ((y1 - y0) * (x1 - x0)) as u64;
            let o = (oy * to + ox) * 4;
            let weight = sum[3];
            for c in 0..3 {
                out[o + c] = (sum[c] + weight / 2).checked_div(weight).unwrap_or(0) as u8;
            }
            out[o + 3] = ((weight + count / 2) / count) as u8;
        }
    }
    out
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

    #[test]
    fn every_package_gets_its_sizes_from_one_image() {
        let icons = Icons::render(&picture(SOURCE_SIZE)).unwrap();
        // Linux: a PNG per hicolor size, each the size it says.
        assert_eq!(
            icons.pngs.iter().map(|(s, _)| *s).collect::<Vec<_>>(),
            LINUX_SIZES
        );
        for (size, png) in &icons.pngs {
            let image = Image::read_png(Cursor::new(png)).unwrap();
            assert_eq!((image.width(), image.height()), (*size, *size));
        }
        assert_eq!(
            Icons::hicolor_path(48),
            "hicolor/48x48/apps/low.png",
            "named after the app id"
        );
        assert!(icons.png(256).is_some() && icons.png(100).is_none());
        // Windows: the .ico's directory lists ICO_SIZES (256 is written as 0).
        let ico = &icons.ico;
        assert_eq!(
            u16::from_le_bytes([ico[4], ico[5]]) as usize,
            ICO_SIZES.len()
        );
        let listed: Vec<u32> = (0..ICO_SIZES.len())
            .map(|n| match ico[6 + 16 * n] {
                0 => 256,
                w => u32::from(w),
            })
            .collect();
        assert_eq!(listed, ICO_SIZES);
        // macOS: the same .icns as from the PNG; the source round-trips.
        assert_eq!(&icons.icns[..4], b"icns");
        assert_eq!(decode(&icons.source_png).unwrap(), picture(SOURCE_SIZE));
    }

    #[test]
    fn resizing_keeps_the_picture_and_its_transparency() {
        let big = picture(SOURCE_SIZE);
        // A power of two matches repeated halving.
        let quarter = resize(&big, SOURCE_SIZE, 256);
        let halved = halve(&halve(&big, 1024), 512);
        let close = quarter
            .iter()
            .zip(&halved)
            .all(|(a, b)| a.abs_diff(*b) <= 1);
        assert!(close, "box filter and halving agree");
        // Sizes that do not divide 1024 still keep the border transparent and the middle
        // opaque.
        for size in [24, 48] {
            let small = resize(&big, SOURCE_SIZE, size);
            assert_eq!(small.len(), (size * size * 4) as usize);
            let alpha = |x: u32, y: u32| small[((y * size + x) * 4 + 3) as usize];
            assert_eq!((alpha(0, 0), alpha(size / 2, size / 2)), (0, 255), "{size}");
        }
        // The same size is a copy (of the visible pixels: a transparent one becomes black).
        let opaque: Vec<u8> = big
            .chunks(4)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect();
        assert_eq!(resize(&opaque, SOURCE_SIZE, SOURCE_SIZE), opaque);
    }

    #[test]
    fn the_source_is_the_chosen_file_the_repository_file_or_the_brand() {
        let dir = std::env::temp_dir().join(format!("xtask-src-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(Source::pick(&dir, None), Source::Brand);
        let chosen = dir.join("mine.png");
        assert_eq!(
            Source::pick(&dir, Some(&chosen)),
            Source::File(chosen.clone())
        );
        // A chosen file that is missing is an error, not the brand's drawing.
        assert!(
            Source::File(chosen)
                .load()
                .unwrap_err()
                .contains("mine.png")
        );
        let default = dir.join(SOURCE);
        std::fs::create_dir_all(default.parent().unwrap()).unwrap();
        std::fs::write(
            &default,
            super::png(&picture(SOURCE_SIZE), SOURCE_SIZE).unwrap(),
        )
        .unwrap();
        assert_eq!(Source::pick(&dir, None), Source::File(default.clone()));
        assert_eq!(Source::File(default).load().unwrap(), picture(SOURCE_SIZE));
        let brand = Source::Brand.load().unwrap();
        assert_eq!(brand.len(), (SOURCE_SIZE * SOURCE_SIZE * 4) as usize);
        assert!(Source::File(dir.join("x.png")).small(16).is_none());
        assert_eq!(Source::Brand.small(16), Some(brandicon::draw(16)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_command_writes_every_file() {
        let dir = std::env::temp_dir().join(format!("xtask-icons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        run(
            &Source::Brand,
            &dir.join("AppIcon.icns"),
            &dir.join("icons"),
        )
        .unwrap();
        assert!(dir.join("AppIcon.icns").is_file());
        assert!(dir.join("icons/low.ico").is_file());
        assert!(dir.join("icons/low-1024.png").is_file());
        for size in LINUX_SIZES {
            assert!(
                dir.join("icons").join(Icons::hicolor_path(size)).is_file(),
                "{size}"
            );
        }
        // The brand's 16 px is drawn at 16, not averaged down from 1024.
        let png16 = std::fs::read(dir.join("icons").join(Icons::hicolor_path(16))).unwrap();
        let image = Image::read_png(Cursor::new(&png16)).unwrap();
        assert_eq!(image.data(), brandicon::draw(16).as_slice());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
