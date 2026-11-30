//! The tray and the choice row, inside the composer box (plan-attachments 7.3, 7.4;
//! ui-spec.md 5.26).
//!
//! - **The tray**: the files that go with the message, as tiles flowing from the left,
//!   `sp6` apart, wrapping; `limits.tray_rows` rows show, then it scrolls inside itself.
//!   It is a group named "Attachments" whose value is the count and tokens. A tile rises
//!   in when it arrives; while its file is read past `stage_quiet_ms` its well is a
//!   skeleton and its line says "Reading…"; a file that waits for a choice or cannot go
//!   shows its short reason after a glyph.
//! - **Keys** on a tile: Left and Right move between tiles; Space, Enter or a click
//!   previews; Delete or Backspace removes it (focus to the next tile, else the text); Esc
//!   goes back to the text; the menu key or Shift+F10 opens its menu; Tab goes on to the
//!   controls and Shift+Tab back to the text.
//! - **The choice row**: for each file that can go only after a choice (two at most, then
//!   "2 more files need a choice"), a banner with the sentence and up to three buttons;
//!   each applies at once.

use super::files::{Tray, TrayFile};
use crate::ui::a11y::names;
use crate::ui::icons::{self, Icon};
use crate::ui::motion::Motion;
use crate::ui::theme::{self, Fit, Type, look};
use crate::ui::thumbs::Thumbs;
use crate::ui::widgets::{
    Button, FileTile, Menu, MenuEntry, MenuItem, NumberField, Popover, TileState,
};
use egui::{Context, Id, Key, Modifiers, Rect, Role, Sense, Ui, UiBuilder, pos2, vec2};
use low_types::{FileForm, FileKind, FilePart, Level, Offer, OfferId};
use low_view::attach as words;
use low_view::motion::Curve;

/// What the user did in the tray or a choice row.
#[derive(Clone, Debug, PartialEq)]
pub enum TrayAction {
    /// A tile's close, Delete or the menu's Remove.
    Remove(u64),
    /// A click, Space or Enter on a tile, or the menu's Preview.
    Preview(u64),
    /// "Send as" in a PDF's menu.
    Form(u64, FileForm),
    /// "Choose pages…": pages `a` to `b`.
    Pages(u64, [u32; 2]),
    /// "Image size": a long edge, or `None` for automatic.
    Edge(u64, Option<u32>),
    /// "Show in the file manager".
    Reveal(u64),
    /// "Insert as text instead" of a "Pasted text" file.
    InsertText(u64),
    /// A choice row's button.
    Choice(u64, Offer),
    /// Esc, or Shift+Tab: back to the text.
    FocusText,
    /// Tab from the last tile: on to the controls.
    FocusControls,
}

/// A tile's id: stable while the file is in the tray.
pub fn tile_id(text_id: Id, token: u64) -> Id {
    text_id.with(("low-tile", token))
}

/// The tray's and the choice rows' ids, under the composer's text id.
fn tray_id(text_id: Id) -> Id {
    text_id.with("low-tray")
}

/// The gap between tiles.
fn gap() -> f32 {
    low_view::Tokens::get().space.sp6
}

/// How a tile of `f` is drawn now.
fn tile_state(f: &TrayFile, now: f64) -> (TileState, bool) {
    let quiet = low_view::Tokens::get().limits.stage_quiet_ms as f64 / 1000.0;
    if f.reading() {
        // The first `stage_quiet_ms`: a plain tile; a quick file never shows "Reading".
        let shown = now - f.added >= quiet;
        let st = TileState::Reading {
            done: f.progress.and_then(|p| p.done),
            total: f.progress.and_then(|p| p.total),
        };
        return (if shown { st } else { TileState::Ready }, !shown);
    }
    match f.plan.as_ref().map(|p| p.level) {
        Some(Level::Error) => (TileState::Refused, false),
        Some(Level::Warn) => (TileState::Choice, false),
        _ => (TileState::Ready, false),
    }
}

/// A tile for `f`, as its state shows it (no thumbnail).
fn tile<'a>(f: &'a TrayFile, facts: &'a str, now: f64) -> FileTile<'a> {
    let (st, quiet) = tile_state(f, now);
    let mut t = FileTile::new(&f.name, if quiet { "" } else { facts }, f.kind()).state(st);
    if let Some(short) = f.plan.as_ref().and_then(|p| p.short.as_deref())
        && matches!(st, TileState::Choice | TileState::Refused)
    {
        t = t.short(short);
    }
    t
}

/// The tiles' places, relative to the tray's top left, for a tray `width` wide: (token,
/// rect), and the rows they take.
fn places(ui: &Ui, tray: &Tray, width: f32, now: f64) -> (Vec<(u64, Rect)>, usize) {
    let h = look(ui).size.file_tile;
    let gap = gap();
    let (mut x, mut row) = (0.0_f32, 0usize);
    let mut out = Vec::new();
    for f in &tray.files {
        let facts = f.facts();
        let w = tile(f, &facts, now).width(ui).min(width);
        if x > 0.0 && x + w > width {
            x = 0.0;
            row += 1;
        }
        let y = row as f32 * (h + gap);
        out.push((f.token, Rect::from_min_size(pos2(x, y), vec2(w, h))));
        x += w + gap;
    }
    let rows = if tray.files.is_empty() { 0 } else { row + 1 };
    (out, rows)
}

/// The height the tray takes in a composer `width` wide (its text's width): two rows at
/// most; 0 when it is empty.
pub fn height(ui: &Ui, tray: &Tray, width: f32, now: f64) -> f32 {
    if tray.is_empty() {
        return 0.0;
    }
    let (_, rows) = places(ui, tray, width, now);
    let shown = rows.min(low_view::Tokens::get().limits.tray_rows).max(1) as f32;
    let h = look(ui).size.file_tile;
    shown * h + (shown - 1.0) * gap()
}

/// What the tray draws from.
pub struct TrayProps<'a> {
    pub tray: &'a Tray,
    /// The composer's text field: Esc goes back to it, and the ids hang off it.
    pub text_id: Id,
    pub enabled: bool,
    pub low_memory: bool,
    /// The frame's clock.
    pub now: f64,
}

/// Draw the tray in `rect` (as tall as [`height`] says).
pub fn tray(ui: &mut Ui, rect: Rect, props: &TrayProps<'_>, out: &mut Vec<TrayAction>) {
    let tray = props.tray;
    if tray.is_empty() {
        return;
    }
    let ctx = ui.ctx().clone();
    let (places, rows) = places(ui, tray, rect.width(), props.now);
    let content_h = {
        let h = look(ui).size.file_tile;
        rows as f32 * h + rows.saturating_sub(1) as f32 * gap()
    };
    let id = tray_id(props.text_id);
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(rect)
            .accessibility_role(Role::Group)
            .accessibility_label(names::ATTACHMENTS),
    );
    let value = tray.group_value();
    ctx.accesskit_node_builder(child.unique_id(), |n| n.set_value(value.clone()));
    let scrolls = content_h > rect.height() + 0.5;
    let mut draw = |ui: &mut Ui, origin: egui::Pos2| {
        for (token, r) in &places {
            let Some(f) = tray.get(*token) else { continue };
            let at = r.translate(origin.to_vec2());
            tile_at(ui, at, f, props, out);
        }
    };
    if scrolls {
        let area = egui::ScrollArea::vertical()
            .id_salt(id.with("scroll"))
            .max_height(rect.height())
            .auto_shrink([false, false]);
        crate::ui::widgets::scroll::show(&mut child, area, |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(rect.width(), content_h), Sense::hover());
            draw(ui, r.min);
        });
    } else {
        draw(&mut child, rect.min);
    }
    keys(&ctx, props, out);
}

/// One tile at `at`, its menu, and what was done with it.
fn tile_at(ui: &mut Ui, at: Rect, f: &TrayFile, props: &TrayProps<'_>, out: &mut Vec<TrayAction>) {
    let ctx = ui.ctx().clone();
    let t = look(ui).tokens();
    // A tile rises `rise` and fades in over `base_ms` as it arrives.
    let k = if f.rise {
        Motion::tween_from(
            &ctx,
            tile_id(props.text_id, f.token).with("rise"),
            Some(0.0),
            1.0,
            t.motion.base_ms,
            Curve::enter(),
        )
    } else {
        1.0
    };
    let shifted = at.translate(vec2(0.0, t.motion.rise * (1.0 - k)));
    let facts = f.facts();
    let (st, quiet) = tile_state(f, props.now);
    if quiet {
        // "Reading…" shows once `stage_quiet_ms` has passed: one frame then.
        let wait =
            low_view::Tokens::get().limits.stage_quiet_ms as f64 / 1000.0 - (props.now - f.added);
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait.max(0.01)));
    }
    let thumb = f
        .staged
        .as_ref()
        .and_then(|s| s.thumb.as_deref())
        .filter(|_| !matches!(st, TileState::Reading { .. }))
        .and_then(|p| Thumbs::of(&ctx).texture(&ctx, std::path::Path::new(p), props.low_memory));
    let aspect = f
        .staged
        .as_ref()
        .and_then(|s| match (s.facts.width, s.facts.height) {
            (Some(w), Some(h)) if h > 0 => Some(w as f32 / h as f32),
            _ => None,
        });
    let tooltip = f
        .plan
        .as_ref()
        .and_then(|p| p.note.clone())
        .filter(|_| st == TileState::Ready)
        .map(|n| format!("{}\n{n}", f.name));
    let spoken = spoken_value(f, &facts, st);
    let mut child = ui.new_child(UiBuilder::new().max_rect(shifted));
    if !props.enabled {
        child.disable();
    }
    child.set_opacity(k);
    let mut tl = tile(f, &facts, props.now)
        .id(tile_id(props.text_id, f.token))
        .thumb(thumb)
        .aspect(aspect)
        .spoken(&spoken);
    if let Some(tip) = tooltip.as_deref() {
        tl = tl.tooltip(tip);
    }
    let r = tl.show(&mut child);
    if r.tile.has_focus() {
        // The tray takes its own arrows, Tab and Esc (egui would move between widgets).
        ctx.memory_mut(|m| {
            m.set_focus_lock_filter(
                r.tile.id,
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: false,
                    escape: true,
                },
            )
        });
    }
    if r.remove.clicked() {
        out.push(TrayAction::Remove(f.token));
    } else if r.tile.clicked() {
        out.push(TrayAction::Preview(f.token));
    }
    menu(&mut child, &r.tile, f, out);
    pages_popover(&mut child, &r.tile, f, out);
}

/// The tile's value for assistive technology: the facts in words, or what it waits for.
fn spoken_value(f: &TrayFile, facts: &str, st: TileState) -> String {
    match st {
        TileState::Reading {
            done: Some(d),
            total: Some(n),
        } => {
            format!("reading, page {d} of {n}")
        }
        TileState::Reading { .. } => "reading".into(),
        TileState::Choice | TileState::Refused => {
            let short = f
                .plan
                .as_ref()
                .and_then(|p| p.short.clone())
                .unwrap_or_default();
            format!("needs a choice: {short}")
        }
        TileState::Ready => words::spoken(facts),
    }
}

/// What the menu's entries do, in order.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Item {
    Preview,
    Form(FileForm),
    Pages,
    Edge(Option<u32>),
    Reveal,
    Insert,
    Remove,
    None,
}

/// The tile's menu (secondary button, the menu key, Shift+F10): Preview · Send as (a PDF)
/// · Choose pages… (a PDF, slides) · Image size (an image) · Show in the file manager ·
/// Remove.
fn menu(ui: &mut Ui, anchor: &egui::Response, f: &TrayFile, out: &mut Vec<TrayAction>) {
    let kind = f.kind();
    let mut entries: Vec<MenuEntry> = vec![MenuEntry::item("Preview")];
    let mut items = vec![Item::Preview];
    let mut checks = Vec::new();
    if kind == FileKind::Pdf && !f.reading() {
        entries.push(MenuEntry::Separator);
        items.push(Item::None);
        entries.push(MenuEntry::head("Send as"));
        items.push(Item::None);
        for (label, form) in [
            ("Automatic", FileForm::Auto),
            ("The original", FileForm::Native),
            ("Text only", FileForm::Text),
            ("Pages as images…", FileForm::Pages),
        ] {
            checks.push((entries.len(), f.form == form));
            entries.push(MenuEntry::item(label));
            items.push(Item::Form(form));
        }
    }
    if matches!(kind, FileKind::Pdf | FileKind::Slides) && !f.reading() {
        entries.push(MenuEntry::item("Choose pages…"));
        items.push(Item::Pages);
    }
    if kind == FileKind::Image && !f.reading() {
        entries.push(MenuEntry::Separator);
        items.push(Item::None);
        entries.push(MenuEntry::head("Image size"));
        items.push(Item::None);
        for (label, edge) in [
            ("Automatic", None),
            ("Standard (1568 px)", Some(1568)),
            ("Small (1024 px)", Some(1024)),
        ] {
            checks.push((entries.len(), f.edge == edge));
            entries.push(MenuEntry::item(label));
            items.push(Item::Edge(edge));
        }
    }
    entries.push(MenuEntry::Separator);
    items.push(Item::None);
    if f.pasted.is_some() {
        entries.push(MenuEntry::item("Insert as text instead"));
        items.push(Item::Insert);
    }
    if f.origin.is_some() {
        entries.push(MenuEntry::item("Show in the file manager"));
        items.push(Item::Reveal);
    }
    entries.push(MenuItem::new("Remove").icon(Icon::Trash).into());
    items.push(Item::Remove);
    let mut m = Menu::new(&entries).name(words::tile_name(&f.name));
    for (k, on) in checks {
        m = m.checked(k, on);
    }
    let chosen = m.context(ui, anchor);
    // A context menu: the tile stays a button (plan 7.14), not a menu button.
    ui.ctx()
        .accesskit_node_builder(anchor.id, |n| n.clear_has_popup());
    let Some(k) = chosen else {
        return;
    };
    let token = f.token;
    match items.get(k).copied().unwrap_or(Item::None) {
        Item::Preview => out.push(TrayAction::Preview(token)),
        Item::Form(FileForm::Pages) => {
            out.push(TrayAction::Form(token, FileForm::Pages));
            Popover::open(ui.ctx(), anchor.id);
        }
        Item::Form(form) => out.push(TrayAction::Form(token, form)),
        Item::Pages => Popover::open(ui.ctx(), anchor.id),
        Item::Edge(e) => out.push(TrayAction::Edge(token, e)),
        Item::Reveal => out.push(TrayAction::Reveal(token)),
        Item::Insert => out.push(TrayAction::InsertText(token)),
        Item::Remove => out.push(TrayAction::Remove(token)),
        Item::None => {}
    }
}

/// "Choose pages…": a popover with "From [ 1 ] to [ 12 ]" under the tile.
fn pages_popover(ui: &mut Ui, anchor: &egui::Response, f: &TrayFile, out: &mut Vec<TrayAction>) {
    if !Popover::is_open(ui.ctx(), anchor.id) {
        return;
    }
    let of = f
        .staged
        .as_ref()
        .and_then(|s| s.facts.pages)
        .unwrap_or(1)
        .max(1);
    let [a, b] = f.part.and_then(|p| p.pages).unwrap_or([1, of]);
    let (mut from, mut to) = (i64::from(a), i64::from(b));
    Popover::new(anchor, "Choose pages").show(ui, |ui| {
        let look = look(ui);
        let c = look.colors();
        let g = look.layout(
            ui.ctx(),
            format!("Pages of {}", f.name),
            Type::UiStrong,
            c.text,
            Fit::Truncate(ui.available_width()),
        );
        let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
        ui.painter().galley(r.min, g, c.text);
        ui.horizontal(|ui| {
            ui.add(
                NumberField::new(&mut from, "From")
                    .range(1..=i64::from(of))
                    .labelled(),
            );
            ui.add(
                NumberField::new(&mut to, "to")
                    .range(1..=i64::from(of))
                    .labelled(),
            );
        });
    });
    let (from, to) = (
        from.clamp(1, i64::from(of)) as u32,
        to.clamp(1, i64::from(of)) as u32,
    );
    let pages = [from.min(to), from.max(to)];
    if [a, b] != pages {
        out.push(TrayAction::Pages(f.token, pages));
    }
}

/// The tray's keys, while a tile has focus.
fn keys(ctx: &Context, props: &TrayProps<'_>, out: &mut Vec<TrayAction>) {
    let tray = props.tray;
    let Some(i) = tray
        .files
        .iter()
        .position(|f| ctx.memory(|m| m.has_focus(tile_id(props.text_id, f.token))))
    else {
        return;
    };
    if Menu::any_open(ctx) {
        return;
    }
    let take = |m: Modifiers, k: Key| ctx.input_mut(|inp| inp.consume_key(m, k));
    let focus = |token: u64| {
        let id = tile_id(props.text_id, token);
        ctx.memory_mut(|m| m.request_focus(id));
    };
    if take(Modifiers::NONE, Key::ArrowLeft) && i > 0 {
        focus(tray.files[i - 1].token);
    } else if take(Modifiers::NONE, Key::ArrowRight) && i + 1 < tray.files.len() {
        focus(tray.files[i + 1].token);
    } else if take(Modifiers::NONE, Key::Delete) || take(Modifiers::NONE, Key::Backspace) {
        out.push(TrayAction::Remove(tray.files[i].token));
        match tray
            .files
            .get(i + 1)
            .or_else(|| i.checked_sub(1).map(|j| &tray.files[j]))
        {
            Some(next) => focus(next.token),
            None => out.push(TrayAction::FocusText),
        }
    } else if take(Modifiers::NONE, Key::Escape) || take(Modifiers::SHIFT, Key::Tab) {
        out.push(TrayAction::FocusText);
    } else if take(Modifiers::NONE, Key::Tab) {
        out.push(TrayAction::FocusControls);
    }
}

// ---------------------------------------------------------------------------------------
// The choice row

/// The files that wait for a choice, in tray order.
fn choosing(tray: &Tray) -> Vec<&TrayFile> {
    tray.files.iter().filter(|f| f.held()).collect()
}

/// The buttons a choice row offers: at most three, Remove last.
fn offers(f: &TrayFile) -> Vec<Offer> {
    let Some(p) = &f.plan else {
        return Vec::new();
    };
    let mut o: Vec<Offer> = p
        .offers
        .iter()
        .filter(|o| o.id != OfferId::Remove)
        .take(2)
        .cloned()
        .collect();
    o.push(Offer {
        id: OfferId::Remove,
        label: words::offer::REMOVE.into(),
        send: None,
    });
    o
}

/// A button's name: its label, with "to" for a dash and without what it costs ("Send pages
/// 1 to 58", "Send as text").
pub fn offer_name(label: &str) -> String {
    let base = match label.rfind(" (") {
        Some(i) if label.ends_with(')') => &label[..i],
        _ => label,
    };
    words::spoken(base)
}

const ROW_PAD_Y: f32 = 6.0;
const ROW_PAD_X: f32 = 8.0;
const ALERT: f32 = 14.0;
/// A small button's height.
const BTN_H: f32 = 24.0;

/// The sentence of a row, laid out in `width`, two lines at most.
fn sentence(ui: &Ui, text: &str, width: f32) -> std::sync::Arc<egui::Galley> {
    let look = look(ui);
    let c = look.colors();
    let mut job =
        egui::text::LayoutJob::single_section(text.to_string(), look.format(Type::Small, c.text));
    job.wrap = egui::text::TextWrapping {
        max_width: width,
        max_rows: 2,
        ..Default::default()
    };
    ui.ctx().fonts_mut(|fonts| fonts.layout_job(job))
}

/// The buttons' total width.
fn buttons_width(ui: &Ui, offers: &[Offer]) -> f32 {
    let look = look(ui);
    let pad = 2.0 * look.tokens().space.sp8;
    offers
        .iter()
        .map(|o| look.text_width(ui.ctx(), &o.label, Type::Small) + pad)
        .sum::<f32>()
        + gap() * offers.len().saturating_sub(1) as f32
}

/// One row's height in `width`: the sentence and the buttons on one line when they fit,
/// else the buttons on a line of their own.
fn row_height(ui: &Ui, f: &TrayFile, width: f32) -> (f32, bool) {
    let look = look(ui);
    let note = f
        .plan
        .as_ref()
        .and_then(|p| p.note.clone())
        .unwrap_or_default();
    let offers = offers(f);
    let bw = buttons_width(ui, &offers);
    let inner = width - 2.0 * ROW_PAD_X;
    let text_room = inner - ALERT - look.tokens().space.sp6;
    let one_line = look.text_width(ui.ctx(), &note, Type::Small);
    let btn_h = BTN_H;
    let wide = text_room - bw - gap() >= one_line.min(text_room * 0.4);
    if wide {
        let g = sentence(ui, &note, text_room - bw - gap());
        (g.size().y.max(btn_h) + 2.0 * ROW_PAD_Y, true)
    } else {
        let g = sentence(ui, &note, text_room);
        (g.size().y + gap() + btn_h + 2.0 * ROW_PAD_Y, false)
    }
}

/// The height the choice rows take in `width`, with the gap above each; 0 without any.
pub fn choice_height(ui: &Ui, tray: &Tray, width: f32) -> f32 {
    let list = choosing(tray);
    if list.is_empty() {
        return 0.0;
    }
    let look = look(ui);
    let max = low_view::Tokens::get().limits.choice_rows;
    let mut h = 0.0;
    for f in list.iter().take(max) {
        h += row_height(ui, f, width).0 + gap();
    }
    if list.len() > max {
        h += look.line(Type::Small) + gap();
    }
    h
}

/// Draw the choice rows from `top` in a column `width` wide at `left`.
pub fn choice_rows(
    ui: &mut Ui,
    left: f32,
    top: f32,
    width: f32,
    props: &TrayProps<'_>,
    out: &mut Vec<TrayAction>,
) {
    let list = choosing(props.tray);
    if list.is_empty() {
        return;
    }
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let max = t.limits.choice_rows;
    let mut y = top;
    for f in list.iter().take(max) {
        let (h, wide) = row_height(ui, f, width);
        let rect = Rect::from_min_size(pos2(left, y), vec2(width, h));
        let error = f.plan.as_ref().is_some_and(|p| p.level == Level::Error);
        let name = words::choice_name(&f.name);
        let note = f
            .plan
            .as_ref()
            .and_then(|p| p.note.clone())
            .unwrap_or_default();
        let mut child = ui.new_child(
            UiBuilder::new()
                .id_salt(tray_id(props.text_id).with(("choice", f.token)))
                .max_rect(rect)
                .accessibility_role(Role::Group)
                .accessibility_label(name.as_str()),
        );
        let gid = child.unique_id();
        let spoken = words::spoken(&note);
        child
            .ctx()
            .accesskit_node_builder(gid, |n| n.set_value(spoken.clone()));
        let p = child.painter().clone();
        p.rect_filled(
            rect,
            theme::corner(t.radius.sm),
            if error { c.error_soft } else { c.warning_soft },
        );
        let offers = offers(f);
        let bw = buttons_width(&child, &offers);
        let inner = rect.shrink2(vec2(ROW_PAD_X, ROW_PAD_Y));
        let text_x = inner.left() + ALERT + t.space.sp6;
        let text_room = inner.right() - text_x - if wide { bw + gap() } else { 0.0 };
        let g = sentence(&child, &note, text_room);
        let line_h = look.line(Type::Small);
        let btn_h = BTN_H;
        let text_top = if wide {
            inner.center().y - g.size().y / 2.0
        } else {
            inner.top()
        };
        icons::paint(
            &p,
            Icon::Alert,
            pos2(inner.left() + ALERT / 2.0, text_top + line_h / 2.0),
            ALERT,
            if error { c.error } else { c.warning },
        );
        p.galley(pos2(text_x, text_top), g.clone(), c.text);
        let row_rect = if wide {
            Rect::from_min_max(
                pos2(inner.right() - bw, inner.center().y - btn_h / 2.0),
                pos2(inner.right(), inner.center().y + btn_h / 2.0),
            )
        } else {
            Rect::from_min_max(pos2(inner.right() - bw, inner.bottom() - btn_h), inner.max)
        };
        let mut row = child.new_child(
            UiBuilder::new()
                .max_rect(row_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        row.spacing_mut().item_spacing.x = gap();
        if !props.enabled {
            row.disable();
        }
        for o in offers {
            let b = Button::new(o.label.clone()).small();
            let b = if o.id == OfferId::Remove {
                b.ghost()
            } else {
                b
            };
            let resp = row.add(b);
            let name = offer_name(&o.label);
            row.ctx()
                .accesskit_node_builder(resp.id, |n| n.set_label(name.clone()));
            if resp.clicked() {
                out.push(TrayAction::Choice(f.token, o.clone()));
            }
        }
        y += h + gap();
    }
    if list.len() > max {
        let more = list.len() - max;
        let text = if more == 1 {
            "1 more file needs a choice".to_string()
        } else {
            format!("{more} more files need a choice")
        };
        let g = look.layout(ui.ctx(), text, Type::Small, c.text_muted, Fit::Extend);
        ui.painter().galley(pos2(left, y), g, c.text_muted);
    }
}

/// The part a "Choose pages…" popover sets.
pub fn pages_part(pages: [u32; 2]) -> FilePart {
    FilePart {
        pages: Some(pages),
        lines: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_button_is_named_by_its_label_with_to_and_without_its_cost() {
        assert_eq!(offer_name("Send pages 1–58"), "Send pages 1 to 58");
        assert_eq!(offer_name("Send as text (96K tok)"), "Send as text");
        assert_eq!(offer_name("Remove"), "Remove");
    }
}
