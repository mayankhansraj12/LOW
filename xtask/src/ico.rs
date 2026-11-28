//! The Windows `.ico` format, written by hand: a directory of images, each a 32-bit
//! bitmap with its alpha channel and the 1-bit mask older readers want.
//!
//! Every size is stored as a bitmap, 256 px included. Windows Vista and later also accept
//! PNG images inside an `.ico`, but bitmaps are what every reader (the NSIS compiler and
//! resource editors among them) understands.

/// The bytes of a BITMAPINFOHEADER.
const BITMAP_HEADER: usize = 40;
/// The bytes of the ICONDIR header and of each ICONDIRENTRY.
const DIR_HEADER: usize = 6;
const DIR_ENTRY: usize = 16;

/// An `.ico` holding each `(size, rgba)` square image, in the order given.
pub fn encode(images: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let count = u16::try_from(images.len()).expect("fewer than 65536 images");
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // 1: an icon (2 is a cursor)
    out.extend_from_slice(&count.to_le_bytes());
    let bitmaps: Vec<Vec<u8>> = images
        .iter()
        .map(|(size, rgba)| bitmap(*size, rgba))
        .collect();
    let mut offset = DIR_HEADER + DIR_ENTRY * images.len();
    for ((size, _), bmp) in images.iter().zip(&bitmaps) {
        // 256 is written as 0: the field is one byte.
        let side = if *size >= 256 { 0 } else { *size as u8 };
        out.extend_from_slice(&[side, side, 0, 0]); // width, height, palette size, reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // colour planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(bmp.len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += bmp.len();
    }
    for bmp in bitmaps {
        out.extend_from_slice(&bmp);
    }
    out
}

/// Bytes in one row of the 1-bit mask: rows are padded to 32 bits.
fn mask_stride(size: usize) -> usize {
    size.div_ceil(32) * 4
}

/// One image: the header, BGRA pixels bottom row first, then the mask (1 = transparent).
fn bitmap(size: u32, rgba: &[u8]) -> Vec<u8> {
    let s = size as usize;
    assert_eq!(rgba.len(), s * s * 4, "{size} px image");
    let stride = mask_stride(s);
    let data = s * s * 4 + stride * s;
    let mut out = Vec::with_capacity(BITMAP_HEADER + data);
    out.extend_from_slice(&(BITMAP_HEADER as u32).to_le_bytes());
    out.extend_from_slice(&(size as i32).to_le_bytes());
    // The height counts the colour image and the mask together.
    out.extend_from_slice(&(2 * size as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB: not compressed
    out.extend_from_slice(&(data as u32).to_le_bytes());
    out.extend_from_slice(&[0; 16]); // resolution and palette: unused
    for y in (0..s).rev() {
        for x in 0..s {
            let i = (y * s + x) * 4;
            out.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    for y in (0..s).rev() {
        let mut row = vec![0u8; stride];
        for x in 0..s {
            if rgba[(y * s + x) * 4 + 3] == 0 {
                row[x / 8] |= 0x80 >> (x % 8);
            }
        }
        out.extend_from_slice(&row);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u16_at(b: &[u8], at: usize) -> u16 {
        u16::from_le_bytes(b[at..at + 2].try_into().unwrap())
    }

    fn u32_at(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    }

    /// Opaque red with a transparent top-left pixel.
    fn image(size: u32) -> Vec<u8> {
        let mut rgba = [255, 0, 0, 255].repeat((size * size) as usize);
        rgba[3] = 0;
        rgba
    }

    #[test]
    fn the_directory_lists_each_image_where_it_is() {
        let sizes = [16u32, 32, 256];
        let images: Vec<(u32, Vec<u8>)> = sizes.iter().map(|&s| (s, image(s))).collect();
        let ico = encode(&images);
        assert_eq!(
            (u16_at(&ico, 0), u16_at(&ico, 2), u16_at(&ico, 4)),
            (0, 1, 3)
        );
        let mut end = DIR_HEADER + DIR_ENTRY * sizes.len();
        for (n, size) in sizes.iter().enumerate() {
            let e = DIR_HEADER + DIR_ENTRY * n;
            let side = if *size == 256 { 0 } else { *size as u8 };
            assert_eq!(&ico[e..e + 4], &[side, side, 0, 0], "{size} px");
            assert_eq!((u16_at(&ico, e + 4), u16_at(&ico, e + 6)), (1, 32));
            let (len, offset) = (u32_at(&ico, e + 8) as usize, u32_at(&ico, e + 12) as usize);
            assert_eq!(offset, end, "images follow each other");
            let s = *size as usize;
            assert_eq!(len, BITMAP_HEADER + s * s * 4 + mask_stride(s) * s);
            // The bitmap header.
            let b = &ico[offset..offset + len];
            assert_eq!(u32_at(b, 0), 40);
            assert_eq!((u32_at(b, 4), u32_at(b, 8)), (*size, 2 * size));
            assert_eq!((u16_at(b, 12), u16_at(b, 14), u32_at(b, 16)), (1, 32, 0));
            end = offset + len;
        }
        assert_eq!(end, ico.len(), "nothing after the last image");
    }

    #[test]
    fn pixels_are_bgra_bottom_up_with_a_mask_for_transparency() {
        let ico = encode(&[(16, image(16))]);
        let b = &ico[DIR_HEADER + DIR_ENTRY..];
        let pixels = &b[BITMAP_HEADER..];
        // The last row in the file is the top row of the picture; its first pixel is the
        // transparent one.
        let top_left = 15 * 16 * 4;
        assert_eq!(&pixels[top_left..top_left + 4], &[0, 0, 255, 0]);
        assert_eq!(&pixels[..4], &[0, 0, 255, 255], "bottom left: opaque red");
        let mask = &pixels[16 * 16 * 4..];
        assert_eq!(mask.len(), 4 * 16, "16 px rows padded to 4 bytes");
        assert_eq!(
            &mask[15 * 4..],
            &[0x80, 0, 0, 0],
            "only the top-left is masked"
        );
        assert!(mask[..15 * 4].iter().all(|&m| m == 0));
    }

    #[test]
    fn mask_rows_are_padded_to_32_bits() {
        assert_eq!(mask_stride(16), 4);
        assert_eq!(mask_stride(24), 4);
        assert_eq!(mask_stride(48), 8);
        assert_eq!(mask_stride(256), 32);
    }
}
