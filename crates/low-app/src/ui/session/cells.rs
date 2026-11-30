//! Message blocks (ui-spec.md 5.19): user, assistant, notice, error, divider and report
//! cells, and the line that ends a finished turn.
//!
//! Each block is laid out first (`*_layout`, a function of its cell, the width and the
//! look, so the transcript can cache it by cell version and knows its height before it
//! draws) and then drawn (`*_paint`), which reports what the user did.

use super::filechip::{self, ChipAction};
use super::md::{self, char_rects};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, Fit, Look, Type};
use crate::ui::widgets::{Button, IconButton, Menu, MenuEntry, MenuItem};
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Color32, Context, Galley, Id, Label, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
    pos2, vec2,
};
use low_types::{Attachment, Level};
use std::sync::Arc;

/// The bubble's padding (ui-spec.md 5.19).
const BUBBLE_PAD_X: f32 = 14.0;
const BUBBLE_PAD_Y: f32 = 9.0;
/// A small button is 24 high, with 8 of padding (ui-spec.md 5.2).
const SMALL_BUTTON: f32 = 24.0;
const SMALL_BUTTON_PAD: f32 = 8.0;
/// The line that ends a finished turn.
pub const FOOT: f32 = 24.0;
/// An error block's padding.
const ERROR_PAD_X: f32 = 12.0;
const ERROR_PAD_Y: f32 = 10.0;
/// A report's header.
const REPORT_HEADER: f32 = 32.0;
const REPORT_PAD_X: f32 = 12.0;
const REPORT_PAD_Y: f32 = 10.0;

// ---------------------------------------------------------------------------------------
// User messages

/// A run of a user's message: text as typed, `code` between backticks, an `@path`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    Text(String),
    Code(String),
    Mention(String),
}

/// What ends a mention but is not part of the path: `see @src/lib.rs, then…`.
const MENTION_TRAIL: &[char] = &['.', ',', ';', ':', '!', '?', ')', ']', '}', '"', '\''];

/// Cut a user's message into runs: text between a pair of backticks on one line is code,
/// and `@` at the start or after a space begins a mention up to the next space.
pub fn runs(text: &str) -> Vec<Run> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut buf = String::new();
    let flush = |buf: &mut String, out: &mut Vec<Run>| {
        if !buf.is_empty() {
            out.push(Run::Text(std::mem::take(buf)));
        }
    };
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '`'
            && let Some(j) = (i + 1..chars.len()).find(|&j| chars[j] == '`' || chars[j] == '\n')
            && chars[j] == '`'
            && j > i + 1
        {
            flush(&mut buf, &mut out);
            out.push(Run::Code(chars[i + 1..j].iter().collect()));
            i = j + 1;
            continue;
        }
        if ch == '@' && (i == 0 || chars[i - 1].is_whitespace()) {
            let j = (i + 1..chars.len())
                .find(|&j| chars[j].is_whitespace())
                .unwrap_or(chars.len());
            let mut path: String = chars[i + 1..j].iter().collect();
            let mut trail = String::new();
            while let Some(last) = path.chars().last().filter(|c| MENTION_TRAIL.contains(c)) {
                path.pop();
                trail.insert(0, last);
            }
            if !path.is_empty() {
                flush(&mut buf, &mut out);
                out.push(Run::Mention(path));
                buf.push_str(&trail);
                i = j;
                continue;
            }
        }
        buf.push(ch);
        i += 1;
    }
    flush(&mut buf, &mut out);
    out
}

/// A user message laid out: the bubble at the right of the column, at most 85 % of it.
pub struct UserLayout {
    pub galley: Arc<Galley>,
    /// The bubble, relative to the block.
    pub bubble: Rect,
    /// The file chips, relative to the galley, with their paths.
    pub chips: Vec<(Rect, String)>,
    /// The fills behind code, relative to the galley.
    pub code_bg: Vec<Rect>,
    /// The message's lines, when only the first ones are shown.
    pub cut: Option<usize>,
    /// "Show all n lines", relative to the block.
    pub more: Option<Rect>,
    pub height: f32,
    /// The window is compact: the bubble may fill the column, and its buttons sit on a
    /// capsule over its corner.
    pub compact: bool,
    /// The images the message carried: their tiles at the bubble's top, before the text.
    pub images: u32,
    /// "Steered" above the bubble: the user sent it with "Send now" while a turn ran.
    pub steered: Option<Arc<Galley>>,
    /// The message's attached files, a group above the bubble (plan-attachments 7.8).
    pub files: super::files_view::Group,
    /// Where "Steered" goes, relative to the block (above the bubble, under the files).
    pub steered_y: f32,
    /// A message of files alone: no bubble.
    pub no_bubble: bool,
}

/// The space the image tiles take above a message's text.
fn tiles_h(images: u32) -> f32 {
    if images == 0 {
        0.0
    } else {
        OLD_TILE + low_view::tokens::Tokens::get().space.sp4
    }
}

/// The tile of an image an older LOW sent inline (the log holds its bytes, the cell only
/// a count): 40 square, the `image` icon.
const OLD_TILE: f32 = 40.0;

/// The tiles of a message's inline images (an older LOW's), 4 apart.
fn old_image_tiles(ui: &mut egui::Ui, at: egui::Pos2, n: u32, id: egui::Id) {
    let look = crate::ui::theme::look(ui);
    let t = look.tokens();
    let c = look.colors();
    let gap = t.space.sp4;
    for k in 0..n {
        let r = Rect::from_min_size(
            pos2(at.x + k as f32 * (OLD_TILE + gap), at.y),
            vec2(OLD_TILE, OLD_TILE),
        );
        ui.painter()
            .rect_filled(r, crate::ui::theme::corner(t.radius.xs), c.hover);
        crate::ui::icons::paint(
            ui.painter(),
            crate::ui::icons::Icon::Image,
            r.center(),
            t.size.fixed.icon,
            c.text_muted,
        );
        ui.interact(r, id.with(("image", k)), egui::Sense::hover())
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Image"));
    }
}

/// The width the tiles of `n` inline images take.
fn old_images_width(n: u32) -> f32 {
    let gap = low_view::tokens::Tokens::get().space.sp4;
    n as f32 * OLD_TILE + n.saturating_sub(1) as f32 * gap
}

/// The word above a steered message (ui-spec.md 5.19).
pub const STEERED: &str = "Steered";

impl UserLayout {
    /// Where the text starts in the block.
    pub fn text_at(&self) -> Vec2 {
        self.bubble.min.to_vec2() + vec2(BUBBLE_PAD_X, BUBBLE_PAD_Y + tiles_h(self.images))
    }
}

/// The label of an attachment's chip: its path, and the lines when they are not the whole
/// file (`notes.md:10-12`).
pub fn chip_label(a: &Attachment) -> String {
    match a.range {
        Some([first, last]) => format!("{}:{first}-{last}", a.path),
        None => a.path.clone(),
    }
}

/// The runs of a message as its bubble shows them: a mention is a file chip when it
/// attached a file (one of `attachments`), else it stays text; attachments that no mention
/// in the shown text names follow on a line of their own.
pub fn bubble_runs(text: &str, attachments: &[Attachment]) -> Vec<Run> {
    let mut used = vec![false; attachments.len()];
    let mut out: Vec<Run> = Vec::new();
    for run in runs(text) {
        match run {
            Run::Mention(m) => {
                let hit = attachments
                    .iter()
                    .position(|a| chip_label(a) == m || a.path == filechip::file_of(&m));
                match hit {
                    Some(k) => {
                        used[k] = true;
                        out.push(Run::Mention(m));
                    }
                    None => out.push(Run::Text(format!("@{m}"))),
                }
            }
            other => out.push(other),
        }
    }
    let rest: Vec<String> = attachments
        .iter()
        .zip(&used)
        .filter(|(_, used)| !**used)
        .map(|(a, _)| chip_label(a))
        .collect();
    for (i, label) in rest.into_iter().enumerate() {
        let sep = if i == 0 && !text.is_empty() {
            "\n"
        } else {
            " "
        };
        out.push(Run::Text(sep.into()));
        out.push(Run::Mention(label));
    }
    // Neighbouring text runs are one.
    let mut merged: Vec<Run> = Vec::new();
    for run in out {
        match (merged.last_mut(), run) {
            (Some(Run::Text(a)), Run::Text(b)) => a.push_str(&b),
            (_, run) => merged.push(run),
        }
    }
    merged
}

/// Lay out a user message for a column `width` wide. `whole`: "Show all" was used.
/// `images`: how many images it carried; `steered`: it was sent with "Send now".
#[allow(clippy::too_many_arguments)]
pub fn user_layout(
    ctx: &Context,
    look: &Look,
    text: &str,
    attachments: &[Attachment],
    width: f32,
    compact: bool,
    whole: bool,
    images: u32,
    steered: bool,
) -> UserLayout {
    let t = look.tokens();
    let c = look.colors();
    let lines = text.lines().count().max(1);
    let cut = (lines > t.limits.user_message_lines && !whole).then_some(lines);
    let shown: String = match cut {
        Some(_) => text
            .lines()
            .take(t.limits.user_message_head)
            .collect::<Vec<_>>()
            .join("\n"),
        None => text.to_string(),
    };
    let max_bubble = if compact {
        width
    } else {
        (width * t.layout.bubble_max_frac).floor()
    };
    let text_w = (max_bubble - 2.0 * BUBBLE_PAD_X).max(1.0);
    let mut job = LayoutJob::default();
    let mut code = Vec::new();
    let mut chips = Vec::new();
    let mut chars = 0;
    let mut lead_next = 0.0;
    for run in bubble_runs(&shown, attachments) {
        let (s, mut f, lead, trail) = match &run {
            Run::Text(s) => (s.as_str(), look.format(Type::Body, c.text), 0.0, 0.0),
            Run::Code(s) => {
                let mut f = look.format(Type::Code, c.text);
                f.line_height = look.line_height(Type::Body);
                (s.as_str(), f, 4.0, 4.0)
            }
            Run::Mention(s) => {
                let mut f = look.format(Type::CodeSmall, Color32::TRANSPARENT);
                f.line_height = look.line_height(Type::Body);
                (s.as_str(), f, filechip::lead(look), filechip::trail(look))
            }
        };
        f.valign = egui::Align::Center;
        job.append(s, lead_next + lead, f);
        lead_next = trail;
        let n = s.chars().count();
        match run {
            Run::Code(_) => code.push(chars..chars + n),
            Run::Mention(p) => chips.push((chars..chars + n, p)),
            Run::Text(_) => {}
        }
        chars += n;
    }
    if job.text.is_empty() {
        job.append("", 0.0, look.format(Type::Body, c.text));
    }
    job.wrap = TextWrapping::wrap_at_width(text_w);
    let galley = ctx.fonts_mut(|f| f.layout_job(job));
    let chip_h = t.size.fixed.chip;
    let chips = chips
        .into_iter()
        .filter_map(|(range, path)| {
            let r = *char_rects(&galley, range).first()?;
            let x0 = r.left() - filechip::lead(look);
            let x1 = r.right() + filechip::trail(look);
            let y = r.center().y;
            Some((
                Rect::from_min_max(pos2(x0, y - chip_h / 2.0), pos2(x1, y + chip_h / 2.0)),
                path,
            ))
        })
        .collect();
    let code_bg = code
        .into_iter()
        .flat_map(|range| char_rects(&galley, range))
        .map(|r| r.expand2(vec2(4.0, -1.0)))
        .collect();
    let more_w =
        cut.map(|n| look.text_width(ctx, &show_all_label(n), Type::Small) + 2.0 * SMALL_BUTTON_PAD);
    let tiles = tiles_h(images);
    let inner = vec2(
        galley
            .size()
            .x
            .max(more_w.unwrap_or(0.0))
            .max(old_images_width(images)),
        tiles + galley.size().y + more_w.map_or(0.0, |_| t.space.sp4 + SMALL_BUTTON),
    );
    let steered =
        steered.then(|| look.layout(ctx, STEERED, Type::Micro, c.text_muted, Fit::Extend));
    let above = steered.as_ref().map_or(0.0, |g| g.size().y + t.space.sp2);
    let size = inner + 2.0 * vec2(BUBBLE_PAD_X, BUBBLE_PAD_Y);
    let bubble = Rect::from_min_size(pos2((width - size.x).max(0.0), above), size);
    let more = more_w.map(|w| {
        Rect::from_min_size(
            pos2(
                bubble.left() + BUBBLE_PAD_X,
                bubble.top() + BUBBLE_PAD_Y + tiles + galley.size().y + t.space.sp4,
            ),
            vec2(w, SMALL_BUTTON),
        )
    });
    UserLayout {
        galley,
        bubble,
        chips,
        code_bg,
        cut,
        more,
        height: above + size.y,
        compact,
        images,
        steered,
        files: Default::default(),
        steered_y: 0.0,
        no_bubble: false,
    }
}

impl UserLayout {
    /// Put the message's files above the bubble, 6 apart; with no text, no bubble.
    pub fn with_files(mut self, group: super::files_view::Group, text_empty: bool) -> Self {
        if group.pieces.is_empty() {
            return self;
        }
        let gap = low_view::Tokens::get().space.sp6;
        if text_empty && self.cut.is_none() {
            self.no_bubble = true;
            self.height = group.height;
        } else {
            let down = group.height + gap;
            self.bubble = self.bubble.translate(vec2(0.0, down));
            self.more = self.more.map(|r| r.translate(vec2(0.0, down)));
            self.steered_y += down;
            self.height += down;
        }
        self.files = group;
        self
    }
}

fn show_all_label(lines: usize) -> String {
    format!("Show all {} lines", low_view::format::count(lines as u64))
}

/// What the user did on a user message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UserOutcome {
    Copy,
    Rewind,
    ShowAll,
    Chip(ChipAction, String),
    /// An item of its menu that every block shares.
    Block(BlockItem),
}

/// An item of a block's menu (ui-spec.md 7.5) beyond its own Copy and Rewind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockItem {
    /// An answer's "Copy reply".
    CopyReply,
    /// A tool call's "Copy output".
    CopyOutput,
    /// Copy the block's handle (`#6.3`).
    CopyReference,
    /// Put the handle and the block's first line in the composer, as a quote.
    QuoteInReply,
    /// A new session from the log up to this block (`sessions.fork`).
    ForkFromHere,
    /// `low://session/<id>#6.3`.
    CopyLink,
}

impl BlockItem {
    pub fn label(self) -> &'static str {
        use crate::ui::a11y::names;
        match self {
            BlockItem::CopyReply => names::COPY_REPLY,
            BlockItem::CopyOutput => names::COPY_OUTPUT,
            BlockItem::CopyReference => names::COPY_REFERENCE_ITEM,
            BlockItem::QuoteInReply => names::QUOTE_IN_REPLY,
            BlockItem::ForkFromHere => names::FORK_FROM_HERE,
            BlockItem::CopyLink => names::COPY_LINK,
        }
    }
}

/// The shared items of a block's menu, in the order of 7.5: a user message's after its Copy
/// (and before Rewind); an answer's with "Copy reply" first; a tool call's with "Copy
/// output" first. Reference items need a handle, "Fork from here" a transcript item.
pub fn block_items(cell: &low_view::Cell) -> Vec<BlockItem> {
    use low_view::CellKind;
    let mut v = Vec::new();
    match cell.kind {
        CellKind::Assistant => v.push(BlockItem::CopyReply),
        CellKind::Tool => v.push(BlockItem::CopyOutput),
        _ => {}
    }
    if cell.handle.is_some() {
        v.push(BlockItem::CopyReference);
        v.push(BlockItem::QuoteInReply);
    }
    if cell.item.is_some() && matches!(cell.kind, CellKind::User | CellKind::Assistant) {
        v.push(BlockItem::ForkFromHere);
    }
    if cell.handle.is_some() {
        v.push(BlockItem::CopyLink);
    }
    v
}

/// "Quote in reply": the block's first line as a quote with its handle, then a blank line
/// for the reply: `> cargo test -p parser (#6.3)`.
pub fn quote(handle: &low_types::Handle, cell: &low_view::Cell) -> String {
    use low_view::CellKind;
    let first = match cell.kind {
        CellKind::Tool => cell.label.clone().unwrap_or_else(|| cell.title.clone()),
        _ => cell
            .text
            .trim()
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_string(),
    };
    format!("> {first} ({handle})\n\n")
}

/// Draw a user message in its block `rect`. `buttons`: the pointer is over the block or it
/// has focus, so Copy and Rewind show. `rewind`: the message has a checkpoint (and so it
/// can be forked from). `handle`: it has a handle, so its menu offers references.
#[allow(clippy::too_many_arguments)]
pub fn user_paint(
    ui: &mut Ui,
    rect: Rect,
    l: &UserLayout,
    id: Id,
    buttons: bool,
    rewind: bool,
    handle: bool,
    out: &mut Vec<UserOutcome>,
) {
    let look = theme::look(ui);
    let t = look.tokens();
    let c = look.colors();
    let o = rect.min.to_vec2();
    let bubble = l.bubble.translate(o);
    if l.no_bubble {
        return;
    }
    if let Some(g) = &l.steered {
        ui.painter().galley(
            pos2(bubble.right() - g.size().x, rect.top() + l.steered_y),
            g.clone(),
            c.text_muted,
        );
    }
    ui.painter()
        .rect_filled(bubble, theme::corner(t.radius.xl), c.user_bubble);
    if l.images > 0 {
        old_image_tiles(
            ui,
            bubble.min + vec2(BUBBLE_PAD_X, BUBBLE_PAD_Y),
            l.images,
            id.with("images"),
        );
    }
    let text_at = rect.min + l.text_at();
    for r in &l.code_bg {
        ui.painter().rect_filled(
            r.translate(text_at.to_vec2()),
            theme::corner(t.radius.xs),
            c.hover,
        );
    }
    let text_rect = Rect::from_min_size(text_at, l.galley.size());
    let label = ui
        .new_child(
            UiBuilder::new()
                .max_rect(text_rect)
                .id_salt(id.with("text")),
        )
        .add(Label::new(l.galley.clone()).selectable(true));
    for (k, (r, path)) in l.chips.iter().enumerate() {
        if let Some(a) = filechip::show(
            ui,
            r.translate(text_at.to_vec2()),
            path,
            id.with(("chip", k)),
        ) {
            out.push(UserOutcome::Chip(a, path.clone()));
        }
    }
    if let (Some(n), Some(r)) = (l.cut, l.more)
        && ui
            .place(
                r.translate(o),
                Button::new(show_all_label(n)).ghost().small(),
            )
            .clicked()
    {
        out.push(UserOutcome::ShowAll);
    }
    // Copy and Rewind: beside the bubble, level with its first line; in a compact window
    // on a capsule over its top right corner.
    // Copy · Copy reference · Quote in reply · Fork from here · Copy link · Rewind to
    // here… (7.5).
    let mut items = vec![UserOutcome::Copy];
    if handle {
        items.push(UserOutcome::Block(BlockItem::CopyReference));
        items.push(UserOutcome::Block(BlockItem::QuoteInReply));
    }
    if rewind {
        items.push(UserOutcome::Block(BlockItem::ForkFromHere));
    }
    if handle {
        items.push(UserOutcome::Block(BlockItem::CopyLink));
    }
    if rewind {
        items.push(UserOutcome::Rewind);
    }
    let entries: Vec<MenuEntry> = items
        .iter()
        .map(|o| {
            MenuEntry::from(MenuItem::new(match o {
                UserOutcome::Copy => "Copy",
                UserOutcome::Rewind => "Rewind to here…",
                UserOutcome::Block(b) => b.label(),
                _ => "",
            }))
        })
        .collect();
    if let Some(k) = Menu::new(&entries).context(ui, &label) {
        out.push(items[k].clone());
    }
    if !buttons {
        return;
    }
    let side = SMALL_BUTTON;
    let gap = t.space.sp4;
    let n = 1 + usize::from(rewind);
    let row_w = n as f32 * side + (n - 1) as f32 * gap;
    let (x0, y) = if l.compact {
        let pad = t.space.sp2;
        let cap = Rect::from_min_size(
            pos2(
                bubble.right() - row_w - 2.0 * pad,
                bubble.top() - side / 2.0 - pad,
            ),
            vec2(row_w + 2.0 * pad, side + 2.0 * pad),
        );
        ui.painter().rect(
            cap,
            theme::corner(t.radius.pill),
            c.overlay,
            Stroke::new(t.stroke.hairline, c.border),
            StrokeKind::Inside,
        );
        (cap.left() + pad, cap.center().y)
    } else {
        let first_line = BUBBLE_PAD_Y + look.size.body_line / 2.0;
        (
            bubble.left() - t.space.sp8 - row_w,
            bubble.top() + first_line,
        )
    };
    let at = |k: usize| {
        Rect::from_min_size(
            pos2(x0 + k as f32 * (side + gap), y - side / 2.0),
            vec2(side, side),
        )
    };
    if ui
        .place(
            at(0),
            IconButton::new(Icon::Copy, "Copy message")
                .small()
                .id(id.with("copy")),
        )
        .clicked()
    {
        out.push(UserOutcome::Copy);
    }
    if rewind
        && ui
            .place(
                at(1),
                IconButton::new(Icon::Undo, "Rewind to here")
                    .small()
                    .id(id.with("rewind")),
            )
            .clicked()
    {
        out.push(UserOutcome::Rewind);
    }
}

// ---------------------------------------------------------------------------------------
// The end of a turn

/// Draw the line that ends a finished turn: "Copy reply" (shown when `copy_shown`) and,
/// for the latest turn, its totals. Returns whether Copy was used.
pub fn foot_paint(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    totals: Option<&str>,
    copy_shown: bool,
    copied: bool,
) -> bool {
    let look = theme::look(ui);
    let t = look.tokens();
    let c = look.colors();
    let side = SMALL_BUTTON;
    let mut clicked = false;
    if copy_shown {
        let (icon, name) = if copied {
            (Icon::Check, "Copied")
        } else {
            (Icon::Copy, "Copy reply")
        };
        let r = Rect::from_min_size(
            pos2(rect.left(), rect.center().y - side / 2.0),
            vec2(side, side),
        );
        clicked = ui
            .place(r, IconButton::new(icon, name).small().id(id.with("copy")))
            .clicked();
    }
    if let Some(text) = totals {
        let x = rect.left() + side + t.space.sp8;
        let g = look.layout_numbers(
            ui.ctx(),
            text,
            Type::Small,
            c.text_muted,
            Fit::Truncate(rect.right() - x),
        );
        let r = Rect::from_min_size(pos2(x, rect.center().y - g.size().y / 2.0), g.size());
        ui.painter().galley(r.min, g, c.text_muted);
        let text = text.to_string();
        ui.interact(r, id.with("totals"), Sense::hover())
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &text));
    }
    clicked
}

// ---------------------------------------------------------------------------------------
// Notices and errors

/// A line from LOW itself: information, a warning, or an error block.
pub struct NoticeLayout {
    pub level: Level,
    pub galley: Arc<Galley>,
    pub height: f32,
}

/// Lay out a notice for a column `width` wide.
pub fn notice_layout(
    ctx: &Context,
    look: &Look,
    level: Level,
    text: &str,
    width: f32,
) -> NoticeLayout {
    let t = look.tokens();
    let c = look.colors();
    let icon = t.size.fixed.icon_sm;
    let (galley, height) = match level {
        Level::Info => {
            let g = look.layout(ctx, text, Type::Small, c.text_muted, Fit::Wrap(width));
            let h = g.size().y;
            (g, h)
        }
        Level::Warn => {
            let w = width - icon - t.space.sp8;
            let g = look.layout(ctx, text, Type::Small, c.text, Fit::Wrap(w));
            let h = g.size().y.max(icon);
            (g, h)
        }
        Level::Error => {
            let w = width - 2.0 * ERROR_PAD_X - icon - t.space.sp8;
            let g = look.layout(ctx, text, Type::Ui, c.text, Fit::Wrap(w));
            let h = ERROR_PAD_Y + g.size().y + t.space.sp8 + SMALL_BUTTON + ERROR_PAD_Y;
            (g, h)
        }
    };
    NoticeLayout {
        level,
        galley,
        height,
    }
}

/// Lay out a note row: a progress note with no call after it (ui-spec.md 5.20), one line in
/// `small` `quiet` that wraps when long. It is drawn as an information notice.
pub fn note_layout(ctx: &Context, look: &Look, text: &str, width: f32) -> NoticeLayout {
    let g = look.layout(
        ctx,
        text,
        Type::Small,
        look.colors().quiet,
        Fit::Wrap(width),
    );
    NoticeLayout {
        level: Level::Info,
        height: g.size().y,
        galley: g,
    }
}

/// Draw a notice; an error block offers "Copy details". Returns whether it was used.
pub fn notice_paint(ui: &mut Ui, rect: Rect, l: &NoticeLayout, id: Id) -> bool {
    let look = theme::look(ui);
    let t = look.tokens();
    let c = look.colors();
    let icon = t.size.fixed.icon_sm;
    let text = l.galley.text().to_string();
    let place_text = |ui: &mut Ui, at: egui::Pos2| {
        ui.new_child(
            UiBuilder::new()
                .max_rect(Rect::from_min_size(at, l.galley.size()))
                .id_salt(id.with("text")),
        )
        .add(Label::new(l.galley.clone()).selectable(true));
    };
    match l.level {
        Level::Info => {
            place_text(ui, rect.min);
            false
        }
        Level::Warn => {
            let first = l.galley.rows.first().map_or(icon, |r| r.size.y);
            icons::paint(
                ui.painter(),
                Icon::Alert,
                pos2(rect.left() + icon / 2.0, rect.top() + first / 2.0),
                icon,
                c.warning,
            );
            place_text(ui, rect.min + vec2(icon + t.space.sp8, 0.0));
            false
        }
        Level::Error => {
            // Calm: `surface` with a 2 pt `error` rule, no red fill (plan-frontier 1.2).
            ui.painter()
                .rect_filled(rect, theme::corner(t.radius.md), c.surface);
            crate::ui::problems::paint_rule(ui.painter(), rect, &look);
            let first = l.galley.rows.first().map_or(icon, |r| r.size.y);
            let top = rect.top() + ERROR_PAD_Y;
            icons::paint(
                ui.painter(),
                Icon::Error,
                pos2(rect.left() + ERROR_PAD_X + icon / 2.0, top + first / 2.0),
                icon,
                c.error,
            );
            let mut x = rect.left() + ERROR_PAD_X + icon + t.space.sp8;
            place_text(ui, pos2(x, top));
            let y = top + l.galley.size().y + t.space.sp8;
            // A ChatGPT plan's usage limit: "Manage usage" first (OpenAI's guidelines).
            if text.contains(low_types::CHATGPT_USAGE_URL) {
                let m = Button::new(low_view::app::chatgpt::MANAGE_USAGE)
                    .primary()
                    .small();
                let w = m.width(ui);
                let r = Rect::from_min_size(pos2(x, y), vec2(w, SMALL_BUTTON));
                if ui.place(r, m).clicked() {
                    ui.ctx()
                        .open_url(egui::OpenUrl::new_tab(low_types::CHATGPT_USAGE_URL));
                }
                x += w + t.space.sp8;
            }
            let b = Button::new("Copy details").small();
            let w = b.width(ui);
            let r = Rect::from_min_size(pos2(x, y), vec2(w, SMALL_BUTTON));
            let used = ui.place(r, b).clicked();
            let _ = &text;
            used
        }
    }
}

// ---------------------------------------------------------------------------------------
// Dividers

/// A seam in time (a compaction, a cleared context): a label in `small` `quiet` between two
/// `border_subtle` lines (plan-design-pass 2.3).
pub struct DividerLayout {
    pub galley: Arc<Galley>,
    pub height: f32,
}

pub fn divider_layout(ctx: &Context, look: &Look, text: &str) -> DividerLayout {
    let c = look.colors();
    let galley = look.layout(ctx, text, Type::Small, c.quiet, Fit::Extend);
    let height = galley.size().y.max(look.line(Type::Small));
    DividerLayout { galley, height }
}

pub fn divider_paint(ui: &mut Ui, rect: Rect, l: &DividerLayout, id: Id) {
    let look = theme::look(ui);
    let t = look.tokens();
    let c = look.colors();
    let gap = t.space.sp12;
    let w = l.galley.size().x;
    let x = rect.center().x - w / 2.0;
    let y = rect.center().y;
    let stroke = Stroke::new(t.stroke.hairline, c.border_subtle);
    ui.painter().hline(rect.left()..=x - gap, y, stroke);
    ui.painter().hline(x + w + gap..=rect.right(), y, stroke);
    let r = Rect::from_min_size(pos2(x, y - l.galley.size().y / 2.0), l.galley.size());
    ui.painter().galley(r.min, l.galley.clone(), c.text_muted);
    let text = l.galley.text().to_string();
    ui.interact(r, id.with("divider"), Sense::hover())
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &text));
}

// ---------------------------------------------------------------------------------------
// Reports

/// The answer to `/context` or `/stats`: a card with a disclosure header and the text in
/// `code_small`, scrolling sideways.
pub struct ReportLayout {
    pub title: Arc<Galley>,
    pub open: bool,
    pub body: Option<Arc<Galley>>,
    pub height: f32,
}

pub fn report_layout(
    ctx: &Context,
    look: &Look,
    title: &str,
    text: &str,
    open: bool,
) -> ReportLayout {
    let c = look.colors();
    let line = look.tokens().stroke.hairline;
    let title = look.layout(ctx, title, Type::UiStrong, c.text_strong, Fit::Extend);
    let body =
        open.then(|| look.layout(ctx, text.trim_end(), Type::CodeSmall, c.text, Fit::Extend));
    let height = line
        + REPORT_HEADER
        + body
            .as_ref()
            .map_or(0.0, |b| line + 2.0 * REPORT_PAD_Y + b.size().y)
        + line;
    ReportLayout {
        title,
        open,
        body,
        height,
    }
}

/// Draw a report. Returns whether its header was used to open or close it.
pub fn report_paint(ui: &mut Ui, rect: Rect, l: &ReportLayout, id: Id) -> bool {
    let look = theme::look(ui);
    let t = look.tokens();
    let c = look.colors();
    let line = t.stroke.hairline;
    ui.painter().rect(
        rect,
        theme::corner(t.radius.md),
        c.surface,
        Stroke::new(line, c.border_subtle),
        StrokeKind::Inside,
    );
    let head = Rect::from_min_size(
        rect.min + vec2(line, line),
        vec2(rect.width() - 2.0 * line, REPORT_HEADER),
    );
    let resp = ui.interact(head, id.with("head"), Sense::click());
    let st = crate::ui::widgets::state(ui, &resp, true, None);
    if st.hovered {
        ui.painter().rect_filled(head, 0.0, c.hover);
    }
    let chevron = if l.open {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    let s = 12.0;
    let x = head.left() + t.space.sp8;
    icons::paint(
        ui.painter(),
        chevron,
        pos2(x + s / 2.0, head.center().y),
        s,
        c.text_muted,
    );
    let tx = x + s + t.space.sp8;
    ui.painter().galley(
        pos2(tx, head.center().y - l.title.size().y / 2.0),
        l.title.clone(),
        c.text_strong,
    );
    let title = l.title.text().to_string();
    let open = l.open;
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &title));
    ui.ctx()
        .accesskit_node_builder(resp.id, |n| n.set_expanded(open));
    if st.ring {
        crate::ui::widgets::focus_ring_inside(ui.painter(), head, t.radius.sm, &look);
    }
    if let Some(body) = &l.body {
        let top = head.bottom();
        ui.painter().hline(
            rect.x_range(),
            top + line / 2.0,
            Stroke::new(line, c.border_subtle),
        );
        let area = Rect::from_min_max(
            pos2(rect.left() + line, top + line),
            pos2(rect.right() - line, rect.bottom() - line),
        );
        let mut child = ui.new_child(UiBuilder::new().max_rect(area).id_salt(id.with("body")));
        child.set_clip_rect(area.intersect(ui.clip_rect()));
        egui::ScrollArea::horizontal()
            .id_salt(id.with("x"))
            .auto_shrink([false, true])
            .show(&mut child, |ui| {
                let size = body.size() + 2.0 * vec2(REPORT_PAD_X, REPORT_PAD_Y);
                let (r, _) = ui.allocate_exact_size(size, Sense::hover());
                ui.place(
                    Rect::from_min_size(r.min + vec2(REPORT_PAD_X, REPORT_PAD_Y), body.size()),
                    Label::new(body.clone()).selectable(true),
                );
            });
    }
    resp.clicked()
        || (resp.has_focus()
            && ui.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Space)))
}

// ---------------------------------------------------------------------------------------

/// The markdown of a turn's reply, for "Copy reply": its assistant cells, one after another.
pub fn reply_text(cells: &[low_view::Cell]) -> String {
    cells
        .iter()
        .filter(|c| c.kind == low_view::CellKind::Assistant)
        .map(|c| c.text.trim())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The md module draws assistant messages; this keeps its outcome type in one place.
pub use md::MdOutcome as AssistantOutcome;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_users_message_keeps_code_and_mentions_apart() {
        use Run::*;
        assert_eq!(
            runs("Fix `tokens_after_comment` in @tests/parser.rs, then run @src/lib.rs:4-9."),
            vec![
                Text("Fix ".into()),
                Code("tokens_after_comment".into()),
                Text(" in ".into()),
                Mention("tests/parser.rs".into()),
                Text(", then run ".into()),
                Mention("src/lib.rs:4-9".into()),
                Text(".".into()),
            ]
        );
        assert_eq!(
            runs("mail me@example.org"),
            vec![Text("mail me@example.org".into())]
        );
        assert_eq!(runs("a ` b\nc ` d"), vec![Text("a ` b\nc ` d".into())]);
        assert_eq!(runs("@"), vec![Text("@".into())]);
    }

    #[test]
    fn mentions_that_attached_a_file_are_chips() {
        use Run::*;
        let att = |path: &str, range| Attachment {
            path: path.into(),
            range,
            lines: 3,
        };
        let a = [att("src/lib.rs", None), att("notes.md", Some([10, 12]))];
        assert_eq!(chip_label(&a[1]), "notes.md:10-12");
        assert_eq!(
            bubble_runs("see @src/lib.rs:1-3 and @nope", &a),
            vec![
                Text("see ".into()),
                Mention("src/lib.rs:1-3".into()),
                Text(" and @nope\n".into()),
                Mention("notes.md:10-12".into()),
            ]
        );
        assert_eq!(bubble_runs("@x", &[]), vec![Text("@x".into())]);
    }
}
