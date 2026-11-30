//! A sent message's files in the transcript (plan-attachments 7.8; ui-spec.md 5.26): a
//! group named "Attachments" above the bubble, at the column's right edge, 6 above it.
//!
//! - **Images**: one at its own shape within `gallery_one_w` x `gallery_one_h` (320 x 240),
//!   no side under `gallery_min`; two to four as `gallery_tile` (120) squares, `sp6` apart,
//!   right-aligned; five or more as three and a "+2" tile that opens the preview at the
//!   fourth. Each is a button "{file name}, image" whose value is "2 of 5"; hover outlines
//!   it in `border_strong`. A click, Enter or Space previews it.
//! - **Other files** are cards (`FileCard`), stacked `sp6` apart under the images; more than
//!   `limits.file_cards`: the first three and a ghost "Show 3 more files".
//! - A file that is gone (removed from LOW, or not on this computer) is a card that says
//!   so and opens nothing. In low-memory mode an image is a card with the `image` icon.
//! - A card's or an image's menu: Preview · Copy reference · Quote in reply · Attach again
//!   · Save a copy… · Remove from LOW….
//!
//! Thumbnails are the store's JPEGs, as textures of [`crate::ui::thumbs::Thumbs`].

use crate::ui::a11y::names;
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, Fit, Look, Type};
use crate::ui::thumbs::Thumbs;
use crate::ui::widgets::{Button, FileCard as CardWidget, Menu, MenuEntry, MenuItem, cover_uv};
use egui::{Id, Rect, Role, Sense, Ui, UiBuilder, pos2, vec2};
use low_types::{FileCard, FileKind, FileState};
use low_view::attach as words;
use std::path::Path;

/// What a file of the group is drawn as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    /// Image `file` (an index into the message's files), `k` of the gallery's `of`.
    Image { file: usize, k: usize, of: usize },
    /// The "+n" tile: `n` more images, the preview opening at `file`.
    More { file: usize, n: usize },
    /// A card for `file`.
    Card { file: usize },
    /// "Show n more files".
    MoreFiles { n: usize },
}

/// A message's files laid out, relative to the group's top left, in a column `width` wide.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub pieces: Vec<(Rect, Piece)>,
    pub height: f32,
}

/// The files that show as pictures: images still in the store, and none in low-memory
/// mode.
fn pictured(f: &FileCard, low_memory: bool) -> bool {
    f.kind == FileKind::Image && f.state.is_none() && !low_memory
}

/// One image's own shape: within 320 x 240, no side under 96.
fn one_size(f: &FileCard, look: &Look) -> egui::Vec2 {
    let fx = &look.tokens().size.fixed;
    let (w, h) = match (f.width, f.height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => (w as f32, h as f32),
        _ => (4.0, 3.0),
    };
    let k = (fx.gallery_one_w / w).min(fx.gallery_one_h / h);
    vec2(
        (w * k).max(fx.gallery_min).min(fx.gallery_one_w),
        (h * k).max(fx.gallery_min).min(fx.gallery_one_h),
    )
}

/// Lay the files out: images in a row at the right, then the cards under them.
/// `all_cards`: "Show n more files" was chosen.
pub fn layout(
    ctx: &egui::Context,
    look: &Look,
    files: &[FileCard],
    width: f32,
    low_memory: bool,
    all_cards: bool,
) -> Group {
    let t = look.tokens();
    let fx = &t.size.fixed;
    let gap = t.space.sp6;
    let mut out = Group::default();
    let images: Vec<usize> = (0..files.len())
        .filter(|&i| pictured(&files[i], low_memory))
        .collect();
    let others: Vec<usize> = (0..files.len())
        .filter(|&i| !pictured(&files[i], low_memory))
        .collect();
    let mut y = 0.0;
    match images.len() {
        0 => {}
        1 => {
            let s = one_size(&files[images[0]], look);
            out.pieces.push((
                Rect::from_min_size(pos2(width - s.x, 0.0), s),
                Piece::Image {
                    file: images[0],
                    k: 1,
                    of: 1,
                },
            ));
            y = s.y;
        }
        n => {
            let max = t.limits.gallery_tiles;
            let shown = if n > max { max - 1 } else { n };
            let tiles = if n > max { max } else { n };
            let side = fx.gallery_tile;
            let row_w = tiles as f32 * side + (tiles - 1) as f32 * gap;
            let mut x = (width - row_w).max(0.0);
            for (k, &i) in images.iter().take(shown).enumerate() {
                out.pieces.push((
                    Rect::from_min_size(pos2(x, 0.0), vec2(side, side)),
                    Piece::Image {
                        file: i,
                        k: k + 1,
                        of: n,
                    },
                ));
                x += side + gap;
            }
            if n > max {
                out.pieces.push((
                    Rect::from_min_size(pos2(x, 0.0), vec2(side, side)),
                    Piece::More {
                        file: images[shown],
                        n: n - shown,
                    },
                ));
            }
            y = side;
        }
    }
    let max_cards = t.limits.file_cards;
    let (shown, more) = if others.len() > max_cards && !all_cards {
        (max_cards - 1, others.len() - (max_cards - 1))
    } else {
        (others.len(), 0)
    };
    let card_w = fx.file_card_w.clamp(200.0, 320.0).min(width);
    let card_h = look.size.file_card;
    for &i in others.iter().take(shown) {
        if y > 0.0 {
            y += gap;
        }
        out.pieces.push((
            Rect::from_min_size(pos2(width - card_w, y), vec2(card_w, card_h)),
            Piece::Card { file: i },
        ));
        y += card_h;
    }
    if more > 0 {
        y += gap;
        let label = words::more_files(more as u32);
        let w = look.text_width(ctx, &label, Type::Small) + 2.0 * t.space.sp8;
        out.pieces.push((
            Rect::from_min_size(pos2(width - w, y), vec2(w, 24.0)),
            Piece::MoreFiles { n: more },
        ));
        y += 24.0;
    }
    out.height = y;
    out
}

/// What was done with a message's files.
#[derive(Clone, Debug, PartialEq)]
pub enum FilesOutcome {
    /// Preview the message's file `file` (and the others with it).
    Preview(usize),
    /// "Show n more files".
    ShowAll,
    /// "Copy reference": the file's handle.
    CopyReference(usize),
    /// "Quote in reply".
    Quote(usize),
    /// "Attach again": the file goes in the tray.
    AttachAgain(usize),
    /// "Save a copy…".
    SaveCopy(usize),
    /// "Remove from LOW…": asks first.
    Remove(usize),
}

/// A file's menu entries, in the order of 7.8.
const MENU: [&str; 6] = [
    "Preview",
    "Copy reference",
    "Quote in reply",
    "Attach again",
    "Save a copy…",
    "Remove from LOW…",
];

fn menu(ui: &mut Ui, resp: &egui::Response, file: usize, gone: bool, out: &mut Vec<FilesOutcome>) {
    let entries: Vec<MenuEntry> = MENU
        .iter()
        .enumerate()
        .map(|(k, label)| {
            let item = MenuItem::new(*label);
            let item = match k {
                0 | 3 | 4 | 5 if gone => item.disabled("The file is no longer in LOW"),
                5 => item.destructive(),
                _ => item,
            };
            MenuEntry::from(item)
        })
        .collect();
    let chosen = Menu::new(&entries).context(ui, resp);
    ui.ctx()
        .accesskit_node_builder(resp.id, |n| n.clear_has_popup());
    if let Some(k) = chosen {
        out.push(match k {
            0 => FilesOutcome::Preview(file),
            1 => FilesOutcome::CopyReference(file),
            2 => FilesOutcome::Quote(file),
            3 => FilesOutcome::AttachAgain(file),
            4 => FilesOutcome::SaveCopy(file),
            _ => FilesOutcome::Remove(file),
        });
    }
}

/// The texture of a file's thumbnail, once decoded.
fn thumb(ui: &Ui, f: &FileCard, low_memory: bool) -> Option<egui::TextureId> {
    let path = f.thumb.as_deref()?;
    Thumbs::of(ui.ctx()).texture(ui.ctx(), Path::new(path), low_memory)
}

/// Draw the group at `origin` (its top left; `width` as laid out).
#[allow(clippy::too_many_arguments)]
pub fn paint(
    ui: &mut Ui,
    origin: egui::Pos2,
    width: f32,
    group: &Group,
    files: &[FileCard],
    id: Id,
    low_memory: bool,
    out: &mut Vec<FilesOutcome>,
) {
    let look = theme::look(ui);
    let t = look.tokens();
    let c = look.colors();
    let rect = Rect::from_min_size(origin, vec2(width, group.height));
    let mut g = ui.new_child(
        UiBuilder::new()
            .id_salt(id.with("files"))
            .max_rect(rect)
            .accessibility_role(Role::Group)
            .accessibility_label(names::ATTACHMENTS),
    );
    let value = words::group_value(files.len() as u32, None);
    g.ctx()
        .accesskit_node_builder(g.unique_id(), |n| n.set_value(value.clone()));
    for (r, piece) in &group.pieces {
        let at = r.translate(origin.to_vec2());
        match *piece {
            Piece::Image { file, k, of } => {
                let f = &files[file];
                let resp = g.interact(at, id.with(("image", file)), Sense::click());
                let hovered = resp.hovered();
                let p = g.painter();
                let radius = theme::corner(t.radius.md);
                match thumb(&g, f, low_memory) {
                    Some(tex) => {
                        let aspect = match (f.width, f.height) {
                            (Some(w), Some(h)) if h > 0 => w as f32 / h as f32,
                            _ => 1.0,
                        };
                        let uv = cover_uv(aspect, at.width() / at.height());
                        p.add(
                            egui::epaint::RectShape::filled(at, radius, egui::Color32::WHITE)
                                .with_texture(tex, uv),
                        );
                    }
                    None => {
                        p.rect_filled(at, radius, c.surface);
                        icons::paint(p, Icon::Image, at.center(), t.size.fixed.icon, c.text_muted);
                    }
                }
                let edge = if hovered {
                    c.border_strong
                } else {
                    c.border_subtle
                };
                p.rect_stroke(
                    at,
                    radius,
                    egui::Stroke::new(t.stroke.hairline, edge),
                    egui::StrokeKind::Inside,
                );
                if resp.has_focus() && theme::focus_visible(g.ctx()) {
                    crate::ui::motion::focus_ring(p, resp.id, at, t.radius.md, &look, true);
                }
                let name = words::image_name(&f.name);
                let spoken = format!("{k} of {of}");
                resp.widget_info(|| egui::WidgetInfo::labeled(Role::Button, true, &name));
                g.ctx()
                    .accesskit_node_builder(resp.id, |n| n.set_value(spoken.clone()));
                crate::ui::widgets::tooltip::show(&resp, &f.name, None);
                if resp.clicked() {
                    out.push(FilesOutcome::Preview(file));
                }
                menu(&mut g, &resp, file, false, out);
            }
            Piece::More { file, n } => {
                let resp = g.interact(at, id.with("more-images"), Sense::click());
                let p = g.painter();
                let radius = theme::corner(t.radius.md);
                p.rect_filled(at, radius, c.surface);
                if resp.hovered() {
                    p.rect_filled(at, radius, c.hover);
                }
                let edge = if resp.hovered() {
                    c.border_strong
                } else {
                    c.border_subtle
                };
                p.rect_stroke(
                    at,
                    radius,
                    egui::Stroke::new(t.stroke.hairline, edge),
                    egui::StrokeKind::Inside,
                );
                let gl = look.layout(
                    g.ctx(),
                    format!("+{n}"),
                    Type::UiStrong,
                    c.text,
                    Fit::Extend,
                );
                p.galley(at.center() - gl.size() / 2.0, gl, c.text);
                if resp.has_focus() && theme::focus_visible(g.ctx()) {
                    crate::ui::motion::focus_ring(p, resp.id, at, t.radius.md, &look, true);
                }
                let name = words::more_images(n as u32);
                resp.widget_info(|| egui::WidgetInfo::labeled(Role::Button, true, &name));
                if resp.clicked() {
                    out.push(FilesOutcome::Preview(file));
                }
            }
            Piece::Card { file } => {
                let f = &files[file];
                let gone = f.state;
                let facts = if f.kind == FileKind::Image && f.state.is_none() {
                    // An image as a card (low-memory mode): its size.
                    match (f.width, f.height) {
                        (Some(w), Some(h)) => format!("{w} × {h}"),
                        _ => f.facts.clone(),
                    }
                } else {
                    f.facts.clone()
                };
                let mut child = g.new_child(UiBuilder::new().max_rect(at));
                let resp = CardWidget::new(&f.name, &facts, f.kind)
                    .id(id.with(("card", file)))
                    .width(at.width())
                    .gone(gone)
                    .show(&mut child);
                if resp.clicked() && gone.is_none() {
                    out.push(FilesOutcome::Preview(file));
                }
                menu(&mut child, &resp, file, gone.is_some(), out);
            }
            Piece::MoreFiles { n } => {
                let label = words::more_files(n as u32);
                if g.place(at, Button::new(label).ghost().small()).clicked() {
                    out.push(FilesOutcome::ShowAll);
                }
            }
        }
    }
}

/// Whether a card's file is gone, as the store says: removed, or missing.
pub fn gone_state(f: &FileCard) -> Option<FileState> {
    f.state
}
