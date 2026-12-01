//! Cut, copy and paste keys, read from the system clipboard by the app itself
//! (plan-attachments 7.6).
//!
//! egui-winit's own paste gives the clipboard's text, else (macOS: only TIFF) its image:
//! a PNG screenshot pastes nothing, and a file copied in the Finder pastes its name. So the
//! window turns egui-winit's clipboard keys off (`clipboard_shortcuts`) and this module
//! makes the events from the key presses: Mod+X and Mod+C are egui's Cut and Copy, as
//! before; Mod+V reads the clipboard through `low_tui::clipboard` (as the terminal's
//! Ctrl+V does): copied files paste as their paths, one a line, which the composer takes as
//! a drop (`files::pasted_text`); text pastes as text; an image with no text is a
//! `PasteImage`, which the composer stages as "Pasted image".

use egui::{Event, Key, Modifiers};
use low_tui::clipboard::{self, Clip, Clipboard};
use std::sync::Arc;

fn is_cut(m: Modifiers, k: Key) -> bool {
    k == Key::Cut
        || (m.command_only() && k == Key::X)
        || (cfg!(target_os = "windows") && m.shift && k == Key::Delete)
}

fn is_copy(m: Modifiers, k: Key) -> bool {
    k == Key::Copy
        || (m.command_only() && k == Key::C)
        || (cfg!(target_os = "windows") && m.ctrl && k == Key::Insert)
}

fn is_paste(m: Modifiers, k: Key) -> bool {
    k == Key::Paste
        || (m.command_only() && k == Key::V)
        || (cfg!(target_os = "windows") && m.shift && k == Key::Insert)
}

/// The event a paste makes of what `board` holds, if it holds something.
pub fn paste_event(board: &mut dyn Clipboard) -> Option<Event> {
    match clipboard::read(board) {
        Clip::Files(paths) => {
            let lines: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
            Some(Event::Paste(lines.join("\n")))
        }
        Clip::Text(text) => Some(Event::Paste(text.replace("\r\n", "\n"))),
        Clip::Image(bytes) => {
            let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
            let size = [img.width() as usize, img.height() as usize];
            let pixels = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
            Some(Event::PasteImage(Arc::new(pixels)))
        }
        Clip::Nothing => None,
    }
}

/// Turn the clipboard keys among `events` into Cut, Copy and the paste of what `board`
/// holds (nothing without a clipboard), as egui-winit's own clipboard keys would, in their
/// place. Key releases stay.
pub fn clipboard_keys(events: &mut Vec<Event>, mut board: Option<&mut dyn Clipboard>) {
    if !events
        .iter()
        .any(|e| matches!(e, Event::Key { pressed: true, .. }))
    {
        return;
    }
    let mut out = Vec::with_capacity(events.len());
    for e in events.drain(..) {
        match e {
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } if is_cut(modifiers, key) => out.push(Event::Cut),
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } if is_copy(modifiers, key) => out.push(Event::Copy),
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } if is_paste(modifiers, key) => {
                if let Some(b) = board.as_mut()
                    && let Some(e) = paste_event(&mut **b)
                {
                    out.push(e);
                }
            }
            e => out.push(e),
        }
    }
    *events = out;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[derive(Default)]
    struct Fake {
        files: Vec<PathBuf>,
        text: Option<String>,
        image: Option<Vec<u8>>,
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

    fn key(key: Key, modifiers: Modifiers, pressed: bool) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        }
    }

    fn png() -> Vec<u8> {
        let mut out = Vec::new();
        let img = image::RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 255]));
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn mod_v_pastes_an_image_files_or_text_and_cut_and_copy_stay() {
        let cmd = Modifiers::COMMAND;
        let mut board = Fake {
            image: Some(png()),
            ..Default::default()
        };
        let mut events = vec![
            key(Key::X, cmd, true),
            key(Key::C, cmd, true),
            key(Key::V, cmd, true),
            key(Key::V, cmd, false),
            Event::Text("a".into()),
        ];
        clipboard_keys(&mut events, Some(&mut board));
        assert!(matches!(events[0], Event::Cut));
        assert!(matches!(events[1], Event::Copy));
        match &events[2] {
            Event::PasteImage(img) => assert_eq!(img.size, [3, 2]),
            e => panic!("not an image: {e:?}"),
        }
        assert!(matches!(events[3], Event::Key { pressed: false, .. }));
        assert!(matches!(events[4], Event::Text(_)));

        // Text with the image is text; copied files are their paths, one a line.
        board.text = Some("a caption\r\nsecond".into());
        let mut events = vec![key(Key::V, cmd, true)];
        clipboard_keys(&mut events, Some(&mut board));
        assert!(matches!(&events[0], Event::Paste(t) if t == "a caption\nsecond"));
        board.files = vec!["/Users/me/a b.png".into(), "/Users/me/c.pdf".into()];
        let mut events = vec![key(Key::V, cmd, true)];
        clipboard_keys(&mut events, Some(&mut board));
        assert!(matches!(&events[0], Event::Paste(t) if t == "/Users/me/a b.png\n/Users/me/c.pdf"));

        // Nothing to paste, or no clipboard: the key is spent, nothing comes.
        let mut events = vec![key(Key::V, cmd, true)];
        clipboard_keys(&mut events, Some(&mut Fake::default()));
        assert!(events.is_empty());
        let mut events = vec![key(Key::V, cmd, true), key(Key::V, Modifiers::NONE, true)];
        clipboard_keys(&mut events, None);
        assert!(matches!(
            events.as_slice(),
            [Event::Key { key: Key::V, .. }]
        ));
    }
}
