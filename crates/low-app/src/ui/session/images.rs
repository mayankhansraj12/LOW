//! Images in a message (ui-spec.md 5.17, plan-frontier 3.3): with a model that has vision
//! (`AppState.vision`), a PNG or JPEG attached from the add menu ("Attach an image…",
//! `composer.attach_image`), dropped on the chat area or pasted becomes a chip above the
//! composer's text: a 40 x 40 tile, radius `r.xs`, the file name in `small` and a `close`
//! icon button. At most 5 MB each, never resized; anything else is refused with the reason
//! on the status line. Without vision nothing offers images, and a drop of one says so.
//!
//! A pasted image is written to `<cache>/paste/` as a PNG first ([`super::png`]), so every
//! image is a file and the message reads them when it is sent (`low_core::images::read`).
//! Picking and pasting work off the UI thread and hand their result to an [`Inbox`], which
//! asks for one frame when it has something; nothing is drawn while nothing changes.

use crate::ui::a11y::names;
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, Fit, Type, look};
use crate::ui::widgets::{IconButton, painter};
use egui::{Context, Id, Rect, Response, Role, Sense, TextureHandle, Ui, WidgetInfo, pos2, vec2};
use low_types::IMAGE_MAX_BYTES;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The tile of a chip (ui-spec.md 5.17).
pub const TILE: f32 = 40.0;
/// A chip's name is cut beyond this width.
pub const NAME_MAX_W: f32 = 160.0;
/// What a drop or paste of an image says without a vision model.
pub const NO_VISION: &str = "This model does not read images";
/// A pasted image's name on its chip.
pub const PASTED: &str = "Pasted image";
/// A composer chip's `close` button (ui-spec.md 8.3, "Image chip").
pub const REMOVE_IMAGE: &str = crate::ui::a11y::names::REMOVE_IMAGE;
/// The extensions offered by the file picker and taken as images from a drop.
pub const EXTENSIONS: [&str; 3] = ["png", "jpg", "jpeg"];

/// An image attached to the message being written.
#[derive(Clone)]
pub struct Attached {
    pub path: PathBuf,
    /// The file name, or "Pasted image".
    pub name: String,
    pub bytes: u64,
    /// A thumbnail for a pasted image (its pixels are at hand); files show the `image` icon.
    pub thumb: Option<TextureHandle>,
}

impl std::fmt::Debug for Attached {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Attached")
            .field("path", &self.path)
            .field("name", &self.name)
            .field("bytes", &self.bytes)
            .finish()
    }
}

impl PartialEq for Attached {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path && self.name == other.name && self.bytes == other.bytes
    }
}

/// "6.2 MB", "840 KB": a file's size on its chip and in a refusal.
pub fn size_words(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 1.0 {
        format!("{mb:.1} MB")
    } else {
        format!("{} KB", (bytes as f64 / 1024.0).ceil().max(1.0) as u64)
    }
}

/// "This image is 6.2 MB; the limit is 5 MB", or with the file's name.
pub fn too_big(name: Option<&str>, bytes: u64) -> String {
    let who = name.map_or_else(|| "This image".to_string(), str::to_string);
    format!("{who} is {}; the limit is 5 MB", size_words(bytes))
}

/// The path names a PNG or JPEG by its extension (a drop is routed by it).
pub fn is_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Check a file for a message: a PNG or JPEG of at most 5 MB, or why not in words.
pub fn check(path: &Path) -> Result<Attached, String> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let bytes = std::fs::metadata(path)
        .map_err(|e| format!("cannot read {name}: {e}"))?
        .len();
    if bytes > IMAGE_MAX_BYTES {
        return Err(too_big(Some(&name), bytes));
    }
    let mut head = [0u8; 8];
    let n = {
        use std::io::Read;
        let mut f = std::fs::File::open(path).map_err(|e| format!("cannot read {name}: {e}"))?;
        f.read(&mut head)
            .map_err(|e| format!("cannot read {name}: {e}"))?
    };
    if low_core::images::media_type(&head[..n]).is_none() {
        return Err(format!("{name} is not a PNG or JPEG image"));
    }
    Ok(Attached {
        path: path.to_path_buf(),
        name,
        bytes,
        thumb: None,
    })
}

/// Where pasted images are written: `<cache>/paste/`.
pub fn paste_dir() -> PathBuf {
    low_core::config::Paths::resolve().cache.join("paste")
}

/// A pasted image as a PNG file in `dir`, or why not ("This image is 6.2 MB; the limit is
/// 5 MB"). The thumbnail is left to the caller, which has the context.
pub fn pasted(image: &egui::ColorImage, dir: &Path) -> Result<Attached, String> {
    let [w, h] = image.size;
    let mut rgba = Vec::with_capacity(4 * w * h);
    for p in &image.pixels {
        rgba.extend_from_slice(&p.to_srgba_unmultiplied());
    }
    let png = super::png::encode(w as u32, h as u32, &rgba);
    let bytes = png.len() as u64;
    if bytes > IMAGE_MAX_BYTES {
        return Err(too_big(None, bytes));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot keep the pasted image: {e}"))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let path = dir.join(format!("paste-{stamp}-{}.png", std::process::id()));
    std::fs::write(&path, &png).map_err(|e| format!("cannot keep the pasted image: {e}"))?;
    Ok(Attached {
        path,
        name: PASTED.to_string(),
        bytes,
        thumb: None,
    })
}

/// A thumbnail of at most `side` pixels on its long side (nearest pixel: it is 40 pt).
pub fn thumbnail(image: &egui::ColorImage, side: usize) -> egui::ColorImage {
    let [w, h] = image.size;
    let k = (side as f32 / w.max(h).max(1) as f32).min(1.0);
    let tw = ((w as f32 * k).round() as usize).max(1);
    let th = ((h as f32 * k).round() as usize).max(1);
    let mut pixels = Vec::with_capacity(tw * th);
    for y in 0..th {
        let sy = (y * h / th).min(h.saturating_sub(1));
        for x in 0..tw {
            let sx = (x * w / tw).min(w.saturating_sub(1));
            pixels.push(image.pixels[sy * w + sx]);
        }
    }
    egui::ColorImage::new([tw, th], pixels)
}

/// What the background work handed back: images to attach, or why one was refused.
#[derive(Clone, Default)]
pub struct Inbox(Arc<Mutex<Vec<Result<Attached, String>>>>);

impl Inbox {
    /// What arrived since the last call.
    pub fn take(&self) -> Vec<Result<Attached, String>> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }

    fn put(&self, ctx: &Context, r: Result<Attached, String>) {
        self.0.lock().unwrap().push(r);
        ctx.request_repaint();
    }

    /// Encode and keep a pasted image off the UI thread.
    pub fn paste(&self, ctx: &Context, image: Arc<egui::ColorImage>, dir: PathBuf) {
        let inbox = self.clone();
        let ctx = ctx.clone();
        let _ = std::thread::Builder::new()
            .name("low-paste".into())
            .spawn(move || {
                let r = pasted(&image, &dir).map(|mut a| {
                    let thumb = thumbnail(&image, (2.0 * TILE) as usize);
                    a.thumb = Some(ctx.load_texture(
                        format!("low-paste-{}", a.path.display()),
                        thumb,
                        egui::TextureOptions::LINEAR,
                    ));
                    a
                });
                inbox.put(&ctx, r);
            });
    }

    /// "Attach an image…": the system's file picker, off the UI thread (the native app).
    pub fn pick(&self, ctx: &Context) {
        #[cfg(feature = "native")]
        {
            let inbox = self.clone();
            let ctx = ctx.clone();
            let _ = std::thread::Builder::new()
                .name("low-pick-image".into())
                .spawn(move || {
                    let files = rfd::FileDialog::new()
                        .add_filter("Images", &EXTENSIONS)
                        .set_title("Attach an image")
                        .pick_files()
                        .unwrap_or_default();
                    for f in files {
                        inbox.put(&ctx, check(&f));
                    }
                });
        }
        #[cfg(not(feature = "native"))]
        let _ = ctx;
    }
}

/// What a chip's user did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipAction {
    Remove,
}

/// The width of a chip.
pub fn chip_width(ui: &Ui, a: &Attached, removable: bool) -> f32 {
    let look = look(ui);
    let t = look.tokens();
    let name = look
        .text_width(ui.ctx(), &a.name, Type::Small)
        .min(NAME_MAX_W);
    let close = if removable {
        t.space.sp4 + crate::ui::widgets::icon_button::SMALL
    } else {
        0.0
    };
    TILE + t.space.sp8 + name + close + t.space.sp4
}

/// The image tile alone: a thumbnail, or the `image` icon on a quiet fill.
pub fn paint_tile(ui: &Ui, rect: Rect, thumb: Option<&TextureHandle>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let p = painter(ui);
    let r = theme::corner(t.radius.xs);
    match thumb {
        Some(tex) => {
            let [w, h] = tex.size();
            let k = (rect.width() / w.max(1) as f32).max(rect.height() / h.max(1) as f32);
            let size = vec2(w as f32 * k, h as f32 * k);
            // Cover the tile, centred: the overflow is cut by the uv rect.
            let uv = Rect::from_center_size(
                pos2(0.5, 0.5),
                vec2(rect.width() / size.x, rect.height() / size.y),
            );
            p.add(
                egui::epaint::RectShape::filled(rect, r, egui::Color32::WHITE)
                    .with_texture(tex.id(), uv),
            );
        }
        None => {
            p.rect_filled(rect, r, c.hover);
            let icon = t.size.fixed.icon;
            icons::paint(&p, Icon::Image, rect.center(), icon, c.text_muted);
        }
    }
}

/// Draw a chip at `at` (its top left). `removable`: the composer's chip, with its `close`
/// button ("Remove image"); a sent message's chips have none.
pub fn chip(
    ui: &mut Ui,
    at: egui::Pos2,
    a: &Attached,
    id: Id,
    removable: bool,
) -> (Response, Option<ChipAction>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = chip_width(ui, a, removable);
    let rect = Rect::from_min_size(at, vec2(w, TILE));
    let resp = ui.interact(rect, id, Sense::hover());
    let tile = Rect::from_min_size(at, vec2(TILE, TILE));
    paint_tile(ui, tile, a.thumb.as_ref());
    let x = tile.right() + t.space.sp8;
    let g = look.layout(
        ui.ctx(),
        &a.name,
        Type::Small,
        c.text,
        Fit::Truncate(NAME_MAX_W),
    );
    ui.painter().galley(
        pos2(x, rect.center().y - g.size().y / 2.0),
        g.clone(),
        c.text,
    );
    let name = names::IMAGE.replace("{file name}", &a.name);
    let size = size_words(a.bytes);
    resp.widget_info(|| WidgetInfo {
        label: Some(name.clone()),
        current_text_value: Some(size.clone()),
        ..WidgetInfo::new(Role::Button)
    });
    let mut out = None;
    if removable {
        let side = crate::ui::widgets::icon_button::SMALL;
        let r = Rect::from_min_size(
            pos2(x + g.size().x + t.space.sp4, rect.center().y - side / 2.0),
            vec2(side, side),
        );
        if ui
            .place(
                r,
                IconButton::new(Icon::Close, REMOVE_IMAGE)
                    .small()
                    .id(id.with("remove")),
            )
            .clicked()
        {
            out = Some(ChipAction::Remove);
        }
    }
    (resp, out)
}

/// The tiles of a sent message's images (it says how many, not which): one `image` tile
/// each, `TILE` square, 4 apart.
pub fn sent_tiles(ui: &mut Ui, at: egui::Pos2, n: u32, id: Id) {
    let gap = look(ui).tokens().space.sp4;
    for k in 0..n {
        let r = Rect::from_min_size(pos2(at.x + k as f32 * (TILE + gap), at.y), vec2(TILE, TILE));
        paint_tile(ui, r, None);
        ui.interact(r, id.with(("image", k)), Sense::hover())
            .widget_info(|| WidgetInfo::labeled(Role::Image, true, "Image"));
    }
}

/// The width the tiles of `n` images take.
pub fn sent_width(n: u32) -> f32 {
    let gap = low_view::tokens::Tokens::get().space.sp4;
    n as f32 * TILE + n.saturating_sub(1) as f32 * gap
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_refusals_read_as_section_5_17_says() {
        assert_eq!(size_words(6_500_000), "6.2 MB");
        assert_eq!(size_words(840 * 1024), "840 KB");
        assert_eq!(
            too_big(None, 6_500_000),
            "This image is 6.2 MB; the limit is 5 MB"
        );
        assert!(is_image_path(Path::new("shot.PNG")));
        assert!(is_image_path(Path::new("a/b.jpeg")));
        assert!(!is_image_path(Path::new("notes.md")));
    }
}
