//! Images (plan 3.4): header limits, decode, upright, metadata off, a thumbnail, and the
//! forms a route takes. Runs only in the reader child.

use crate::FormKey;
use crate::worker::{Done, Failed, ImageForm, Refused};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{
    AnimationDecoder, DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, Limits,
    RgbImage,
};
use low_types::FileFacts;
use std::io::Cursor;
use std::path::Path;

/// The long side of a thumbnail.
pub const THUMB_EDGE: u32 = 512;
/// A PNG form is kept when it is at most this big; else it becomes a JPEG.
pub const PNG_FORM_MAX: usize = 1536 * 1024;
/// The JPEG quality of a form, then the steps down to meet a byte cap.
const QUALITY: u8 = 85;
const STEPS: [(Option<u32>, u8); 4] = [(None, 80), (None, 70), (Some(1280), 70), (Some(1024), 70)];
/// The most a decode may allocate: 50 megapixels of RGBA, with room.
const MAX_ALLOC: u64 = 512 * 1024 * 1024;

pub(crate) struct ImageJob<'a> {
    pub src: &'a Path,
    pub out: &'a Path,
    pub strip_metadata: bool,
    pub thumb: bool,
    pub forms: &'a [ImageForm],
    pub max_pixels: u64,
    pub max_side: u32,
}

fn damaged<T>(_: T) -> Refused {
    Failed::Damaged.into()
}

pub(crate) fn read(job: &ImageJob<'_>) -> Result<Done, Refused> {
    let bytes = std::fs::read(job.src).map_err(damaged)?;
    std::fs::create_dir_all(job.out).map_err(damaged)?;
    let format = image::guess_format(&bytes).map_err(|_| Refused::from(Failed::Unsupported))?;
    if !matches!(
        format,
        ImageFormat::Png
            | ImageFormat::Jpeg
            | ImageFormat::Gif
            | ImageFormat::WebP
            | ImageFormat::Bmp
    ) {
        return Err(Failed::Unsupported.into());
    }

    // The header first: refuse before anything is decoded.
    let (w, h) = ImageReader::with_format(Cursor::new(&bytes), format)
        .into_dimensions()
        .map_err(damaged)?;
    if w > job.max_side || h > job.max_side || u64::from(w) * u64::from(h) > job.max_pixels {
        return Err(Refused {
            why: Failed::TooLarge,
            facts: FileFacts {
                width: Some(w),
                height: Some(h),
                ..FileFacts::default()
            },
        });
    }

    let mut reader = ImageReader::with_format(Cursor::new(&bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(job.max_side);
    limits.max_image_height = Some(job.max_side);
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(damaged)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder).map_err(damaged)?;
    img.apply_orientation(orientation);
    let animated = animated(&bytes, format);

    let mut done = Done::default();
    let (w, h) = (img.width(), img.height());
    done.facts = FileFacts {
        width: Some(w),
        height: Some(h),
        animated,
        ..FileFacts::default()
    };

    // The stored copy: re-encoded when it was turned, else the metadata segments dropped.
    let mut stored: Option<(Vec<u8>, ImageFormat)> = None;
    if orientation != Orientation::NoTransforms {
        let format = if format == ImageFormat::Jpeg
            || (format != ImageFormat::Png && !img.color().has_alpha())
        {
            ImageFormat::Jpeg
        } else {
            ImageFormat::Png
        };
        let data = match format {
            ImageFormat::Jpeg => jpeg(&img, 92)?,
            _ => png(&img)?,
        };
        stored = Some((data, format));
    } else if job.strip_metadata
        && let Some(data) = strip(&bytes, format)
    {
        stored = Some((data, format));
    }
    let (stored_bytes, stored_format) = match &stored {
        Some((data, f)) => (data.as_slice(), *f),
        None => (bytes.as_slice(), format),
    };
    if let Some((data, f)) = &stored {
        let name = format!("stored.{}", ext(*f));
        write(job.out, &name, data)?;
        done.files.insert("stored".into(), name);
        if *f != format {
            done.media_type = Some(media_type(*f).into());
        }
    }

    if job.thumb {
        let small = within(&img, THUMB_EDGE);
        let data = jpeg(&small, 80)?;
        write(job.out, "thumb.jpg", &data)?;
        done.files.insert(FormKey::Thumb.stem(), "thumb.jpg".into());
    }

    for form in job.forms {
        let (data, f) = make_form(&img, stored_bytes, stored_format, animated, *form)?;
        let stem = FormKey::Image {
            edge: form.edge,
            max_bytes: form.max_bytes,
        }
        .stem();
        let name = format!("{stem}.{}", ext(f));
        write(job.out, &name, &data)?;
        done.files.insert(stem, name);
    }
    Ok(done)
}

/// A form within `form.edge` (plan 3.4): the stored bytes when they fit and are a PNG or
/// a JPEG; else downscaled (triangle filter), a PNG when the source was one and the
/// result is at most 1.5 MB, else a JPEG at quality 85 on white; with a byte cap, stepped
/// down (quality 80, 70, then 1,280 px, 1,024 px) until it fits.
pub(crate) fn make_form(
    img: &DynamicImage,
    stored: &[u8],
    stored_format: ImageFormat,
    animated: bool,
    form: ImageForm,
) -> Result<(Vec<u8>, ImageFormat), Refused> {
    let cap = form
        .max_bytes
        .map_or(usize::MAX, |b| usize::try_from(b).unwrap_or(usize::MAX));
    let long = img.width().max(img.height());
    let as_is = matches!(stored_format, ImageFormat::Png | ImageFormat::Jpeg) && !animated;
    if long <= form.edge && as_is && stored.len() <= cap {
        return Ok((stored.to_vec(), stored_format));
    }
    let scaled = within(img, form.edge);
    if stored_format == ImageFormat::Png {
        let data = png(&scaled)?;
        if data.len() <= PNG_FORM_MAX.min(cap) {
            return Ok((data, ImageFormat::Png));
        }
    }
    let mut data = jpeg(&scaled, QUALITY)?;
    for (edge, q) in STEPS {
        if data.len() <= cap {
            break;
        }
        data = match edge {
            Some(e) if e < scaled.width().max(scaled.height()) => jpeg(&within(&scaled, e), q)?,
            Some(_) => continue,
            None => jpeg(&scaled, q)?,
        };
    }
    Ok((data, ImageFormat::Jpeg))
}

/// `img` within `edge` px on its long side; never larger.
pub(crate) fn within(img: &DynamicImage, edge: u32) -> DynamicImage {
    let (w, h) = (img.width(), img.height());
    let long = w.max(h);
    if long <= edge || edge == 0 {
        return img.clone();
    }
    let scale = f64::from(edge) / f64::from(long);
    let nw = ((f64::from(w) * scale).round() as u32).clamp(1, edge);
    let nh = ((f64::from(h) * scale).round() as u32).clamp(1, edge);
    img.resize_exact(nw, nh, FilterType::Triangle)
}

/// `img` on white, as RGB.
fn on_white(img: &DynamicImage) -> RgbImage {
    if !img.color().has_alpha() {
        return img.to_rgb8();
    }
    let rgba = img.to_rgba8();
    let mut out = RgbImage::new(rgba.width(), rgba.height());
    for (o, p) in out.pixels_mut().zip(rgba.pixels()) {
        let a = u32::from(p.0[3]);
        for c in 0..3 {
            o.0[c] = ((u32::from(p.0[c]) * a + 255 * (255 - a) + 127) / 255) as u8;
        }
    }
    out
}

pub(crate) fn jpeg(img: &DynamicImage, quality: u8) -> Result<Vec<u8>, Refused> {
    let rgb = on_white(img);
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality)
        .write_image(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
        .map_err(damaged)?;
    Ok(out)
}

fn png(img: &DynamicImage) -> Result<Vec<u8>, Refused> {
    let mut out = Vec::new();
    let (data, color) = if img.color().has_alpha() {
        (img.to_rgba8().into_raw(), image::ExtendedColorType::Rgba8)
    } else {
        (img.to_rgb8().into_raw(), image::ExtendedColorType::Rgb8)
    };
    PngEncoder::new(&mut out)
        .write_image(&data, img.width(), img.height(), color)
        .map_err(damaged)?;
    Ok(out)
}

fn write(dir: &Path, name: &str, data: &[u8]) -> Result<(), Refused> {
    std::fs::write(dir.join(name), data).map_err(damaged)
}

fn ext(f: ImageFormat) -> &'static str {
    match f {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Gif => "gif",
        ImageFormat::WebP => "webp",
        ImageFormat::Bmp => "bmp",
        _ => "bin",
    }
}

fn media_type(f: ImageFormat) -> &'static str {
    match f {
        ImageFormat::Png => crate::sniff::PNG,
        ImageFormat::Jpeg => crate::sniff::JPEG,
        ImageFormat::Gif => crate::sniff::GIF,
        ImageFormat::WebP => crate::sniff::WEBP,
        _ => crate::sniff::BMP,
    }
}

/// A GIF or WebP with more than one frame.
fn animated(bytes: &[u8], format: ImageFormat) -> bool {
    match format {
        ImageFormat::Gif => image::codecs::gif::GifDecoder::new(Cursor::new(bytes))
            .map(|d| d.into_frames().take(2).filter(Result::is_ok).count() > 1)
            .unwrap_or(false),
        ImageFormat::WebP => image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))
            .map(|d| d.has_animation())
            .unwrap_or(false),
        _ => false,
    }
}

// ---------------------------------------------------------------------------------------
// Metadata off, bytes otherwise kept

/// `bytes` without their metadata (place, camera, time, comments), when there was any
/// and the format's structure is clean; `None`: nothing to drop, or a structure that is
/// not (the copy is then kept as it is: it was decoded fine).
pub(crate) fn strip(bytes: &[u8], format: ImageFormat) -> Option<Vec<u8>> {
    match format {
        ImageFormat::Jpeg => strip_jpeg(bytes),
        ImageFormat::Png => strip_png(bytes),
        ImageFormat::WebP => strip_webp(bytes),
        ImageFormat::Gif => strip_gif(bytes),
        _ => None,
    }
}

/// Drops APP1 (Exif, XMP), APP13 (IPTC) and the other application segments, and
/// comments; keeps JFIF (APP0), the colour profile (APP2 `ICC_PROFILE`) and Adobe's
/// colour transform (APP14).
fn strip_jpeg(b: &[u8]) -> Option<Vec<u8>> {
    if !b.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut out = Vec::with_capacity(b.len());
    out.extend_from_slice(&b[..2]);
    let mut i = 2;
    let mut dropped = false;
    loop {
        if i + 4 > b.len() || b[i] != 0xff {
            return None;
        }
        let marker = b[i + 1];
        if marker == 0xff {
            i += 1;
            continue;
        }
        if (0xd0..=0xd7).contains(&marker) || marker == 0x01 {
            out.extend_from_slice(&b[i..i + 2]);
            i += 2;
            continue;
        }
        let len = usize::from(u16::from_be_bytes([b[i + 2], b[i + 3]]));
        let end = i + 2 + len;
        if len < 2 || end > b.len() {
            return None;
        }
        let body = &b[i + 4..end];
        let keep = match marker {
            0xe0 => body.starts_with(b"JFIF\0") || body.starts_with(b"JFXX\0"),
            0xe2 => body.starts_with(b"ICC_PROFILE\0"),
            0xee => body.starts_with(b"Adobe"),
            0xe1 | 0xe3..=0xed | 0xef | 0xfe => false,
            _ => true,
        };
        if keep {
            out.extend_from_slice(&b[i..end]);
        } else {
            dropped = true;
        }
        if marker == 0xda {
            // Start of scan: the rest is image data.
            out.extend_from_slice(&b[end..]);
            break;
        }
        i = end;
    }
    dropped.then_some(out)
}

/// Drops `eXIf`, `tEXt`, `zTXt`, `iTXt` and `tIME` chunks.
fn strip_png(b: &[u8]) -> Option<Vec<u8>> {
    const SIG: &[u8] = b"\x89PNG\r\n\x1a\n";
    if !b.starts_with(SIG) {
        return None;
    }
    let mut out = Vec::with_capacity(b.len());
    out.extend_from_slice(SIG);
    let mut i = SIG.len();
    let mut dropped = false;
    while i < b.len() {
        let len = u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize;
        let kind = b.get(i + 4..i + 8)?;
        let end = i.checked_add(12)?.checked_add(len)?;
        if end > b.len() {
            return None;
        }
        if matches!(kind, b"eXIf" | b"tEXt" | b"zTXt" | b"iTXt" | b"tIME") {
            dropped = true;
        } else {
            out.extend_from_slice(&b[i..end]);
        }
        let last = kind == b"IEND";
        i = end;
        if last {
            break;
        }
    }
    dropped.then_some(out)
}

/// Drops the `EXIF` and `XMP ` chunks, clears their flags in `VP8X`, and fixes the size.
fn strip_webp(b: &[u8]) -> Option<Vec<u8>> {
    if !(b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP")) {
        return None;
    }
    let mut out = Vec::with_capacity(b.len());
    out.extend_from_slice(&b[..12]);
    let mut i = 12;
    let mut dropped = false;
    while i + 8 <= b.len() {
        let kind = &b[i..i + 4];
        let len = u32::from_le_bytes(b[i + 4..i + 8].try_into().ok()?) as usize;
        let end = i.checked_add(8)?.checked_add(len)?.checked_add(len & 1)?;
        if end > b.len() {
            return None;
        }
        match kind {
            b"EXIF" | b"XMP " => dropped = true,
            b"VP8X" => {
                let at = out.len();
                out.extend_from_slice(&b[i..end]);
                // Flags: bit 3 EXIF, bit 2 XMP.
                if let Some(flags) = out.get_mut(at + 8) {
                    *flags &= !0b0000_1100;
                }
            }
            _ => out.extend_from_slice(&b[i..end]),
        }
        i = end;
    }
    if !dropped {
        return None;
    }
    let size = u32::try_from(out.len() - 8).ok()?;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    Some(out)
}

/// Drops comment extensions and the application extensions other than looping
/// (`NETSCAPE2.0`, `ANIMEXTS1.0`) and the colour profile (`ICCRGBG1`): XMP lives there.
fn strip_gif(b: &[u8]) -> Option<Vec<u8>> {
    if !(b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a")) {
        return None;
    }
    /// The end of the sub-blocks that start at `i` (after their zero terminator).
    fn sub_blocks(b: &[u8], mut i: usize) -> Option<usize> {
        loop {
            let n = usize::from(*b.get(i)?);
            i += 1;
            if n == 0 {
                return Some(i);
            }
            i = i.checked_add(n)?;
        }
    }
    let table = |packed: u8| {
        if packed & 0x80 != 0 {
            3 << ((packed & 7) + 1)
        } else {
            0
        }
    };
    let mut i = 13usize.checked_add(table(*b.get(10)?))?;
    let mut out = Vec::with_capacity(b.len());
    out.extend_from_slice(b.get(..i)?);
    let mut dropped = false;
    loop {
        match *b.get(i)? {
            0x3b => {
                out.push(0x3b);
                break;
            }
            0x21 => {
                let label = *b.get(i + 1)?;
                let end = sub_blocks(b, i + 2)?;
                let keep = match label {
                    0xfe => false,
                    0xff => {
                        let app = b.get(i + 3..i + 14)?;
                        b.get(i + 2) == Some(&11)
                            && matches!(app, b"NETSCAPE2.0" | b"ANIMEXTS1.0" | b"ICCRGBG1012")
                    }
                    _ => true,
                };
                if keep {
                    out.extend_from_slice(&b[i..end]);
                } else {
                    dropped = true;
                }
                i = end;
            }
            0x2c => {
                let packed = *b.get(i + 9)?;
                // The descriptor, the local table, the LZW code size, then the data.
                let data = i.checked_add(10 + table(packed) + 1)?;
                let end = sub_blocks(b, data)?;
                out.extend_from_slice(&b[i..end]);
                i = end;
            }
            _ => return None,
        }
    }
    dropped.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(w: u32, h: u32) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_fn(w, h, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, ((x * y) % 256) as u8])
        }))
    }

    #[test]
    fn a_form_is_the_stored_copy_when_it_fits() {
        let img = sample(100, 50);
        let data = png(&img).unwrap();
        let form = ImageForm {
            edge: 1568,
            max_bytes: None,
        };
        let (out, f) = make_form(&img, &data, ImageFormat::Png, false, form).unwrap();
        assert_eq!((out, f), (data, ImageFormat::Png));
    }

    #[test]
    fn a_form_is_scaled_and_stepped_down() {
        let img = sample(3000, 2000);
        let data = jpeg(&img, 95).unwrap();
        let form = ImageForm {
            edge: 1568,
            max_bytes: Some(250_000),
        };
        let (out, f) = make_form(&img, &data, ImageFormat::Jpeg, false, form).unwrap();
        assert_eq!(f, ImageFormat::Jpeg);
        assert!(out.len() <= 250_000, "{}", out.len());
        let back = image::load_from_memory(&out).unwrap();
        assert!(back.width() <= 1568 && back.height() <= 1568);
    }

    #[test]
    fn png_text_chunks_are_dropped() {
        let data = png(&sample(4, 4)).unwrap();
        assert_eq!(strip_png(&data), None, "nothing to drop");
        // A tEXt chunk after IHDR (8 + 25 bytes).
        let mut with = data[..33].to_vec();
        with.extend_from_slice(&[0, 0, 0, 3]);
        with.extend_from_slice(b"tEXtabc");
        with.extend_from_slice(&[0, 0, 0, 0]);
        with.extend_from_slice(&data[33..]);
        assert_eq!(strip_png(&with), Some(data));
    }

    #[test]
    fn gif_comments_are_dropped() {
        let mut data = Vec::new();
        {
            let mut enc = image::codecs::gif::GifEncoder::new(&mut data);
            enc.encode_frame(image::Frame::new(sample(4, 4).to_rgba8()))
                .unwrap();
        }
        assert_eq!(data.last(), Some(&0x3b));
        assert_eq!(strip_gif(&data), None, "nothing to drop");
        let n = data.len() - 1;
        let mut with = data[..n].to_vec();
        with.extend_from_slice(&[0x21, 0xfe, 5]);
        with.extend_from_slice(b"hello");
        with.push(0);
        // An XMP application extension too.
        with.extend_from_slice(&[0x21, 0xff, 11]);
        with.extend_from_slice(b"XMP DataXMP");
        with.extend_from_slice(&[3, b'a', b'b', b'c', 0]);
        with.push(0x3b);
        assert_eq!(strip_gif(&with), Some(data.clone()));
        assert!(image::load_from_memory(&strip_gif(&with).unwrap()).is_ok());
        // A truncated one is left alone.
        assert_eq!(strip_gif(&with[..with.len() - 4]), None);
    }
}
