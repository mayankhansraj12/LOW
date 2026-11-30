//! Images the user attaches to a message (plan-frontier 3.3): PNG or JPEG files of at most
//! 5 MB, sent as they are (no resize). The apps send paths (`session.send` `images`); the
//! bridge reads them here, so multi-megabyte base64 never crosses the stdio pipe.

use base64::Engine as _;
use low_types::{IMAGE_MAX_BYTES, ImageData};
use std::path::Path;

/// The media type a file's first bytes say, when it is a PNG or a JPEG.
pub fn media_type(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if head.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else {
        None
    }
}

/// Read an image file for a message, or say why not in words for the status line.
pub fn read(path: &Path) -> Result<ImageData, String> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let size = std::fs::metadata(path)
        .map_err(|e| format!("cannot read {name}: {e}"))?
        .len();
    if size > IMAGE_MAX_BYTES {
        return Err(format!(
            "{name} is {:.1} MB; the limit is 5 MB",
            size as f64 / (1024.0 * 1024.0)
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {name}: {e}"))?;
    let media_type =
        media_type(&bytes).ok_or_else(|| format!("{name} is not a PNG or JPEG image"))?;
    Ok(ImageData {
        media_type: media_type.into(),
        data: base64::engine::general_purpose::STANDARD.encode(&bytes),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("low-images-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_png_or_jpeg_reads_and_anything_else_says_why() {
        let d = dir("read");
        let png = d.join("a.png");
        std::fs::write(&png, b"\x89PNG\r\n\x1a\nrest").unwrap();
        let img = read(&png).unwrap();
        assert_eq!(img.media_type, "image/png");
        assert_eq!(img.data, "iVBORw0KGgpyZXN0");
        let jpg = d.join("b.jpg");
        std::fs::write(&jpg, [0xff, 0xd8, 0xff, 0xe0]).unwrap();
        assert_eq!(read(&jpg).unwrap().media_type, "image/jpeg");
        let txt = d.join("c.png");
        std::fs::write(&txt, b"not an image").unwrap();
        assert_eq!(read(&txt).unwrap_err(), "c.png is not a PNG or JPEG image");
        assert!(
            read(&d.join("missing.png"))
                .unwrap_err()
                .starts_with("cannot read missing.png")
        );
        let big = d.join("big.png");
        let f = std::fs::File::create(&big).unwrap();
        f.set_len(IMAGE_MAX_BYTES + 1).unwrap();
        assert_eq!(
            read(&big).unwrap_err(),
            "big.png is 5.0 MB; the limit is 5 MB"
        );
    }
}
