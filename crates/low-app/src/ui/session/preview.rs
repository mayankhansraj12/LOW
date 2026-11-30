//! The preview sheet (plan-attachments 7.11; ui-spec.md 6.16): an attached file shown in
//! the egui app, at the `modal` level over the `scrim`.
//!
//! - The sheet is `min(960, window − 64)` by `min(720, window − 64)`, radius `r.xl`, fill
//!   `overlay`, the `modal` shadow. Its head (44) has the name in `heading`, the facts in
//!   `small` `text_muted`, a ghost "Open" (the system's own application) and a `close`
//!   icon button; its foot (28) says where it is ("Page 3 of 12", "2 of 5", "Lines
//!   1–2,000 of 13,000") and the keys.
//! - The body: an image fitted on `background` (a click switches to its actual size); a
//!   PDF's page drawn as an image when this build draws pages, else its text; text, a
//!   sheet, Word or slides as text in `code_small` with line numbers, the first
//!   `limits.preview_lines` and then "Show all 13,000 lines".
//! - Left and Right: the PDF's page, else the next file. Space and Esc close; focus returns
//!   to what opened it. One texture at a time, at most `limits.preview_px`.
//! - In low-memory mode the sheet shows text only; an image goes to "Open".
//!
//! Everything is read off the UI thread through the [`AttachHost`]; the sheet asks for one
//! frame when it arrives.

use super::files::AttachHost;
use crate::ui::a11y::names;
use crate::ui::icons::Icon;
use crate::ui::theme::{self, Elevation, Fit, Type, look_of};
use crate::ui::widgets::{Button, IconButton};
use egui::{
    Color32, ColorImage, Context, Id, Key, Margin, Modal, Modifiers, Rect, Sense, TextureHandle,
    TextureOptions, Ui, pos2, vec2,
};
use low_types::{BlobId, FileKind, FilePart};
use low_view::attach as words;
use std::sync::{Arc, Mutex};

/// A file the sheet can show.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub blob: BlobId,
    pub name: String,
    pub kind: FileKind,
    /// The facts line of its card or tile.
    pub facts: String,
    /// A PDF's or a deck's pages, when known.
    pub pages: Option<u32>,
}

/// What the body shows, once read.
enum Body {
    Loading,
    Picture(TextureHandle),
    Text {
        lines: Vec<String>,
        /// The first line's number.
        from: u32,
        /// Lines in all.
        of: u32,
    },
    /// A page's text (a PDF without the renderer, a slide), in `body`.
    Prose(String),
    Note(String),
}

/// What a reader thread hands back.
enum Got {
    Picture(ColorImage),
    Text(String, u32, u32),
    Prose(String),
    Note(String),
}

/// What is shown (item, page, all lines), and what was read for it.
type Inbox = Arc<Mutex<Option<((usize, u32, bool), Got)>>>;

/// The sheet while it is open.
pub struct Preview {
    pub items: Vec<Item>,
    pub at: usize,
    /// The page shown, from 1 (a PDF, slides).
    pub page: u32,
    /// The picture at its actual size, not fitted.
    actual: bool,
    /// Show every line, not the first `preview_lines`.
    all_lines: bool,
    body: Body,
    /// What is loading, and where it arrives.
    want: Option<(usize, u32, bool)>,
    inbox: Inbox,
    /// What had focus when it opened: it gets it back.
    opener: Option<Id>,
}

/// What the sheet asks of the session.
#[derive(Clone, Debug, PartialEq)]
pub enum PreviewAction {
    Close,
    /// "Open": the file in the system's own application.
    Open(BlobId, String),
}

impl Preview {
    /// Open on `items[at]`, at `page` (1 for the first).
    pub fn new(ctx: &Context, items: Vec<Item>, at: usize, page: u32) -> Preview {
        Preview {
            at: at.min(items.len().saturating_sub(1)),
            items,
            page: page.max(1),
            actual: false,
            all_lines: false,
            body: Body::Loading,
            want: None,
            inbox: Arc::default(),
            opener: ctx.memory(|m| m.focused()),
        }
    }

    pub fn item(&self) -> Option<&Item> {
        self.items.get(self.at)
    }

    /// What it shows: (item, page, all lines).
    fn key(&self) -> (usize, u32, bool) {
        (self.at, self.page, self.all_lines)
    }

    /// Start reading what is shown now, unless it is read or being read.
    fn load(&mut self, ctx: &Context, host: &Arc<dyn AttachHost>, low_memory: bool) {
        let key = self.key();
        if let Some((k, got)) = self.inbox.lock().unwrap().take()
            && k == key
        {
            self.body = match got {
                Got::Picture(img) => {
                    Body::Picture(ctx.load_texture("low-preview", img, TextureOptions::LINEAR))
                }
                Got::Text(text, from, of) => Body::Text {
                    lines: text.lines().map(str::to_string).collect(),
                    from,
                    of,
                },
                Got::Prose(t) => Body::Prose(t),
                Got::Note(n) => Body::Note(n),
            };
        }
        if self.want == Some(key) {
            return;
        }
        self.want = Some(key);
        self.body = Body::Loading;
        let Some(item) = self.item().cloned() else {
            return;
        };
        let (host, inbox, ctx) = (host.clone(), self.inbox.clone(), ctx.clone());
        let page = self.page;
        let all = self.all_lines;
        let limits = &low_view::Tokens::get().limits;
        let (px, max_lines) = (limits.preview_px as u32, limits.preview_lines as u32);
        let put = move |got: Got| {
            *inbox.lock().unwrap() = Some((key, got));
            ctx.request_repaint();
        };
        let text_blob = item.blob.clone();
        let text = move |host: &dyn AttachHost, part: Option<FilePart>| -> Got {
            match host.text(&text_blob, part.as_ref()) {
                Ok(t) => {
                    let mut lines: Vec<&str> = t.text.lines().collect();
                    let of = if part.and_then(|p| p.pages).is_some() {
                        lines.len() as u32
                    } else {
                        t.of
                    };
                    if part.and_then(|p| p.pages).is_some() {
                        return Got::Prose(t.text);
                    }
                    if !all {
                        lines.truncate(max_lines as usize);
                    }
                    Got::Text(lines.join("\n"), 1, of)
                }
                Err(e) => Got::Note(e),
            }
        };
        let _ = std::thread::Builder::new()
            .name("low-preview".into())
            .spawn(move || {
                let decode = |path: std::path::PathBuf| match crate::ui::thumbs::decode(&path, px) {
                    Some(img) => Got::Picture(img),
                    None => Got::Note("LOW could not show this picture.".into()),
                };
                match item.kind {
                    FileKind::Image if low_memory => put(Got::Note(
                        "Low-memory mode shows no pictures. Open it to see it.".into(),
                    )),
                    FileKind::Image => match host.preview_path(&item.blob, &item.name) {
                        Ok(p) => put(decode(p)),
                        Err(e) => put(Got::Note(e)),
                    },
                    FileKind::Pdf if !low_memory => {
                        let (tx, rx) = std::sync::mpsc::channel();
                        host.page(
                            &item.blob,
                            page,
                            px.min(1568),
                            Box::new(move |r| {
                                let _ = tx.send(r);
                            }),
                        );
                        match rx.recv() {
                            Ok(Ok(p)) => put(decode(p)),
                            // No renderer: the page's text.
                            _ => put(text(
                                &*host,
                                Some(FilePart {
                                    pages: Some([page, page]),
                                    lines: None,
                                }),
                            )),
                        }
                    }
                    FileKind::Pdf | FileKind::Slides => put(text(
                        &*host,
                        Some(FilePart {
                            pages: Some([page, page]),
                            lines: None,
                        }),
                    )),
                    _ => put(text(&*host, None)),
                }
            });
    }

    /// Move to the previous (`-1`) or next (`1`) page of a PDF, else file.
    fn step(&mut self, by: i32) {
        let Some(item) = self.item() else { return };
        let paged = matches!(item.kind, FileKind::Pdf | FileKind::Slides);
        let pages = item.pages.unwrap_or(1);
        if paged && pages > 1 {
            let p = self.page as i64 + i64::from(by);
            if (1..=i64::from(pages)).contains(&p) {
                self.page = p as u32;
                return;
            }
        }
        let n = self.items.len() as i64;
        let at = self.at as i64 + i64::from(by);
        if (0..n).contains(&at) {
            self.at = at as usize;
            self.page = 1;
            self.actual = false;
            self.all_lines = false;
        }
    }

    /// Where it is, for the foot: "Page 3 of 12", "2 of 5", "Lines 1–2,000 of 13,000".
    fn place(&self) -> String {
        let Some(item) = self.item() else {
            return String::new();
        };
        let fmt = low_view::format::count;
        if matches!(item.kind, FileKind::Pdf | FileKind::Slides)
            && let Some(p) = item.pages
        {
            return format!("Page {} of {}", fmt(self.page), fmt(p));
        }
        if let Body::Text { lines, from, of } = &self.body
            && *of > lines.len() as u32
        {
            let to = from + lines.len() as u32 - 1;
            return format!("Lines {}–{} of {}", fmt(*from), fmt(to), fmt(*of));
        }
        if self.items.len() > 1 {
            return format!("{} of {}", self.at + 1, self.items.len());
        }
        String::new()
    }

    /// Draw the sheet. Returns what the session does.
    pub fn show(
        &mut self,
        ctx: &Context,
        host: &Arc<dyn AttachHost>,
        low_memory: bool,
    ) -> Option<PreviewAction> {
        self.load(ctx, host, low_memory);
        let look = look_of(ctx);
        let t = look.tokens();
        let c = look.colors();
        let screen = ctx.content_rect();
        let size = vec2(
            (screen.width() - 64.0).clamp(200.0, 960.0),
            (screen.height() - 64.0).clamp(200.0, 720.0),
        );
        let item = self.item()?.clone();
        let mut out = None;
        // The keys first: the sheet is the top layer while open.
        if ctx.input_mut(|i| {
            i.consume_key(Modifiers::NONE, Key::Escape)
                || i.consume_key(Modifiers::NONE, Key::Space)
        }) {
            out = Some(PreviewAction::Close);
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowLeft)) {
            self.step(-1);
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowRight)) {
            self.step(1);
        }
        let mut modal = Modal::new(Id::unique("low-preview-sheet"))
            .backdrop_color(c.scrim)
            .frame(look.floating_frame(Elevation::Modal, t.radius.xl, Margin::ZERO));
        let title = words::preview_name(&item.name);
        modal.area = modal.area.accessible_name(title);
        let multi = self.items.len() > 1 || item.pages.unwrap_or(1) > 1;
        let shown = modal.show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let head = Rect::from_min_size(rect.min, vec2(size.x, 44.0));
            let foot = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 28.0), rect.max);
            let body = Rect::from_min_max(
                pos2(rect.left(), head.bottom()),
                pos2(rect.right(), foot.top()),
            );
            let p = ui.painter().clone();
            p.hline(
                rect.x_range(),
                head.bottom(),
                egui::Stroke::new(t.stroke.hairline, c.border_subtle),
            );
            p.hline(
                rect.x_range(),
                foot.top(),
                egui::Stroke::new(t.stroke.hairline, c.border_subtle),
            );
            // The head: the name and its facts, "Open" and the close.
            let pad = t.space.sp16;
            let name = look.layout(
                ctx,
                item.name.as_str(),
                Type::Heading,
                c.text_strong,
                Fit::Truncate(size.x * 0.45),
            );
            let y = head.center().y;
            p.galley(
                pos2(head.left() + pad, y - name.size().y / 2.0),
                name.clone(),
                c.text_strong,
            );
            let facts = look.layout(
                ctx,
                item.facts.as_str(),
                Type::Small,
                c.text_muted,
                Fit::Truncate(size.x * 0.3),
            );
            p.galley(
                pos2(
                    head.left() + pad + name.size().x + t.space.sp12,
                    y - facts.size().y / 2.0,
                ),
                facts,
                c.text_muted,
            );
            let close =
                Rect::from_center_size(pos2(head.right() - pad - 14.0, y), vec2(28.0, 28.0));
            if ui
                .place(
                    close,
                    IconButton::new(Icon::Close, names::CLOSE_PREVIEW)
                        .id(Id::unique("low-preview-close")),
                )
                .clicked()
            {
                out = Some(PreviewAction::Close);
            }
            let open_w = look.text_width(ctx, "Open", Type::Small) + 2.0 * t.space.sp8 + 4.0;
            let open = Rect::from_center_size(
                pos2(close.left() - t.space.sp8 - open_w / 2.0, y),
                vec2(open_w, 24.0),
            );
            let r = ui.place(open, Button::new("Open").ghost().small());
            let open_name = names::OPEN_IN_DEFAULT_APP.to_string();
            ctx.accesskit_node_builder(r.id, |n| n.set_label(open_name));
            if r.clicked() {
                out = Some(PreviewAction::Open(item.blob.clone(), item.name.clone()));
            }
            // The body.
            p.rect_filled(body, 0.0, c.background);
            self.body_ui(
                ui,
                body.shrink2(vec2(if multi { 44.0 } else { 0.0 }, 0.0)),
                &look,
            );
            if multi {
                let prev = Rect::from_center_size(
                    pos2(body.left() + 22.0, body.center().y),
                    vec2(28.0, 28.0),
                );
                let next = Rect::from_center_size(
                    pos2(body.right() - 22.0, body.center().y),
                    vec2(28.0, 28.0),
                );
                if ui
                    .place(prev, IconButton::new(Icon::ChevronLeft, names::PREVIOUS))
                    .clicked()
                {
                    self.step(-1);
                }
                if ui
                    .place(next, IconButton::new(Icon::ChevronRight, names::NEXT))
                    .clicked()
                {
                    self.step(1);
                }
            }
            // The foot: where it is, and the keys.
            let place = look.layout(ctx, self.place(), Type::Micro, c.text_muted, Fit::Extend);
            p.galley(
                pos2(foot.left() + pad, foot.center().y - place.size().y / 2.0),
                place,
                c.text_muted,
            );
            let keys = if multi {
                "← → pages · Esc closes"
            } else {
                "Esc closes"
            };
            let keys = look.layout(ctx, keys, Type::Micro, c.text_muted, Fit::Extend);
            p.galley(
                pos2(
                    foot.right() - pad - keys.size().x,
                    foot.center().y - keys.size().y / 2.0,
                ),
                keys,
                c.text_muted,
            );
        });
        if shown.backdrop_response.clicked() {
            out = Some(PreviewAction::Close);
        }
        if out == Some(PreviewAction::Close)
            && let Some(id) = self.opener
        {
            ctx.memory_mut(|m| m.request_focus(id));
        }
        out
    }

    fn body_ui(&mut self, ui: &mut Ui, rect: Rect, look: &theme::Look) {
        let t = look.tokens();
        let c = look.colors();
        let ctx = ui.ctx().clone();
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(t.space.sp12)));
        match &self.body {
            Body::Loading => {}
            Body::Prose(text) => {
                let w = rect.width() - 2.0 * t.space.sp24;
                let g = look.layout(
                    &ctx,
                    text.as_str(),
                    Type::Body,
                    c.text,
                    Fit::Wrap(w.min(720.0)),
                );
                let area = egui::ScrollArea::vertical()
                    .id_salt("low-preview-prose")
                    .auto_shrink([false, false]);
                area.show(&mut child, |ui| {
                    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                    ui.painter().galley(r.min, g, c.text);
                });
            }
            Body::Note(n) => {
                let g = look.layout(
                    &ctx,
                    n.as_str(),
                    Type::Ui,
                    c.text_muted,
                    Fit::Wrap(rect.width() - 48.0),
                );
                child
                    .painter()
                    .galley(rect.center() - g.size() / 2.0, g, c.text_muted);
            }
            Body::Picture(tex) => {
                let [w, h] = tex.size();
                let (w, h) = (w as f32, h as f32);
                let inner = rect.shrink(t.space.sp12);
                if self.actual {
                    let area = egui::ScrollArea::both()
                        .id_salt("low-preview-actual")
                        .auto_shrink([false, false]);
                    let id = tex.id();
                    area.show(&mut child, |ui| {
                        let (r, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
                        ui.painter().image(
                            id,
                            r,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                        if resp.clicked() {
                            self.actual = false;
                        }
                    });
                } else {
                    let k = (inner.width() / w).min(inner.height() / h).min(1.0);
                    let r = Rect::from_center_size(inner.center(), vec2(w * k, h * k));
                    let resp = child.interact(r, Id::unique("low-preview-picture"), Sense::click());
                    child.painter().image(
                        tex.id(),
                        r,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    if resp.clicked() {
                        self.actual = true;
                    }
                }
            }
            Body::Text { lines, from, of } => {
                let max = low_view::Tokens::get().limits.preview_lines as u32;
                let more = !self.all_lines && *of > lines.len() as u32 && lines.len() as u32 >= max;
                let numbers_w = look.numbers_width(
                    &ctx,
                    &format!("{}", from + lines.len() as u32),
                    Type::CodeSmall,
                );
                let line_h = look.line(Type::CodeSmall);
                let (from, of) = (*from, *of);
                let count = lines.len();
                let mut show_all = false;
                let area = egui::ScrollArea::vertical()
                    .id_salt("low-preview-text")
                    .auto_shrink([false, false]);
                area.show_rows(
                    &mut child,
                    line_h,
                    count + usize::from(more),
                    |ui, range| {
                        for k in range {
                            if k == count {
                                let label =
                                    format!("Show all {} lines", low_view::format::count(of));
                                if ui.add(Button::new(label).ghost().small()).clicked() {
                                    show_all = true;
                                }
                                continue;
                            }
                            let (r, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), line_h),
                                Sense::hover(),
                            );
                            let n = look.layout_numbers(
                                &ctx,
                                format!("{}", from + k as u32),
                                Type::CodeSmall,
                                c.text_disabled,
                                Fit::Extend,
                            );
                            ui.painter().galley(
                                pos2(r.left() + numbers_w - n.size().x, r.top()),
                                n,
                                c.text_disabled,
                            );
                            let g = look.layout(
                                &ctx,
                                lines[k].as_str(),
                                Type::CodeSmall,
                                c.text,
                                Fit::Truncate(r.width() - numbers_w - 12.0),
                            );
                            ui.painter().galley(
                                pos2(r.left() + numbers_w + 12.0, r.top()),
                                g,
                                c.text,
                            );
                        }
                    },
                );
                if show_all {
                    self.all_lines = true;
                }
            }
        }
    }
}
