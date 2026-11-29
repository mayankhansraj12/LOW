//! Code blocks (ui-spec.md 5.22): radius `r.md`, `surface`, a 1 pt `border_subtle` outline;
//! a bar 28 high with the language and a Copy button; the body in `code` type, padded
//! 10 x 12, scrolling sideways (or wrapped with a hanging indent of two characters when
//! "Wrap code" is on); past 40 lines the first 24 and a foot with "Show all n lines".
//!
//! Syntax classes (`low_view::highlight`) colour a block once it is complete, when it has at
//! most `limits.highlight_max_lines` lines, outside low-memory mode, and when its language
//! is known; otherwise the text stays in the plain `code` colour. The lexer runs only when
//! the block may be coloured, and its tokens are cached by language and code, so laying a
//! block out again for a new width does not lex it again. [`layout_with`] takes classes
//! from anywhere.

use crate::ui::icons::Icon;
use crate::ui::theme::{self, Fit, Look, Type};
use crate::ui::widgets::{Button, IconButton};
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Color32, Context, Galley, Id, Label, Pos2, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2,
};
use std::ops::Range;
use std::sync::Arc;

/// The bar above the body and the foot below a cut block (ui-spec.md 5.22).
const BAR: f32 = 28.0;
const FOOT: f32 = 28.0;
const BAR_PAD_LEFT: f32 = 12.0;
const BAR_PAD_RIGHT: f32 = 4.0;
const BODY_PAD_X: f32 = 12.0;
const BODY_PAD_Y: f32 = 10.0;
/// The hanging indent of wrapped lines, in characters.
const HANGING: usize = 2;

/// The classes of highlighted code (ui-spec.md 3.3), each coloured by its role in
/// `[syntax]`; comments are drawn in italic.
pub use low_view::highlight::Class;

/// The colour of a class in a look: its role in `[syntax]` (ui-spec.md 3.3).
pub fn color(class: Class, look: &Look) -> Color32 {
    let s = &look.tokens().syntax;
    let role = match class {
        Class::Plain => &s.plain,
        Class::Keyword => &s.keyword,
        Class::String => &s.string,
        Class::Number => &s.number,
        Class::Type => &s.r#type,
        Class::Func => &s.func,
        Class::Comment => &s.comment,
        Class::Punct => &s.punct,
    };
    look.palette
        .color(role)
        .map(theme::color)
        .unwrap_or_else(|| look.colors().code)
}

/// The classes of each line of a block: byte ranges of the line and their class.
pub type Classes = Vec<Vec<(Range<usize>, Class)>>;

/// The syntax classes of a block's lines, if the highlighter knows its language and the
/// block is short enough (`low_view::highlight`).
pub fn classes(lang: &str, lines: &[&str]) -> Option<Classes> {
    if !low_view::highlight::known(lang) || lines.len() > low_view::highlight::MAX_LINES {
        return None;
    }
    let code = lines.join("\n");
    let tokens = low_view::highlight::cached(lang, &code);
    let by_line = low_view::highlight::by_line(&code, &tokens);
    Some(
        by_line
            .into_iter()
            .map(|line| {
                line.into_iter()
                    .filter(|t| t.class != Class::Plain)
                    .map(|t| (t.start..t.end, t.class))
                    .collect()
            })
            .collect(),
    )
}

/// The block may be coloured (ui-spec.md 5.22): complete, short enough, and not in
/// low-memory mode.
fn may_color(look: &Look, input: &CodeInput<'_>) -> bool {
    let t = look.tokens();
    input.complete
        && input.lines.len() <= t.limits.highlight_max_lines
        && !(look.low_memory && !t.low_memory.highlight)
}

/// What a code block is laid out from.
#[derive(Clone, Copy)]
pub struct CodeInput<'a> {
    pub lang: &'a str,
    pub lines: &'a [&'a str],
    /// The block's width.
    pub width: f32,
    /// The block is complete (not the open fence of a streaming reply).
    pub complete: bool,
    /// "Show all n lines" was used.
    pub whole: bool,
    /// Settings › Appearance › Wrap code.
    pub wrap: bool,
}

/// A code block laid out for a width.
pub struct CodeLayout {
    pub lang: String,
    /// The whole code, for Copy.
    pub code: String,
    pub lines: usize,
    /// Lines shown: all, or the first `limits.code_block_head` of a long block.
    pub shown: usize,
    pub body: Arc<Galley>,
    /// The body is coloured by syntax classes.
    pub colored: bool,
    pub height: f32,
}

impl CodeLayout {
    /// The block is cut: a foot offers the rest.
    pub fn cut(&self) -> bool {
        self.shown < self.lines
    }

    /// Where the body's lines start, relative to the block.
    pub fn body_left(&self) -> f32 {
        theme_line() + BODY_PAD_X
    }

    /// The height of the body's last line.
    pub fn line_height(&self) -> f32 {
        self.body.rows.last().map_or(18.0, |r| r.size.y)
    }

    /// The end of the body's last line, relative to the block (for the ink edge).
    pub fn end(&self) -> Pos2 {
        let x0 = theme_line() + BODY_PAD_X;
        let y0 = theme_line() + BAR + theme_line() + BODY_PAD_Y;
        match self.body.rows.last() {
            Some(row) => {
                let x = row.glyphs.last().map_or(0.0, |g| g.max_x());
                pos2(x0 + row.pos.x + x, y0 + row.pos.y + row.size.y / 2.0)
            }
            None => pos2(x0, y0 + self.body.size().y / 2.0),
        }
    }
}

fn theme_line() -> f32 {
    low_view::Tokens::get().stroke.hairline
}

/// Lay out a code block, with the classes [`classes`] finds when it may be coloured.
pub fn layout(ctx: &Context, look: &Look, input: CodeInput<'_>) -> CodeLayout {
    let found = if may_color(look, &input) {
        classes(input.lang, input.lines)
    } else {
        None
    };
    layout_with(ctx, look, input, found.as_ref())
}

/// Lay out a code block coloured by `classes` where the rules of ui-spec.md 5.22 allow.
pub fn layout_with(
    ctx: &Context,
    look: &Look,
    input: CodeInput<'_>,
    classes: Option<&Classes>,
) -> CodeLayout {
    let t = look.tokens();
    let c = look.colors();
    let n = input.lines.len();
    let cut = n > t.limits.code_block_lines && !input.whole;
    let shown = if cut { t.limits.code_block_head } else { n };
    let colored = classes.is_some() && may_color(look, &input);
    let plain = look.format(Type::Code, c.code);
    let mut job = LayoutJob::default();
    let cols = if input.wrap {
        let char_w = look.text_width(ctx, "0", Type::Code).max(1.0);
        let inner = input.width - 2.0 * (theme_line() + BODY_PAD_X);
        Some(((inner / char_w).floor() as usize).max(HANGING + 8))
    } else {
        None
    };
    for (i, line) in input.lines[..shown].iter().enumerate() {
        if i > 0 {
            job.append("\n", 0.0, plain.clone());
        }
        let runs: Vec<(Range<usize>, Class)> = match classes.filter(|_| colored) {
            Some(cl) => cl.get(i).cloned().unwrap_or_default(),
            None => Vec::new(),
        };
        for (piece, range) in wrap_line(line, cols) {
            if range.start > 0 {
                job.append("\n", 0.0, plain.clone());
                job.append(&" ".repeat(HANGING), 0.0, plain.clone());
            }
            append_classed(&mut job, look, piece, range.start, &runs, &plain);
        }
    }
    if job.text.is_empty() {
        job.append("", 0.0, plain.clone());
    }
    job.wrap = TextWrapping::no_max_width();
    let body = ctx.fonts_mut(|f| f.layout_job(job));
    let line = theme_line();
    let mut height = line + BAR + line + BODY_PAD_Y + body.size().y + BODY_PAD_Y + line;
    if cut {
        height += line + FOOT;
    }
    CodeLayout {
        lang: input.lang.to_string(),
        code: input.lines.join("\n"),
        lines: n,
        shown,
        body,
        colored,
        height,
    }
}

/// A line cut into pieces of at most `cols` characters, the pieces after the first `cols -
/// HANGING` (they hang two characters in), each with its byte range in the line.
fn wrap_line(line: &str, cols: Option<usize>) -> Vec<(&str, Range<usize>)> {
    let Some(cols) = cols else {
        return vec![(line, 0..line.len())];
    };
    let mut out = Vec::new();
    let mut start = 0;
    let mut width = cols;
    let mut count = 0;
    for (i, _) in line.char_indices() {
        if count == width {
            out.push((&line[start..i], start..i));
            start = i;
            count = 0;
            width = cols - HANGING;
        }
        count += 1;
    }
    out.push((&line[start..], start..line.len()));
    out
}

/// Append a piece of a line (starting at byte `at` of it), coloured by the runs that cover
/// it.
fn append_classed(
    job: &mut LayoutJob,
    look: &Look,
    piece: &str,
    at: usize,
    runs: &[(Range<usize>, Class)],
    plain: &egui::TextFormat,
) {
    if runs.is_empty() {
        job.append(piece, 0.0, plain.clone());
        return;
    }
    let end = at + piece.len();
    let mut pos = at;
    let push = |job: &mut LayoutJob, range: Range<usize>, class: Class| {
        if range.is_empty() {
            return;
        }
        let mut f = plain.clone();
        f.color = color(class, look);
        f.italics = class == Class::Comment;
        job.append(&piece[range.start - at..range.end - at], 0.0, f);
    };
    for (r, class) in runs {
        let (lo, hi) = (r.start.max(at), r.end.min(end));
        if lo >= hi {
            continue;
        }
        if lo > pos {
            push(job, pos..lo, Class::Plain);
        }
        push(job, lo..hi, *class);
        pos = hi;
    }
    if pos < end {
        push(job, pos..end, Class::Plain);
    }
}

/// What the user did on a code block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeOutcome {
    Copy,
    ShowAll,
}

/// Draw a code block in `rect` (as high as the layout). `copied`: its Copy button shows the
/// `check` glyph and reads "Copied" (for 1.2 s after a copy).
pub fn paint(
    ui: &mut Ui,
    rect: Rect,
    code: &CodeLayout,
    id: Id,
    copied: bool,
) -> Option<CodeOutcome> {
    let look = theme::look(ui);
    let t = look.tokens();
    let c = look.colors();
    let line = t.stroke.hairline;
    let mut out = None;
    let p = ui.painter().clone();
    p.rect(
        rect,
        theme::corner(t.radius.md),
        c.surface,
        Stroke::new(line, c.border_subtle),
        egui::StrokeKind::Inside,
    );
    // The bar: the language, and Copy at the right.
    let bar = Rect::from_min_size(
        rect.min + vec2(line, line),
        vec2(rect.width() - 2.0 * line, BAR),
    );
    if !code.lang.is_empty() {
        let g = look.layout(
            ui.ctx(),
            code.lang.as_str(),
            Type::Micro,
            c.text_muted,
            Fit::Extend,
        );
        p.galley(
            pos2(bar.left() + BAR_PAD_LEFT, bar.center().y - g.size().y / 2.0),
            g,
            c.text_muted,
        );
    }
    let side = 24.0;
    let copy_rect = Rect::from_min_size(
        pos2(
            bar.right() - BAR_PAD_RIGHT - side,
            bar.center().y - side / 2.0,
        ),
        vec2(side, side),
    );
    let (icon, name) = if copied {
        (Icon::Check, "Copied")
    } else {
        (Icon::Copy, "Copy code")
    };
    if ui
        .place(
            copy_rect,
            IconButton::new(icon, name).small().id(id.with("copy")),
        )
        .clicked()
    {
        out = Some(CodeOutcome::Copy);
    }
    p.hline(
        rect.x_range(),
        bar.bottom() + line / 2.0,
        Stroke::new(line, c.border_subtle),
    );
    // The body: sideways scrolling when its lines are wider than the block.
    let body = Rect::from_min_max(
        pos2(rect.left() + line, bar.bottom() + line),
        pos2(
            rect.right() - line,
            bar.bottom() + line + BODY_PAD_Y * 2.0 + code.body.size().y,
        ),
    );
    let inner_w = body.width() - 2.0 * BODY_PAD_X;
    let mut child = ui.new_child(UiBuilder::new().max_rect(body).id_salt(id.with("body")));
    child.set_clip_rect(body.intersect(ui.clip_rect()));
    let label = Label::new(code.body.clone()).selectable(true);
    if code.body.size().x <= inner_w {
        child.place(
            Rect::from_min_size(body.min + vec2(BODY_PAD_X, BODY_PAD_Y), code.body.size()),
            label,
        );
    } else {
        egui::ScrollArea::horizontal()
            .id_salt(id.with("x"))
            .auto_shrink([false, true])
            .show(&mut child, |ui| {
                let (r, _) = ui.allocate_exact_size(
                    vec2(code.body.size().x + 2.0 * BODY_PAD_X, body.height()),
                    Sense::hover(),
                );
                ui.place(
                    Rect::from_min_size(r.min + vec2(BODY_PAD_X, BODY_PAD_Y), code.body.size()),
                    label,
                );
            });
    }
    // The foot of a cut block.
    if code.cut() {
        let foot = Rect::from_min_size(
            pos2(rect.left() + line, body.bottom() + line),
            vec2(rect.width() - 2.0 * line, FOOT),
        );
        p.hline(
            rect.x_range(),
            body.bottom() + line / 2.0,
            Stroke::new(line, c.border_subtle),
        );
        let label = format!(
            "Show all {} lines",
            low_view::format::count(code.lines as u64)
        );
        let b = Button::new(label).ghost().small();
        let w = b.width(ui);
        let r = Rect::from_min_size(
            pos2(foot.left() + BAR_PAD_RIGHT, foot.center().y - 12.0),
            vec2(w, 24.0),
        );
        if ui.place(r, b).clicked() {
            out = Some(CodeOutcome::ShowAll);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_hang_two_characters_in() {
        let pieces: Vec<&str> = wrap_line("abcdefghijkl", Some(5))
            .into_iter()
            .map(|p| p.0)
            .collect();
        assert_eq!(pieces, ["abcde", "fgh", "ijk", "l"]);
        assert_eq!(wrap_line("abc", None)[0].1, 0..3);
    }

    #[test]
    fn classes_take_their_colour_from_the_tokens() {
        let look = Look::new(&low_view::theme::low_dark());
        let c = look.colors();
        assert_eq!(color(Class::Keyword, &look), c.accent);
        assert_eq!(color(Class::String, &look), c.success);
        assert_eq!(color(Class::Comment, &look), c.thinking);
        assert_eq!(color(Class::Plain, &look), c.code);
    }

    #[test]
    fn a_long_block_shows_its_head_and_offers_the_rest() {
        let ctx = Context::default();
        let look = Look::new(&low_view::theme::low_dark());
        let lines: Vec<String> = (0..50).map(|i| format!("line {i}")).collect();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let mut got = None;
        let mut frame = ctx.run_ui(Default::default(), |ui| {
            let input = CodeInput {
                lang: "rust",
                lines: &refs,
                width: 600.0,
                complete: true,
                whole: false,
                wrap: false,
            };
            got = Some((
                layout(ui.ctx(), &look, input),
                layout(
                    ui.ctx(),
                    &look,
                    CodeInput {
                        whole: true,
                        ..input
                    },
                ),
            ));
        });
        frame.textures_delta.clear();
        let (cut, whole) = got.unwrap();
        assert_eq!((cut.shown, cut.lines, cut.cut()), (24, 50, true));
        assert_eq!((whole.shown, whole.cut()), (50, false));
        assert_eq!(cut.body.rows.len(), 24);
        assert!(
            cut.colored && whole.colored,
            "a complete rust block is coloured"
        );
    }

    /// Lay out `code` in `lang`; `complete` and `low_memory` as given.
    fn laid(lang: &str, code: &str, complete: bool, low_memory: bool) -> (CodeLayout, Look) {
        let ctx = Context::default();
        let mut look = Look::new(&low_view::theme::low_dark());
        look.low_memory = low_memory;
        let lines: Vec<&str> = code.split('\n').collect();
        let mut got = None;
        let mut frame = ctx.run_ui(Default::default(), |ui| {
            let input = CodeInput {
                lang,
                lines: &lines,
                width: 600.0,
                complete,
                whole: true,
                wrap: false,
            };
            got = Some(layout(ui.ctx(), &look, input));
        });
        frame.textures_delta.clear();
        (got.unwrap(), look)
    }

    /// The colour of the first glyph of `text` in the body.
    fn color_of(code: &CodeLayout, text: &str) -> Option<Color32> {
        let job = &code.body.job;
        let at = job.text.find(text)?;
        job.sections
            .iter()
            .find(|s| s.byte_range.contains(&egui::text::ByteIndex(at)))
            .map(|s| s.format.color)
    }

    #[test]
    fn known_languages_are_coloured_by_class() {
        let code = "// note\nfn main() {\n    let s = \"hi\";\n}";
        let (lay, look) = laid("rust", code, true, false);
        assert!(lay.colored);
        let c = look.colors();
        assert_eq!(color_of(&lay, "fn"), Some(c.accent), "keyword");
        assert_eq!(color_of(&lay, "\"hi\""), Some(c.success), "string");
        assert_eq!(color_of(&lay, "// note"), Some(c.thinking), "comment");
        let comment = lay
            .body
            .job
            .sections
            .iter()
            .find(|s| s.format.color == c.thinking);
        assert!(
            comment.is_some_and(|s| s.format.italics),
            "comments are italic"
        );
        assert_eq!(color_of(&lay, "main"), Some(color(Class::Func, &look)));
    }

    #[test]
    fn open_unknown_long_and_low_memory_blocks_stay_plain() {
        let code = "fn main() {}";
        assert!(!laid("rust", code, false, false).0.colored, "an open fence");
        assert!(
            !laid("klingon", code, true, false).0.colored,
            "an unknown language"
        );
        assert!(!laid("rust", code, true, true).0.colored, "low-memory mode");
        let long = vec!["let x = 1;"; 401].join("\n");
        let (lay, look) = laid("rust", &long, true, false);
        assert!(!lay.colored, "past 400 lines");
        assert_eq!(color_of(&lay, "let"), Some(look.colors().code));
    }
}
