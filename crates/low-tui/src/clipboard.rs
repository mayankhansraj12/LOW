//! The system clipboard, for a paste that carries no text (plan-attachments 7.6).
//!
//! A terminal sends only text in a paste, so Ctrl+V (and a bracketed paste that came empty)
//! reads the clipboard itself: copied files (the Finder, a file manager) attach as a drop
//! does; an image with no text (a screenshot) is written as a PNG and staged as "Pasted
//! image", LOW's own temporary file; text is inserted. The egui app reads it the same way on
//! Mod+V, since egui's own paste gives text, or a TIFF image only on macOS.
//!
//! On macOS the general pasteboard is read through AppKit: file URLs, then the string, then
//! PNG, JPEG or TIFF data (a TIFF made PNG by `NSBitmapImageRep`, as the Mac app does).
//! Elsewhere `arboard` reads it (X11 on Linux, the Win32 clipboard on Windows), and its RGBA
//! pixels are encoded as PNG with `image`.

use std::path::{Path, PathBuf};

/// What a paste takes from the clipboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Clip {
    /// Files copied: they attach as dropped files do.
    Files(Vec<PathBuf>),
    /// Text, inserted as typed (an image copied with text, from a browser, is text too).
    Text(String),
    /// An image and no text, as PNG bytes.
    Image(Vec<u8>),
    /// Nothing a paste can use.
    Nothing,
}

/// The clipboard as a paste reads it; tests give a fake one.
pub trait Clipboard: Send {
    /// The files copied, if files were.
    fn files(&mut self) -> Vec<PathBuf>;
    /// The text, if any.
    fn text(&mut self) -> Option<String>;
    /// The image, as PNG bytes, if one is there.
    fn image(&mut self) -> Option<Vec<u8>>;
    /// Put `text` on the clipboard; `false` when this clipboard cannot (the run loop then
    /// sends OSC 52, plan-tui-settings 5.3).
    fn set_text(&mut self, text: &str) -> bool {
        let _ = text;
        false
    }
}

/// OSC 52's sequence that asks the terminal to copy `text`: whether it did cannot be
/// known, so the text stays on screen either way.
pub fn osc52(text: &str) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let b = text.as_bytes();
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4 + 8);
    for chunk in b.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    format!("\x1b]52;c;{out}\x07")
}

/// What a paste takes from `board`: copied files first, then text, then an image.
pub fn read(board: &mut dyn Clipboard) -> Clip {
    let files = board.files();
    if !files.is_empty() {
        return Clip::Files(files);
    }
    if let Some(text) = board.text().filter(|t| !t.is_empty()) {
        return Clip::Text(text);
    }
    match board.image() {
        Some(png) if !png.is_empty() => Clip::Image(png),
        _ => Clip::Nothing,
    }
}

/// The copied files a pasted `text` names: a terminal pastes a file copied in the Finder as
/// its name or its path, and the clipboard still holds the file. Each line of the text names
/// one of `files` by its path or its name.
pub fn named_files(text: &str, files: &[PathBuf]) -> Option<Vec<PathBuf>> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() || files.is_empty() {
        return None;
    }
    let names = |p: &Path, l: &str| {
        let l = l.trim_matches(|c| c == '\'' || c == '"');
        p.as_os_str() == l || p.file_name().is_some_and(|n| n == l)
    };
    let all = lines.iter().all(|l| files.iter().any(|f| names(f, l)));
    all.then(|| {
        files
            .iter()
            .filter(|f| lines.iter().any(|l| names(f, l)))
            .cloned()
            .collect()
    })
}

/// Whether pasted `text` could be the names or paths of copied files: a few short lines,
/// each with a dot or a slash.
pub fn may_name_files(text: &str) -> bool {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    !lines.is_empty()
        && lines.len() <= low_types::FILES_PER_MESSAGE
        && lines
            .iter()
            .all(|l| l.len() <= 1024 && (l.contains('.') || l.contains('/')))
}

/// A new file in `dir` for a pasted image: `paste-<time>-<process>-<n>.png`.
pub fn paste_path(dir: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let n = N.fetch_add(1, Ordering::Relaxed);
    dir.join(format!("paste-{ms}-{}-{n}.png", std::process::id()))
}

/// Write a pasted image's PNG bytes to `path`, its folder made if need be.
pub fn write_png(path: &Path, png: &[u8]) -> Result<(), String> {
    let why = |e: std::io::Error| format!("LOW could not keep the pasted image: {e}.");
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(why)?;
    }
    std::fs::write(path, png).map_err(why)
}

/// The system clipboard; `None` where there is none to read (no display, a daemon).
pub fn system() -> Option<Box<dyn Clipboard>> {
    imp::System::new().map(|s| Box::new(s) as Box<dyn Clipboard>)
}

#[cfg(target_os = "macos")]
mod imp {
    use super::Clipboard;
    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::AnyObject;
    use objc2::{ClassType, msg_send};
    use objc2_app_kit::{
        NSBitmapImageFileType, NSBitmapImageRep, NSPasteboard, NSPasteboardType,
        NSPasteboardTypePNG, NSPasteboardTypeString, NSPasteboardTypeTIFF,
        NSPasteboardURLReadingFileURLsOnlyKey,
    };
    use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSURL};
    use std::path::PathBuf;

    /// A pasteboard: the general one, or (in tests) one of its own.
    pub struct System {
        pub(super) board: Retained<NSPasteboard>,
    }

    // The pasteboard is read on the thread that holds it, one call at a time.
    unsafe impl Send for System {}

    impl System {
        pub fn new() -> Option<System> {
            let board: Option<Retained<NSPasteboard>> =
                unsafe { msg_send![NSPasteboard::class(), generalPasteboard] };
            board.map(|board| System { board })
        }
    }

    fn data(board: &NSPasteboard, ty: &NSPasteboardType) -> Option<Vec<u8>> {
        board.dataForType(ty).map(|d| d.to_vec())
    }

    impl Clipboard for System {
        fn files(&mut self) -> Vec<PathBuf> {
            autoreleasepool(|_| {
                let classes = NSArray::from_slice(&[NSURL::class()]);
                let options = NSDictionary::from_slices(
                    &[unsafe { NSPasteboardURLReadingFileURLsOnlyKey }],
                    &[NSNumber::new_bool(true).as_ref()],
                );
                let objects = unsafe {
                    self.board
                        .readObjectsForClasses_options(&classes, Some(&options))
                };
                objects
                    .map(|list| {
                        list.iter()
                            .filter_map(|o| {
                                let url = o.downcast::<NSURL>().ok()?;
                                url.path().map(|p| PathBuf::from(p.to_string()))
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            })
        }

        fn text(&mut self) -> Option<String> {
            autoreleasepool(|_| {
                self.board
                    .stringForType(unsafe { NSPasteboardTypeString })
                    .map(|s: Retained<NSString>| s.to_string())
            })
        }

        fn image(&mut self) -> Option<Vec<u8>> {
            autoreleasepool(|_| {
                if let Some(png) = data(&self.board, unsafe { NSPasteboardTypePNG }) {
                    return Some(png);
                }
                let jpeg = NSString::from_str("public.jpeg");
                if let Some(jpeg) = data(&self.board, &jpeg) {
                    return Some(jpeg);
                }
                // A copied screenshot is often TIFF: made PNG by AppKit.
                let tiff = self.board.dataForType(unsafe { NSPasteboardTypeTIFF })?;
                let rep = NSBitmapImageRep::imageRepWithData(&tiff)?;
                let none: Retained<NSDictionary<_, AnyObject>> = NSDictionary::new();
                let png = unsafe {
                    rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &none)
                }?;
                Some(png.to_vec())
            })
        }
    }

    #[cfg(test)]
    impl System {
        /// A pasteboard of its own, never the user's clipboard.
        pub fn unique() -> System {
            System {
                board: NSPasteboard::pasteboardWithUniqueName(),
            }
        }

        pub fn put(&self, ty: &str, bytes: &[u8]) {
            let data = objc2_foundation::NSData::with_bytes(bytes);
            self.board
                .setData_forType(Some(&data), &NSString::from_str(ty));
        }

        pub fn put_string(&self, text: &str) {
            self.board
                .setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString });
        }

        pub fn put_files(&self, paths: &[&std::path::Path]) {
            use objc2::runtime::ProtocolObject;
            let urls: Vec<Retained<ProtocolObject<dyn objc2_app_kit::NSPasteboardWriting>>> = paths
                .iter()
                .map(|p| {
                    let url = NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy()));
                    ProtocolObject::from_retained(url)
                })
                .collect();
            self.board
                .writeObjects(&NSArray::from_retained_slice(&urls));
        }

        pub fn clear(&self) {
            self.board.clearContents();
        }
    }

    #[cfg(test)]
    impl Drop for System {
        fn drop(&mut self) {
            let name: Retained<NSString> = self.board.name();
            if name.to_string().contains("general") {
                return;
            }
            let _: () = unsafe { msg_send![&*self.board, releaseGlobally] };
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::Clipboard;
    use std::path::PathBuf;

    pub struct System {
        board: arboard::Clipboard,
    }

    impl System {
        pub fn new() -> Option<System> {
            arboard::Clipboard::new().ok().map(|board| System { board })
        }
    }

    impl Clipboard for System {
        fn files(&mut self) -> Vec<PathBuf> {
            self.board.get().file_list().unwrap_or_default()
        }

        fn text(&mut self) -> Option<String> {
            self.board.get_text().ok()
        }

        fn image(&mut self) -> Option<Vec<u8>> {
            let img = self.board.get_image().ok()?;
            super::png(img.width as u32, img.height as u32, &img.bytes)
        }
    }
}

/// RGBA pixels as PNG bytes.
#[cfg(not(target_os = "macos"))]
fn png(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    use image::ImageEncoder;
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(rgba, width, height, image::ExtendedColorType::Rgba8)
        .ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clipboard that holds what a test puts on it.
    #[derive(Default)]
    pub struct Fake {
        pub files: Vec<PathBuf>,
        pub text: Option<String>,
        pub image: Option<Vec<u8>>,
    }

    impl Clipboard for Fake {
        fn files(&mut self) -> Vec<PathBuf> {
            self.files.clone()
        }
        fn text(&mut self) -> Option<String> {
            self.text.clone()
        }
        fn image(&mut self) -> Option<Vec<u8>> {
            self.image.clone()
        }
    }

    #[test]
    fn files_come_first_then_text_then_an_image() {
        let png = vec![0x89, b'P', b'N', b'G'];
        let mut both = Fake {
            files: vec![PathBuf::from("/tmp/a.png")],
            text: Some("a.png".into()),
            image: Some(png.clone()),
        };
        assert_eq!(read(&mut both), Clip::Files(vec!["/tmp/a.png".into()]));
        both.files.clear();
        assert_eq!(read(&mut both), Clip::Text("a.png".into()));
        both.text = Some(String::new());
        assert_eq!(read(&mut both), Clip::Image(png));
        assert_eq!(read(&mut Fake::default()), Clip::Nothing);
    }

    #[test]
    fn a_pasted_name_or_path_of_a_copied_file_is_that_file() {
        let files = vec![
            PathBuf::from("/Users/me/Desktop/shot one.png"),
            PathBuf::from("/Users/me/notes.md"),
        ];
        assert_eq!(
            named_files("shot one.png", &files),
            Some(vec![files[0].clone()])
        );
        assert_eq!(
            named_files("/Users/me/notes.md\n'shot one.png'\n", &files),
            Some(files.clone())
        );
        assert_eq!(named_files("shot one.png and more", &files), None);
        assert_eq!(named_files("", &files), None);
        assert_eq!(named_files("notes.md", &[]), None);
        assert!(may_name_files("shot one.png") && may_name_files("/a/b\n/c/d"));
        assert!(!may_name_files("hello there") && !may_name_files("  "));
    }

    #[test]
    fn a_pasted_image_is_written_as_a_new_file() {
        let dir = std::env::temp_dir().join(format!("low-tui-paste-{}", std::process::id()));
        let (a, b) = (paste_path(&dir), paste_path(&dir));
        assert_ne!(a, b);
        write_png(&a, b"one").unwrap();
        assert_eq!(std::fs::read(&a).unwrap(), b"one");
        assert!(a.extension().is_some_and(|e| e == "png"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// AppKit's pasteboard, through one of its own (never the user's clipboard): a copied
    /// file, PNG data, TIFF data made PNG, and text over an image.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_mac_pasteboard_gives_files_png_tiff_and_text() {
        let mut b = imp::System::unique();
        // PNG as it is.
        let png = [0x89u8, b'P', b'N', b'G', 13, 10, 26, 10, 1, 2, 3];
        b.clear();
        b.put("public.png", &png);
        assert_eq!(read(&mut b), Clip::Image(png.to_vec()));
        // TIFF (a screenshot) made PNG.
        let tiff = tiny_tiff();
        b.clear();
        b.put("public.tiff", &tiff);
        match read(&mut b) {
            Clip::Image(bytes) => assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n"),
            other => panic!("not an image: {other:?}"),
        }
        // An image with text is text.
        b.clear();
        b.put("public.tiff", &tiff);
        b.put_string("a caption");
        assert_eq!(read(&mut b), Clip::Text("a caption".into()));
        // A copied file is the file, whatever else is there.
        let dir = std::env::temp_dir().join(format!("low-tui-clip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("shot.png");
        std::fs::write(&file, b"x").unwrap();
        b.clear();
        b.put_files(&[&file]);
        let Clip::Files(got) = read(&mut b) else {
            panic!("not files")
        };
        assert_eq!(
            got.iter()
                .map(|p| p.canonicalize().unwrap())
                .collect::<Vec<_>>(),
            [file.canonicalize().unwrap()]
        );
        b.clear();
        assert_eq!(read(&mut b), Clip::Nothing);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A 1 x 1 RGB TIFF, uncompressed.
    #[cfg(target_os = "macos")]
    fn tiny_tiff() -> Vec<u8> {
        let mut t: Vec<u8> = Vec::new();
        t.extend_from_slice(b"II*\0");
        t.extend_from_slice(&8u32.to_le_bytes());
        let entries: &[(u16, u16, u32, u32)] = &[
            (256, 3, 1, 1), // width
            (257, 3, 1, 1), // height
            (258, 3, 1, 8), // bits per sample (one value: 8 for each)
            (259, 3, 1, 1), // no compression
            (262, 3, 1, 1), // black is zero
            (273, 4, 1, 0), // strip offset, set below
            (277, 3, 1, 1), // samples per pixel
            (278, 3, 1, 1), // rows per strip
            (279, 4, 1, 1), // strip bytes
        ];
        let ifd_len = 2 + entries.len() * 12 + 4;
        let pixel_at = (8 + ifd_len) as u32;
        t.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        for &(tag, ty, n, v) in entries {
            t.extend_from_slice(&tag.to_le_bytes());
            t.extend_from_slice(&ty.to_le_bytes());
            t.extend_from_slice(&n.to_le_bytes());
            let v = if tag == 273 { pixel_at } else { v };
            if ty == 3 {
                t.extend_from_slice(&(v as u16).to_le_bytes());
                t.extend_from_slice(&[0, 0]);
            } else {
                t.extend_from_slice(&v.to_le_bytes());
            }
        }
        t.extend_from_slice(&0u32.to_le_bytes());
        t.push(200);
        t
    }
}
