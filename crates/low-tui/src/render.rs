//! Drawing: transcript (pre-wrapped, cached per cell), activity, composer, status, modals.

use crate::app::{App, Modal};
use crate::style::Palette;
use low_types::{Level, Pending, PreviewKind, TodoStatus};
use low_view::group::{self, Narration, StepRow, StepState, ToolState};
use low_view::markdown::{BlockKind, MdBlock};
use low_view::{Cell, CellKind, Phase};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Greedy word wrap that keeps span styles.
pub fn wrap(
    segs: Vec<Span<'static>>,
    width: usize,
    first: Vec<Span<'static>>,
    rest: Vec<Span<'static>>,
) -> Vec<Line<'static>> {
    wrap_marked(segs, width, first, rest, &mut |_| {})
}

/// Where a piece of an input segment landed in [`wrap_marked`]'s lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Piece {
    /// The segment's index in the input.
    seg: usize,
    line: usize,
    /// The first column and the width, prefix included.
    col: usize,
    width: usize,
}

/// [`wrap`], telling `mark` where each piece of each segment went.
fn wrap_marked(
    segs: Vec<Span<'static>>,
    width: usize,
    first: Vec<Span<'static>>,
    rest: Vec<Span<'static>>,
    mark: &mut dyn FnMut(Piece),
) -> Vec<Line<'static>> {
    let prefix_w = |p: &[Span<'static>]| p.iter().map(|s| s.content.width()).sum::<usize>();
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut cur: Vec<Span<'static>> = first.clone();
    let mut w = prefix_w(&first);
    let rest_w = prefix_w(&rest);
    let width = width.max(rest_w + 8);
    let mut pending_space: Option<(Style, usize)> = None;
    let push_line = |lines: &mut Vec<Line<'static>>, cur: &mut Vec<Span<'static>>| {
        lines.push(Line::from(std::mem::take(cur)));
    };
    for (si, seg) in segs.into_iter().enumerate() {
        let style = seg.style;
        let mut put = |line: usize, col: usize, width: usize| {
            if width > 0 {
                mark(Piece {
                    seg: si,
                    line,
                    col,
                    width,
                })
            }
        };
        let text = untab(seg.content.into_owned());
        for (li, logical) in text.split('\n').enumerate() {
            if li > 0 {
                push_line(&mut lines, &mut cur);
                cur = rest.clone();
                w = rest_w;
                pending_space = None;
            }
            for word in logical.split_inclusive(' ') {
                let trimmed = word.trim_end_matches(' ');
                let has_space = trimmed.len() < word.len();
                let ww = trimmed.width();
                let space_w = if pending_space.is_some() { 1 } else { 0 };
                if w + space_w + ww > width && w > rest_w && !trimmed.is_empty() {
                    push_line(&mut lines, &mut cur);
                    cur = rest.clone();
                    w = rest_w;
                    pending_space = None;
                }
                if let Some((ps, from)) = pending_space.take() {
                    cur.push(Span::styled(" ", ps));
                    if from == si {
                        put(lines.len(), w, 1);
                    }
                    w += 1;
                }
                if ww > width.saturating_sub(rest_w) {
                    // Hard-split very long words.
                    let mut chunk = String::new();
                    let mut start = w;
                    for ch in trimmed.chars() {
                        let cw = ch.width().unwrap_or(0);
                        if w + cw > width {
                            cur.push(Span::styled(std::mem::take(&mut chunk), style));
                            put(lines.len(), start, w - start);
                            push_line(&mut lines, &mut cur);
                            cur = rest.clone();
                            w = rest_w;
                            start = w;
                        }
                        chunk.push(ch);
                        w += cw;
                    }
                    if !chunk.is_empty() {
                        cur.push(Span::styled(chunk, style));
                        put(lines.len(), start, w - start);
                    }
                } else if !trimmed.is_empty() {
                    cur.push(Span::styled(trimmed.to_string(), style));
                    put(lines.len(), w, ww);
                    w += ww;
                }
                if has_space {
                    pending_space = Some((style, si));
                }
            }
        }
    }
    if cur.len() > first.len().min(rest.len()) || lines.is_empty() || !cur.is_empty() {
        push_line(&mut lines, &mut cur);
    }
    lines
}

fn s(text: impl Into<String>, style: Style) -> Span<'static> {
    Span::styled(untab(text.into()), style)
}

/// A tab as four spaces: the terminal would drop it (the state keeps tabs for the apps).
fn untab(text: String) -> String {
    if text.contains('\t') {
        text.replace('\t', "    ")
    } else {
        text
    }
}

fn md_lines(blocks: &[MdBlock], width: usize, pal: &Palette) -> Vec<Line<'static>> {
    md_lines_marked(blocks, width, pal, &mut Vec::new())
}

/// A link in an answer's lines: its line, its columns there (one piece of it; a link that
/// wraps has a spot on each line) and where it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkSpot {
    pub line: usize,
    pub cols: std::ops::Range<usize>,
    pub href: String,
}

/// Where a span of an answer goes when clicked: a link's target, or a `path:line`
/// reference's `low:file:` href.
fn span_href(sp: &low_view::markdown::Span) -> Option<String> {
    use low_view::markdown::RefKind;
    sp.href.clone().or_else(|| {
        sp.reference
            .as_ref()
            .filter(|r| r.kind == RefKind::Path)
            .map(|r| r.href())
    })
}

/// [`md_lines`], with each link's place in them added to `links`.
fn md_lines_marked(
    blocks: &[MdBlock],
    width: usize,
    pal: &Palette,
    links: &mut Vec<LinkSpot>,
) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    let mut first_block = true;
    let mut prev_item = false;
    for b in blocks {
        let is_item = matches!(b.kind, BlockKind::Item { .. });
        if !first_block && !(is_item && prev_item) {
            out.push(Line::from(""));
        }
        let lead = if first_block {
            s("● ", pal.accent())
        } else {
            s("  ", pal.text())
        };
        first_block = false;
        prev_item = is_item;
        let spans = |b: &MdBlock, base: Style| -> Vec<Span<'static>> {
            b.spans
                .iter()
                .map(|sp| {
                    let mut st = base;
                    if sp.style.bold {
                        st = st.add_modifier(Modifier::BOLD);
                    }
                    if sp.style.italic {
                        st = st.add_modifier(Modifier::ITALIC);
                    }
                    if sp.style.strike {
                        st = st.add_modifier(Modifier::CROSSED_OUT);
                    }
                    if sp.style.code {
                        st = pal.code().patch(pal.surface());
                    }
                    if sp.style.link {
                        st = pal.accent().add_modifier(Modifier::UNDERLINED);
                    }
                    Span::styled(untab(sp.text.clone()), st)
                })
                .collect()
        };
        let hrefs: Vec<Option<String>> = b.spans.iter().map(span_href).collect();
        let at = out.len();
        // Prose blocks wrap with their links marked.
        let mut wrap = |segs, width, first, rest| {
            wrap_marked(segs, width, first, rest, &mut |p| {
                if let Some(Some(href)) = hrefs.get(p.seg) {
                    links.push(LinkSpot {
                        line: at + p.line,
                        cols: p.col..p.col + p.width,
                        href: href.clone(),
                    });
                }
            })
        };
        match &b.kind {
            BlockKind::Paragraph => out.extend(wrap(
                spans(b, pal.text()),
                width,
                vec![lead],
                vec![s("  ", pal.text())],
            )),
            BlockKind::Heading(_) => out.extend(wrap(
                spans(b, pal.accent().add_modifier(Modifier::BOLD)),
                width,
                vec![lead],
                vec![s("  ", pal.text())],
            )),
            BlockKind::Code { lang } => {
                if !lang.is_empty() {
                    out.push(Line::from(vec![lead.clone(), s(lang.clone(), pal.muted())]));
                }
                for sp in &b.spans {
                    let gutter = s("  ▏ ", pal.border());
                    out.extend(crate::render::wrap(
                        vec![s(sp.text.clone(), pal.code())],
                        width,
                        vec![gutter.clone()],
                        vec![gutter],
                    ));
                }
            }
            BlockKind::Item { depth, marker } => {
                let pad = "  ".repeat(*depth as usize + 1);
                let first = vec![
                    s(pad.clone(), pal.text()),
                    s(format!("{marker} "), pal.accent()),
                ];
                let rest_pad = format!("{pad}{}", " ".repeat(marker.width() + 1));
                out.extend(wrap(
                    spans(b, pal.text()),
                    width,
                    first,
                    vec![s(rest_pad, pal.text())],
                ));
            }
            BlockKind::Quote => {
                let g = s("  ┃ ", pal.muted());
                out.extend(wrap(
                    spans(b, pal.muted().add_modifier(Modifier::ITALIC)),
                    width,
                    vec![g.clone()],
                    vec![g],
                ));
            }
            BlockKind::Rule => out.push(Line::from(s(
                format!("  {}", "─".repeat(width.saturating_sub(4).min(60))),
                pal.border(),
            ))),
            BlockKind::TableRow { header } => {
                let base = if *header {
                    pal.text().add_modifier(Modifier::BOLD)
                } else {
                    pal.text()
                };
                out.extend(wrap(
                    spans(b, base),
                    width,
                    vec![s("  ", pal.text())],
                    vec![s("  ", pal.text())],
                ));
            }
        }
    }
    out
}

fn diff_line(line: &str, pal: &Palette) -> Style {
    if line.starts_with("+++") || line.starts_with("---") {
        pal.muted()
    } else if line.starts_with('+') {
        pal.diff_add()
    } else if line.starts_with('-') {
        pal.diff_del()
    } else if line.starts_with("@@") {
        pal.accent()
    } else {
        pal.muted()
    }
}

// ---------------------------------------------------------------------------------------
// Steps (ui-spec.md 5.20): the prose stays as it is; what the agent did recedes into titled
// steps. A finished step is one line; the live one shows its last trace rows, quiet.

/// The line of a step, drawn before the step's first cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    pub title: String,
    /// "3 actions · 0:08", "live · 2 of 5".
    pub meta: String,
    pub state: StepState,
    /// The row before is a step of the same answer: no blank line between them.
    pub after_step: bool,
}

/// A line under a sub-agent step (the plan for parallel sub-agents, 4.4): in a batch, one
/// per sub-agent ("◌ Find where tokens are made · grep Token:: src · 0:42"); under one
/// sub-agent, its own newest steps, as trace rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentLine {
    pub glyph: low_view::agents::Glyph,
    /// The task; a step's title ("grep Token:: src").
    pub title: String,
    /// A step's label, said in place of its verb.
    pub label: Option<String>,
    /// "grep Token:: src · 0:42", "14 files".
    pub details: String,
    /// A step of the sub-agent's own, drawn as a trace row (verb and argument).
    pub step: bool,
}

/// How a cell is drawn among the steps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    /// As itself: the user's message, prose, a notice, a report, a divider.
    Own,
    /// A trace row of a step: a tool call or reasoning, quiet, under the step's line;
    /// `waiting` when the call waits for approval.
    Trace { waiting: bool },
    /// A step's note, whole, under its line (it says more than the title).
    Note,
    /// Not drawn: under a folded step, or a note its step's line already says.
    Hidden,
    /// A sub-agent's `task` call that has a node: its lines (the ASCII forms with
    /// `ascii`).
    Agents { lines: Vec<AgentLine>, ascii: bool },
    /// A finished sub-agent opened with Ctrl+O: its report and its log's line.
    Report,
}

/// Where a cell sits among the steps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The cell is its step's first: the step's line comes before it.
    pub head: Option<Head>,
    pub body: Body,
}

impl Place {
    pub const OWN: Place = Place {
        head: None,
        body: Body::Own,
    };
}

/// Each cell's place among the steps of `low_view::group::steps`. A finished step folds to
/// its line; a live one shows its last `limits.trace_live_rows` rows; a call opened with
/// Ctrl+O shows wherever it is.
pub fn places(
    cells: &[Cell],
    agents: &low_view::agents::AgentTree,
    pending: &std::collections::VecDeque<Pending>,
    busy: bool,
    todos: &[low_types::Todo],
    now_ms: u64,
    ascii: bool,
) -> Vec<Place> {
    let chip = group::todo_chip(todos);
    let mut out = vec![Place::OWN; cells.len()];
    let mut after_step = false;
    for row in group::steps(cells, agents, pending, busy) {
        let step = match row {
            StepRow::Cell(_) => {
                after_step = false;
                continue;
            }
            StepRow::Step(step) => step,
        };
        let live = step.state.is_live();
        let shown = if live { step.live_rows() } else { &[] };
        for &i in &step.cells {
            out[i].body = if shown.contains(&i) || cells[i].expanded {
                Body::Trace {
                    waiting: cells[i].kind == CellKind::Tool
                        && group::tool_state(&cells[i], pending) == ToolState::Waiting,
                }
            } else {
                Body::Hidden
            };
        }
        let mut first = step.cells.first().copied();
        if let Some(Narration::Note(n)) = step.narration {
            // The whole note, when it says more than the title: while the step is live,
            // or when there is nothing else under it.
            let more = cells[n].text.trim().chars().count() > step.title.chars().count() + 1;
            out[n].body = if more && (live || step.actions == 0) {
                Body::Note
            } else {
                Body::Hidden
            };
            first = Some(first.map_or(n, |f| f.min(n)));
        }
        let mut meta = if step.actions == 0 && !live {
            String::new()
        } else {
            step.meta(if live { chip } else { None })
        };
        if step.task {
            agent_bodies(cells, agents, &step, now_ms, ascii, &mut out);
            // A live batch says its own time: "live · 0:42".
            if step.agents > 1
                && step.state == StepState::Live
                && let Some(ms) = batch_ms(cells, agents, &step, now_ms)
            {
                meta += &format!(" · {}", low_view::format::elapsed(ms as f64 / 1000.0));
            }
        }
        let Some(first) = first else { continue };
        out[first].head = Some(Head {
            title: step.title.clone(),
            meta,
            state: step.state,
            after_step,
        });
        after_step = true;
    }
    out
}

/// The `task` cells of a sub-agent step that have a node, drawn from it: a batch's lines
/// (shown while it is live, or once one of them is opened with Ctrl+O), or one sub-agent's
/// newest steps while it is live and its report when opened. A cell with no node (a
/// session from before sub-agents had nodes) keeps its trace row.
fn agent_bodies(
    cells: &[Cell],
    agents: &low_view::agents::AgentTree,
    step: &group::Step,
    now_ms: u64,
    ascii: bool,
    out: &mut [Place],
) {
    use low_types::{AgentStatus, AgentStepState};
    use low_view::agents::Glyph;
    let live = step.state.is_live();
    let calls: Vec<usize> = step
        .cells
        .iter()
        .copied()
        .filter(|&i| cells[i].kind == CellKind::Tool)
        .collect();
    let entry = |i: usize| cells[i].call.as_deref().and_then(|c| agents.get(c));
    let opened = calls.iter().any(|&i| cells[i].expanded);
    if let [one] = calls.as_slice() {
        let Some(e) = entry(*one) else { return };
        out[*one].body = if live {
            let n = low_view::tokens::Tokens::get().limits.trace_live_rows;
            let lines = e.steps[e.steps.len().saturating_sub(n)..]
                .iter()
                .map(|st| AgentLine {
                    glyph: match st.state {
                        AgentStepState::Running => Glyph::Spinner,
                        AgentStepState::Waiting => Glyph::Waiting,
                        AgentStepState::Done => Glyph::Done,
                        AgentStepState::Failed => Glyph::Failed,
                        AgentStepState::Denied | AgentStepState::Stopped => Glyph::Stopped,
                    },
                    title: st.title.clone(),
                    label: st.label.clone().filter(|l| !l.trim().is_empty()),
                    details: match st.detail.as_deref() {
                        Some(d) if !d.is_empty() => d.to_string(),
                        _ if st.state == AgentStepState::Waiting => {
                            low_view::words::AGENT_WAITING.to_string()
                        }
                        _ => String::new(),
                    },
                    step: true,
                })
                .collect();
            Body::Agents { lines, ascii }
        } else if opened {
            Body::Report
        } else {
            Body::Hidden
        };
        return;
    }
    for &i in &calls {
        let Some(e) = entry(i) else {
            if live || opened {
                out[i].body = Body::Trace { waiting: false };
            }
            continue;
        };
        out[i].body = if live || opened {
            let w = low_view::agents::node_words(&e.node, now_ms);
            let glyph = match (w.glyph, e.node.status) {
                (Glyph::Running, AgentStatus::Running) => Glyph::Spinner,
                (g, _) => g,
            };
            Body::Agents {
                lines: vec![AgentLine {
                    glyph,
                    title: w.title,
                    label: None,
                    // In lower case, as the terminal's phases are: "thinking · 0:38".
                    details: crate::agents::lower_first(&w.row_details),
                    step: false,
                }],
                ascii,
            }
        } else {
            Body::Hidden
        };
    }
}

/// The wall time of a batch's sub-agents so far: from the first start to now.
fn batch_ms(
    cells: &[Cell],
    agents: &low_view::agents::AgentTree,
    step: &group::Step,
    now_ms: u64,
) -> Option<u64> {
    let start = step
        .cells
        .iter()
        .filter_map(|&i| cells[i].call.as_deref().and_then(|c| agents.get(c)))
        .filter_map(|e| e.node.started_ms)
        .min()?;
    Some(now_ms.saturating_sub(start))
}

/// A step's line: its node (filled `accent` while live, a ring when done, a cross in
/// `error_quiet` when its last call failed), its title, its meta at the right.
fn head_lines(head: &Head, width: usize, pal: &Palette, out: &mut Vec<Line<'static>>) {
    if !head.after_step {
        out.push(Line::from(""));
    }
    let (node, node_style, title_style) = match head.state {
        StepState::Live | StepState::Waiting => ("●", pal.accent(), pal.text()),
        StepState::Done => ("○", pal.muted(), pal.muted()),
        StepState::Failed => ("✗", pal.error_quiet(), pal.muted()),
    };
    let lead = format!("  {node} ");
    let meta_w = if head.meta.is_empty() {
        0
    } else {
        head.meta.width() + 2
    };
    // The meta goes first when space is short.
    let (title, meta) = if lead.width() + head.title.width() + meta_w <= width {
        (head.title.clone(), true)
    } else if width > lead.width() + meta_w + 12 {
        (clip(&head.title, width - lead.width() - meta_w), true)
    } else {
        (clip(&head.title, width.saturating_sub(lead.width())), false)
    };
    let mut spans = vec![s(lead.clone(), node_style), s(title.clone(), title_style)];
    if meta && meta_w > 0 {
        let pad = width.saturating_sub(lead.width() + title.width() + head.meta.width());
        let meta_style = if head.state.is_live() {
            pal.muted()
        } else {
            pal.quiet()
        };
        spans.push(s(" ".repeat(pad.max(2)), pal.text()));
        spans.push(s(head.meta.clone(), meta_style));
    }
    out.push(Line::from(spans));
}

/// The rail before a trace row: it joins the row to its step's line.
const RAIL: &str = "  │ ";
/// Under a trace row: its output.
const RAIL_OUT: &str = "  │     ";

/// A tool call as a trace row: its state's glyph, its verb (or the command's label), its
/// argument, quiet, and its details; while it streams or when opened (Ctrl+O), its output.
fn trace_tool(
    cell: &Cell,
    waiting: bool,
    width: usize,
    pal: &Palette,
    mark: Option<&str>,
    out: &mut Vec<Line<'static>>,
) {
    // A web search: one line, "⌕ searched the web · query · 5 results"; opened (Ctrl+O),
    // its results.
    if let Some(search) = &cell.search {
        let live = low_view::search::running(cell);
        let st = if live {
            pal.accent()
        } else if search.failed() {
            pal.error_quiet()
        } else {
            pal.muted()
        };
        // While the provider runs it: "⌕ searching the web · query…".
        let line = low_view::search::tui_line_of(search, live);
        out.push(Line::from(vec![
            s(RAIL, pal.border_subtle()),
            s(clip(&line, width.saturating_sub(RAIL.width())), st),
        ]));
        output_lines(cell, width, pal, RAIL_OUT, out);
        return;
    }
    let state = match group::tool_state(cell, &Default::default()) {
        ToolState::Running if waiting => ToolState::Waiting,
        state => state,
    };
    let (glyph, gs) = match state {
        ToolState::Running => ("◌", pal.accent()),
        ToolState::Waiting => ("◆", pal.warning()),
        ToolState::Done => ("✓", pal.success_quiet()),
        ToolState::Failed => ("✗", pal.error_quiet()),
        ToolState::Denied | ToolState::Stopped => ("–", pal.muted()),
    };
    let (verb, arg) = group::verb_and_argument(&cell.title);
    let label = cell
        .label
        .as_deref()
        .map(str::trim)
        .filter(|l| !l.is_empty());
    let verb = label.unwrap_or(verb).to_string();
    // A call that started a background command says so: "started · b1".
    let details = match (low_view::procs::cell_tag(cell), state) {
        (Some(tag), _) => tag,
        (None, ToolState::Running) => String::new(),
        (None, _) => group::tool_details(cell, state, 0.0),
    };
    // A command that ran outside the sandbox, in a session whose commands start inside it.
    let ran = !matches!(state, ToolState::Waiting | ToolState::Denied);
    let details = low_view::sandbox::with_mark(details, mark.filter(|_| ran));
    let lead = format!("{RAIL}{glyph} ");
    let used = lead.width() + verb.width();
    let tail = if details.is_empty() {
        String::new()
    } else {
        format!(" · {details}")
    };
    let room = width.saturating_sub(used + 2 + tail.width());
    let mut spans = vec![
        s(RAIL, pal.border_subtle()),
        s(format!("{glyph} "), gs),
        s(verb, pal.tool().add_modifier(Modifier::BOLD)),
    ];
    if !arg.is_empty() && room >= 4 {
        spans.push(s(format!("  {}", clip(arg, room)), pal.quiet()));
    }
    let detail_style = if state == ToolState::Waiting {
        pal.warning()
    } else {
        pal.muted()
    };
    spans.push(s(clip(&tail, width.saturating_sub(used)), detail_style));
    out.push(Line::from(spans));
    output_lines(cell, width, pal, RAIL_OUT, out);
}

/// A tool's output under its row: the last lines while it streams, the last 60 opened.
fn output_lines(
    cell: &Cell,
    width: usize,
    pal: &Palette,
    prefix: &'static str,
    out: &mut Vec<Line<'static>>,
) {
    let show = if cell.expanded {
        60
    } else if cell.streaming {
        4
    } else {
        0
    };
    if show == 0 || cell.text.is_empty() {
        return;
    }
    let rail = || s(prefix, pal.border_subtle());
    let lines: Vec<&str> = cell.text.lines().collect();
    let start = lines.len().saturating_sub(show);
    if start > 0 {
        out.push(Line::from(vec![
            rail(),
            s(format!("… {start} earlier lines"), pal.quiet()),
        ]));
    }
    let edit = cell.title.starts_with("edit") || cell.title.starts_with("write");
    for l in &lines[start..] {
        let st = if edit { diff_line(l, pal) } else { pal.quiet() };
        let room = width.saturating_sub(prefix.width()).max(10);
        let clipped: String = untab(l.to_string()).chars().take(room).collect();
        out.push(Line::from(vec![rail(), s(clipped, st)]));
    }
}

/// Reasoning as a trace row: "thought 6 s" (or its words while it streams), and its text
/// under it when reasoning is shown.
fn trace_thinking(
    cell: &Cell,
    width: usize,
    pal: &Palette,
    show_thinking: bool,
    out: &mut Vec<Line<'static>>,
) {
    let words = cell.text.split_whitespace().count();
    let what = if cell.streaming {
        format!("thinking… {words} words")
    } else {
        match cell.elapsed_ms {
            Some(ms) if ms >= 1000 => format!("thought {}", low_view::format::took(ms)),
            _ => format!("thought · {words} words"),
        }
    };
    out.push(Line::from(vec![
        s(RAIL, pal.border_subtle()),
        s(format!("∴ {what}"), pal.quiet()),
    ]));
    if show_thinking && !cell.text.trim().is_empty() {
        out.extend(wrap(
            vec![s(cell.text.trim().to_string(), pal.quiet())],
            width,
            vec![s(RAIL_OUT, pal.border_subtle())],
            vec![s(RAIL_OUT, pal.border_subtle())],
        ));
    }
}

/// A cell's lines at `width`, drawn as its place among the steps says; `mark` ends a
/// command row's details ("outside the sandbox").
pub fn cell_lines(
    cell: &Cell,
    width: u16,
    pal: &Palette,
    show_thinking: bool,
    place: &Place,
    mark: Option<&str>,
) -> Vec<Line<'static>> {
    let w = width as usize;
    let mut out: Vec<Line<'static>> = Vec::new();
    if let Some(head) = &place.head {
        head_lines(head, w, pal, &mut out);
    }
    match &place.body {
        Body::Own => out.extend(own_lines(cell, width, pal, show_thinking, mark)),
        Body::Agents { lines, ascii } => {
            for l in lines {
                agent_line(l, *ascii, w, pal, &mut out);
            }
        }
        Body::Report => report_lines(cell, w, pal, &mut out),
        Body::Hidden => {}
        Body::Note => out.extend(wrap(
            vec![s(cell.text.trim().to_string(), pal.quiet())],
            w,
            vec![s("    ", pal.quiet())],
            vec![s("    ", pal.quiet())],
        )),
        Body::Trace { .. } if cell.kind == CellKind::Thinking => {
            trace_thinking(cell, w, pal, show_thinking, &mut out)
        }
        Body::Trace { waiting } => trace_tool(cell, *waiting, w, pal, mark, &mut out),
    }
    out
}

/// A line under a sub-agent step: a batch's sub-agent (its task, then what it does in the
/// quiet colour), or one sub-agent's own step (as a trace row).
fn agent_line(
    l: &AgentLine,
    ascii: bool,
    width: usize,
    pal: &Palette,
    out: &mut Vec<Line<'static>>,
) {
    let rail = if ascii { "  | " } else { RAIL };
    let (glyph, gs) = crate::agents::glyph(l.glyph, ascii, pal);
    let plain = |t: &str| crate::agents::plain(t, ascii);
    let tail = if l.details.is_empty() {
        String::new()
    } else {
        plain(&format!(" · {}", l.details))
    };
    let detail_style = if l.glyph == low_view::agents::Glyph::Waiting {
        pal.warning()
    } else {
        pal.muted()
    };
    let lead = format!("{rail}{glyph} ");
    let mut spans = vec![s(rail, pal.border_subtle()), s(format!("{glyph} "), gs)];
    if l.step {
        let (verb, arg) = group::verb_and_argument(&l.title);
        let verb = l.label.as_deref().unwrap_or(verb).to_string();
        let used = lead.width() + verb.width();
        let room = width.saturating_sub(used + 2 + tail.width());
        spans.push(s(plain(&verb), pal.tool().add_modifier(Modifier::BOLD)));
        if !arg.is_empty() && room >= 4 {
            spans.push(s(format!("  {}", plain(&clip(arg, room))), pal.quiet()));
        }
        spans.push(s(clip(&tail, width.saturating_sub(used)), detail_style));
    } else {
        // The task, then its details; the task is cut first, the details after.
        let room = width.saturating_sub(lead.width());
        let title = plain(&l.title);
        let title = if title.width() + tail.width() <= room {
            title
        } else {
            clip(&title, room.saturating_sub(tail.width()).max(12))
        };
        let rest = room.saturating_sub(title.width());
        spans.push(s(title, pal.text()));
        spans.push(s(clip(&tail, rest), detail_style));
    }
    out.push(Line::from(spans));
}

/// A finished sub-agent opened with Ctrl+O: what it reported and its log's line, under the
/// step's line.
fn report_lines(cell: &Cell, width: usize, pal: &Palette, out: &mut Vec<Line<'static>>) {
    // Its steps come first, an empty line sets off the report.
    let rest = match cell.text.strip_prefix('\n') {
        Some(rest) => rest,
        None => cell.text.split_once("\n\n").map_or("", |(_, r)| r),
    };
    let rail = || vec![s(RAIL_OUT, pal.border_subtle())];
    for l in rest.trim_matches('\n').lines() {
        let (text, st) = match l.strip_prefix("sub-agent log: ") {
            Some(path) => (
                format!("sub-agent log: {}", crate::agents::short_path(path)),
                pal.quiet(),
            ),
            None => (l.to_string(), pal.text()),
        };
        out.extend(wrap(vec![s(text, st)], width, rail(), rail()));
    }
}

/// A cell drawn as itself, outside any step.
fn own_lines(
    cell: &Cell,
    width: u16,
    pal: &Palette,
    show_thinking: bool,
    outside: Option<&str>,
) -> Vec<Line<'static>> {
    let width = width as usize;
    let mut out: Vec<Line<'static>> = Vec::new();
    match cell.kind {
        CellKind::User => {
            out.push(Line::from(""));
            if !cell.text.trim().is_empty() || cell.files.is_empty() {
                out.extend(wrap(
                    vec![s(cell.text.clone(), pal.user())],
                    width,
                    vec![s("› ", pal.user().add_modifier(Modifier::BOLD))],
                    vec![s("  ", pal.user())],
                ));
            } else {
                out.push(Line::from(s("›", pal.user().add_modifier(Modifier::BOLD))));
            }
            for card in &cell.files {
                out.push(file_line(card, width, pal));
            }
        }
        CellKind::Assistant => {
            out.push(Line::from(""));
            if cell.md().is_empty() && cell.streaming {
                out.push(Line::from(vec![s("● ", pal.accent()), s("…", pal.muted())]));
            } else {
                out.extend(md_lines(cell.md(), width, pal));
            }
            // The pages it cited, by domain.
            let domains: Vec<&str> = low_view::search::source_domains(&cell.sources)
                .into_iter()
                .map(|(d, _)| d)
                .collect();
            if !domains.is_empty() {
                let line = format!("{} · {}", low_view::search::SOURCES, domains.join(" · "));
                out.push(Line::from(vec![
                    s("  ", pal.muted()),
                    s(clip(&line, width.saturating_sub(2)), pal.muted()),
                ]));
            }
        }
        CellKind::Thinking => {
            let words = cell.text.split_whitespace().count();
            if show_thinking {
                out.push(Line::from(""));
                out.push(Line::from(s(
                    if cell.streaming {
                        "  ∴ thinking…"
                    } else {
                        "  ∴ thinking"
                    },
                    pal.thinking(),
                )));
                out.extend(wrap(
                    vec![s(cell.text.trim().to_string(), pal.thinking())],
                    width,
                    vec![s("    ", pal.text())],
                    vec![s("    ", pal.text())],
                ));
            } else {
                let label = if cell.streaming {
                    format!("  ∴ thinking… {words} words")
                } else {
                    format!("  ∴ thought · {words} words · ctrl+t to show")
                };
                out.push(Line::from(s(label, pal.thinking())));
            }
        }
        // A progress note: narration in its own colour, until steps draw it as a title.
        CellKind::Note => {
            out.push(Line::from(""));
            out.extend(wrap(
                vec![s(cell.text.trim().to_string(), pal.muted())],
                width,
                vec![s("  ", pal.muted())],
                vec![s("  ", pal.muted())],
            ));
        }
        CellKind::Tool if cell.search.is_some() => {
            let search = cell.search.as_ref().expect("a search");
            let live = low_view::search::running(cell);
            let st = if live {
                pal.accent()
            } else if search.failed() {
                pal.error_quiet()
            } else {
                pal.muted()
            };
            let line = low_view::search::tui_line_of(search, live);
            out.push(Line::from(vec![
                s("  ", st),
                s(clip(&line, width.saturating_sub(2)), st),
            ]));
            if cell.expanded {
                for l in cell.text.lines() {
                    out.push(Line::from(vec![
                        s("    ", pal.quiet()),
                        s(clip(l, width.saturating_sub(4)), pal.quiet()),
                    ]));
                }
            }
        }
        CellKind::Tool => {
            let title_style = pal.tool();
            out.extend(wrap(
                vec![s(cell.title.clone(), title_style)],
                width,
                vec![s("  ▸ ", title_style)],
                vec![s("    ", title_style)],
            ));
            if let Some(sum) = &cell.summary {
                let (mark, st) = if sum.ok {
                    ("✓", pal.success())
                } else {
                    ("✗", pal.error())
                };
                let mut parts = Vec::new();
                // A call that started a background command says so: "started · b1".
                if let Some(tag) = low_view::procs::cell_tag(cell) {
                    parts.push(tag);
                } else if let Some(d) = &sum.detail {
                    parts.push(d.clone());
                }
                // A sub-agent's detail counts its own tokens; its report's would read as
                // a second count.
                let task = cell.title.split(' ').next() == Some(low_view::group::TASK);
                if sum.tokens > 0 && !task {
                    parts.push(format!("{} tok", sum.tokens));
                }
                if sum.spilled.is_some() {
                    parts.push("capped, full output saved".into());
                }
                if sum.elapsed_ms >= 1000 {
                    parts.push(format!("{:.1}s", sum.elapsed_ms as f64 / 1000.0));
                }
                if sum.allowed_by_mode {
                    parts.push(low_view::format::ALLOWED_BY_MODE.into());
                }
                if let Some(m) = outside {
                    parts.push(m.to_string());
                }
                let more = if !cell.text.is_empty() && !cell.expanded {
                    " · ctrl+o"
                } else {
                    ""
                };
                out.push(Line::from(vec![
                    s("    └ ", pal.muted()),
                    s(format!("{mark} "), st),
                    s(format!("{}{more}", parts.join(" · ")), pal.muted()),
                ]));
            }
            let show = if cell.expanded {
                60
            } else if cell.streaming {
                4
            } else {
                0
            };
            if show > 0 && !cell.text.is_empty() {
                let lines: Vec<&str> = cell.text.lines().collect();
                let start = lines.len().saturating_sub(show);
                if start > 0 {
                    out.push(Line::from(s(
                        format!("      … {start} earlier lines"),
                        pal.muted(),
                    )));
                }
                for l in &lines[start..] {
                    let st = if cell.title.starts_with("edit") || cell.title.starts_with("write") {
                        diff_line(l, pal)
                    } else {
                        pal.muted()
                    };
                    let clipped: String = l.chars().take(width.saturating_sub(6).max(10)).collect();
                    out.push(Line::from(vec![s("      ", pal.muted()), s(clipped, st)]));
                }
            }
        }
        CellKind::Notice(level) => {
            let (mark, st) = match level {
                Level::Info => ("·", pal.muted()),
                Level::Warn => ("!", pal.warning()),
                Level::Error => ("✗", pal.error()),
            };
            out.extend(wrap(
                vec![s(cell.text.clone(), st)],
                width,
                vec![s(format!("  {mark} "), st)],
                vec![s("    ", st)],
            ));
        }
        // The `/usage` report is a table: its lines are cut at the width, never wrapped,
        // so its columns stay in line.
        CellKind::Report if cell.title == USAGE_REPORT => {
            out.push(Line::from(""));
            out.push(Line::from(vec![
                s("  ", pal.text()),
                s(
                    cell.title.clone(),
                    pal.accent().add_modifier(Modifier::BOLD),
                ),
            ]));
            for (i, l) in cell.text.lines().enumerate() {
                let st = if i == 0 || l.trim_start().starts_with("Older sessions") {
                    pal.muted()
                } else if l.starts_with("Total") {
                    pal.text().add_modifier(Modifier::BOLD)
                } else {
                    pal.text()
                };
                out.push(Line::from(vec![
                    s("  ", pal.text()),
                    s(clip(l, width.saturating_sub(2)), st),
                ]));
            }
        }
        CellKind::Report => {
            out.push(Line::from(""));
            out.push(Line::from(vec![
                s("  ", pal.text()),
                s(
                    cell.title.clone(),
                    pal.accent().add_modifier(Modifier::BOLD),
                ),
            ]));
            for l in cell.text.lines() {
                out.extend(wrap(
                    vec![s(l.to_string(), pal.text())],
                    width,
                    vec![s("  ", pal.text())],
                    vec![s("    ", pal.text())],
                ));
            }
        }
        CellKind::Divider => {
            let text = format!(" {} ", cell.text);
            let side = width.saturating_sub(text.width() + 4) / 2;
            out.push(Line::from(""));
            out.push(Line::from(s(
                format!(
                    "  {}{text}{}",
                    "─".repeat(side.min(30)),
                    "─".repeat(side.min(30))
                ),
                pal.muted(),
            )));
        }
    }
    out
}

/// One cell's lines, wrapped at `width`.
struct Wrapped {
    version: u64,
    width: u16,
    show: bool,
    place: Place,
    /// The row's "outside the sandbox", which the session's sandbox decides, not the cell.
    mark: Option<&'static str>,
    lines: Vec<Line<'static>>,
}

/// Every cell's lines, wrapped once per change of the cell or the width, with each cell's
/// first line in the whole transcript (prefix sums), so drawing copies only what the
/// window shows and a line is found by a binary search.
#[derive(Default)]
pub struct RenderCache {
    cells: Vec<Option<Wrapped>>,
    /// `starts[i]`: the first line of cell `i`; the last entry is the total.
    starts: Vec<usize>,
}

/// The link at column `col` of transcript line `line`, as last drawn: where it goes (a URL,
/// or a `low:file:` href for a link to a local file and for a `path:line` reference). Only
/// answers have links. The answer is laid out again to find them, only on a click.
pub fn link_at(app: &App, line: usize, col: usize) -> Option<String> {
    if line >= app.cache.total() {
        return None;
    }
    let (ci, li) = app.cache.locate(line);
    let wrapped = app.cache.cells.get(ci)?.as_ref()?;
    let cell = app.state.cells.get(ci)?;
    let mut links = Vec::new();
    let md = md_lines_marked(cell.md(), wrapped.width as usize, &app.pal, &mut links);
    if links.is_empty() {
        return None;
    }
    // Where the answer's lines start among the cell's (after a step's head, a blank line).
    let start = (0..=wrapped.lines.len().checked_sub(md.len())?)
        .find(|&k| wrapped.lines[k..k + md.len()] == md[..])?;
    let li = li.checked_sub(start)?;
    links
        .into_iter()
        .find(|l| l.line == li && l.cols.contains(&col))
        .map(|l| l.href)
}

impl RenderCache {
    pub fn clear(&mut self) {
        self.cells.clear();
        self.starts.clear();
    }

    /// Bring every cell up to date (only changed cells are wrapped again) and recount.
    /// `places` says where each cell sits among the steps (`Place::OWN` past its end);
    /// `mark` a command row's "outside the sandbox" (`AppState::outside_mark`).
    pub fn sync(
        &mut self,
        cells: &[Cell],
        places: &[Place],
        width: u16,
        pal: &Palette,
        show: bool,
        mark: &dyn Fn(&Cell) -> Option<&'static str>,
    ) {
        self.cells.truncate(cells.len());
        self.cells.resize_with(cells.len(), || None);
        self.starts.clear();
        let mut at = 0;
        for (i, (slot, cell)) in self.cells.iter_mut().zip(cells).enumerate() {
            let place = places.get(i).unwrap_or(&Place::OWN);
            let mark = mark(cell);
            let fresh = slot.as_ref().is_some_and(|w| {
                w.version == cell.version
                    && w.width == width
                    && w.show == show
                    && w.place == *place
                    && w.mark == mark
            });
            if !fresh {
                *slot = Some(Wrapped {
                    version: cell.version,
                    width,
                    show,
                    place: place.clone(),
                    mark,
                    lines: cell_lines(cell, width, pal, show, place, mark),
                });
            }
            self.starts.push(at);
            at += slot.as_ref().map_or(0, |w| w.lines.len());
        }
        self.starts.push(at);
    }

    /// Lines in the transcript.
    pub fn total(&self) -> usize {
        self.starts.last().copied().unwrap_or(0)
    }

    /// Cells counted.
    pub fn cells(&self) -> usize {
        self.starts.len().saturating_sub(1)
    }

    /// The first line of `cell`.
    pub fn start(&self, cell: usize) -> usize {
        self.starts
            .get(cell)
            .copied()
            .unwrap_or_else(|| self.total())
    }

    /// Lines of `cell`.
    pub fn len(&self, cell: usize) -> usize {
        self.start(cell + 1).saturating_sub(self.start(cell))
    }

    /// The cell `line` is in, and its line there (`line` below the total).
    pub fn locate(&self, line: usize) -> (usize, usize) {
        let n = self.cells();
        // The last cell starting at or before `line`: an empty cell shares its start
        // with the next, which then wins.
        let i = self.starts[..n]
            .partition_point(|s| *s <= line)
            .saturating_sub(1);
        (i, line - self.start(i))
    }

    /// `n` lines from `from`: only these are copied.
    pub fn lines(&self, from: usize, n: usize) -> Vec<Line<'static>> {
        let mut out = Vec::with_capacity(n);
        if n == 0 || from >= self.total() {
            return out;
        }
        let (mut cell, mut line) = self.locate(from);
        while out.len() < n && cell < self.cells() {
            if let Some(w) = &self.cells[cell]
                && line < w.lines.len()
            {
                let take = (n - out.len()).min(w.lines.len().saturating_sub(line));
                out.extend(w.lines[line..line + take].iter().cloned());
            }
            cell += 1;
            line = 0;
        }
        out
    }
}

fn fmt_k(n: u32) -> String {
    if n >= 1000 {
        format!("{:.1}K", n as f32 / 1000.0)
    } else {
        n.to_string()
    }
}

/// `App::spinner` when the user asked for reduced motion (`[app] reduce_motion`, or `motion =
/// "reduced"`): the ticks stop there, and what works is drawn still (ui-spec.md 5.9).
pub const STILL: usize = usize::MAX;

/// Whether what works is drawn still: the user asked for reduced motion.
pub fn still(app: &App) -> bool {
    app.spinner == STILL
}

/// A running mark's frames, an eighth of a turn each, one a tick of about 100 ms. The rows
/// keep the still `◌` and [`draw`] turns it; in ASCII the rows' `~` stays still and only
/// the working light turns, a bar ([`TURNING_ASCII`]).
pub const TURNING: [&str; 8] = ["⣾", "⣽", "⣻", "⢿", "⡿", "⣟", "⣯", "⣷"];
pub const TURNING_ASCII: [&str; 4] = ["|", "/", "-", "\\"];

/// Draw the whole interface into the frame; while a turn runs, its running marks turn.
pub fn draw(f: &mut Frame, app: &mut App) {
    draw_screen(f, app);
    if app.state.busy && !app.ascii && !still(app) {
        let area = f.area();
        turn_running(f.buffer_mut(), area, app);
    }
}

/// Turn the running marks drawn in `area`: each `◌` in `accent` becomes this tick's frame.
/// The cached rows keep the still mark, so a tick costs no layout.
fn turn_running(buf: &mut ratatui::buffer::Buffer, area: Rect, app: &App) {
    let accent = app.pal.accent().fg.unwrap_or(ratatui::style::Color::Reset);
    let frame = TURNING[app.spinner % TURNING.len()];
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = &mut buf[(x, y)];
            if cell.symbol() == "◌" && cell.fg == accent {
                cell.set_symbol(frame);
            }
        }
    }
}

fn draw_screen(f: &mut Frame, app: &mut App) {
    // The settings area takes the whole screen while it is open.
    if let Some(screen) = app.settings.as_mut() {
        let chrome = crate::settings::Chrome {
            session: true,
            busy: app.state.busy,
            waiting: !app.state.pending.is_empty(),
            failed: app.failed,
            mode: app.state.mode,
            ascii: app.ascii,
        };
        // The session goes on underneath: what it waits on, and how its turn ended.
        let waiting = app.state.pending.front().map(|p| match p {
            low_types::Pending::Approval(r) => low_view::words::fill(
                low_view::words::WAITING_APPROVAL,
                &[(
                    "title",
                    &format!("{}?", r.label.as_deref().unwrap_or(&r.title)),
                )],
            ),
            low_types::Pending::Ask(r) => {
                low_view::words::fill(low_view::words::SESSION_ASKS, &[("question", &r.question)])
            }
        });
        screen.session(waiting, app.state.busy, app.failed);
        screen.draw(f, f.area(), &app.pal, &chrome);
        if let Some((x, y)) = screen.cursor() {
            f.set_cursor_position((x, y));
        }
        return;
    }
    // The Agents screen takes the whole screen, a sub-agent's page over it when one is
    // open; a request is drawn over either.
    if let Some(Modal::Agents) = app.modal {
        let area = f.area();
        let now = app.now_ms();
        match app.agent_page.as_deref_mut() {
            Some(page) => crate::agents::draw_page(
                f,
                area,
                page,
                &app.state,
                app.agents.said.as_deref(),
                &app.pal,
                app.ascii,
                now,
            ),
            None => crate::agents::draw(
                f,
                area,
                &mut app.agents,
                &app.state,
                &app.pal,
                app.ascii,
                now,
            ),
        }
        if crate::agents::Layout::of(area.width, area.height).is_some()
            && let Some(p) = app.state.current_pending().cloned()
        {
            let body = Rect {
                height: area.height.saturating_sub(1),
                ..area
            };
            draw_pending(f, app, body, &p);
        }
        return;
    }
    // The launch (ui-spec.md 6.14): over the interface, or on its own.
    if let Some(intro) = app.intro.take() {
        if intro.over_interface() {
            draw_ui(f, app);
        }
        intro.paint(f.buffer_mut(), &app.pal);
        app.intro = Some(intro);
        return;
    }
    draw_ui(f, app);
}

/// The interface: header, transcript, activity, composer, status line and what is open.
fn draw_ui(f: &mut Frame, app: &mut App) {
    let area = f.area();
    f.render_widget(Block::new().style(app.pal.base()), area);
    let composer_rows = {
        let (rows, _) = app.composer.layout(area.width.saturating_sub(4) as usize);
        (rows.len() as u16).clamp(1, 8)
    };
    let todo_rows = if app.state.todos.is_empty() { 0 } else { 1 };
    let queued_rows = if app.state.queued.is_empty() { 0 } else { 1 };
    let tray_rows = app.tray.files.len() as u16;
    // The header's size follows the screen's, a size down while the rows under it need
    // the room: the message box always fits.
    let below = 3 + todo_rows + queued_rows + 1 + tray_rows + composer_rows + 2 + 1;
    let size = crate::mark::Size::fit(area.width, area.height, app.ascii, below);
    let [
        header,
        body,
        todos,
        queued,
        activity,
        tray,
        composer,
        status,
    ] = Layout::vertical([
        Constraint::Length(size.rows(app.ascii)),
        Constraint::Min(3),
        Constraint::Length(todo_rows),
        Constraint::Length(queued_rows),
        Constraint::Length(1),
        Constraint::Length(tray_rows),
        Constraint::Length(composer_rows + 2),
        Constraint::Length(1),
    ])
    .areas(area);

    draw_header(f, app, header, size);
    draw_transcript(f, app, body);
    if todo_rows > 0 {
        draw_todos(f, app, todos);
    }
    if queued_rows > 0 {
        draw_queued(f, app, queued);
    }
    draw_activity(f, app, activity);
    if tray_rows > 0 {
        let lines = tray_lines(app, tray.width as usize);
        f.render_widget(Paragraph::new(lines), tray);
    }
    draw_composer(f, app, composer);
    draw_status(f, app, status);
    // The command menu, over the lines above the message box: the commands, or once one
    // is in, its choices.
    match app.drawer() {
        Some(crate::app::Drawer::Commands(open)) => {
            draw_menu(f, app, &open, composer, header.bottom())
        }
        Some(crate::app::Drawer::Args(args)) => draw_args(f, app, &args, composer, header.bottom()),
        None => app.menu.drawn = None,
    }
    // A modal takes the keys first, so it is drawn over everything.
    if let Some(Modal::AllowAll(info)) = &app.modal {
        draw_allow_all(f, app, body, info.as_ref());
    } else if let Some(Modal::Help) = app.modal {
        draw_help(f, app, body);
    } else if let Some(Modal::Quit(n)) = app.modal {
        draw_quit(f, app, body, n);
    } else if let Some(p) = app.state.current_pending().cloned() {
        draw_pending(f, app, body, &p);
    }
}

fn draw_header(f: &mut Frame, app: &App, area: Rect, size: crate::mark::Size) {
    use crate::mark::{self, Light};
    let pal = &app.pal;
    let st = &app.state;
    let light = if !st.pending.is_empty() {
        Light::Waiting
    } else if st.busy {
        Light::Busy
    } else if app.failed {
        Light::Failed
    } else {
        Light::Idle
    };
    let light_style = mark::light_style(pal, light);
    if size != mark::Size::Small {
        draw_big_header(f, app, area, size, light);
        return;
    }
    let bars = if app.ascii {
        mark::ASCII_BARS.to_string()
    } else {
        mark::bars(mark::CELLS)
    };
    let mut spans = vec![
        s(" ", pal.text()),
        s(bars, pal.text()),
        s(mark::light(light, app.ascii), light_style),
        s(" low ", pal.text().add_modifier(Modifier::BOLD)),
        s(format!(" {} ", st.model), pal.text()),
        s(format!("· {} ", app.cwd_label), pal.muted()),
    ];
    if let Some(r) = st.reasoning {
        spans.push(s(format!("· effort {r} "), pal.muted()));
    }
    let used: usize = spans.iter().map(|s| s.content.width()).sum();
    let chip = mode_chip(app, (area.width as usize).saturating_sub(used));
    let width: usize = chip.iter().map(|s| s.content.width()).sum();
    let pad = (area.width as usize).saturating_sub(used + width);
    spans.push(s(" ".repeat(pad), pal.text()));
    spans.extend(chip);
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// The header with the big mark (`mark::header_cells`) in its own place at the top left,
/// from column 1, and the words to its right. Beside the full lockup: the model, the mode
/// on the right, then the folder and the effort; beside the medium and ASCII marks, "low"
/// before the model. The hole is the light (`mark::header_cells`); a sheen passes across
/// the mark once the launch has docked and every few seconds while LOW works.
fn draw_big_header(
    f: &mut Frame,
    app: &App,
    area: Rect,
    size: crate::mark::Size,
    light: crate::mark::Light,
) {
    use crate::mark;
    let pal = &app.pal;
    let st = &app.state;
    let sheen = mark::sheen(app.docked, st.busy && !still(app), app.spinner);
    let buf = f.buffer_mut();
    for (x, y, c, style) in mark::header_cells(size, app.ascii, pal, light, sheen) {
        if x < area.width && y < area.height {
            buf[(area.x + x, area.y + y)].set_char(c).set_style(style);
        }
    }
    let (wx, wy) = size.word_at(app.ascii);
    let words = Rect {
        x: area.x + wx.min(area.width),
        y: area.y + wy.min(area.height),
        width: area.width.saturating_sub(wx),
        height: area.height.saturating_sub(wy).min(2),
    };
    let lockup = size == mark::Size::Full && !app.ascii;
    let mut first = if lockup {
        vec![s(
            st.model.to_string(),
            pal.text().add_modifier(Modifier::BOLD),
        )]
    } else {
        vec![
            s("low", pal.text().add_modifier(Modifier::BOLD)),
            s(format!("  {}", st.model), pal.text()),
        ]
    };
    let mut second = vec![s(app.cwd_label.clone(), pal.muted())];
    if let Some(r) = st.reasoning {
        second.push(s(format!(" · effort {r}"), pal.muted()));
    }
    let used: usize = first.iter().map(|s| s.content.width()).sum();
    let chip = mode_chip(app, (words.width as usize).saturating_sub(used + 1));
    let width: usize = chip.iter().map(|s| s.content.width()).sum();
    let pad = (words.width as usize).saturating_sub(used + width).max(1);
    first.push(s(" ".repeat(pad), pal.text()));
    first.extend(chip);
    f.render_widget(
        Paragraph::new(vec![Line::from(first), Line::from(second)]),
        words,
    );
}

/// The header's mode (ui-spec.md 5.17's calm chip): the mode's name on the surface with a
/// dot in its state's colour. Allow everything alone stays loud (plan 3.1.3). After it, in
/// every mode, how the session runs its commands ([`sandbox_chip`]), when both fit in
/// `room` columns.
pub fn mode_chip(app: &App, room: usize) -> Vec<Span<'static>> {
    let mut spans = mode_only(app);
    let sandbox = sandbox_chip(app);
    let width = |v: &[Span<'static>]| v.iter().map(|s| s.content.width()).sum::<usize>();
    if width(&spans) + width(&sandbox) <= room {
        spans.extend(sandbox);
    }
    spans
}

/// The session's own sandbox, quiet ("sandbox on", "sandbox off"), in the warning colour
/// only when its commands are refused or there is no sandbox here; nothing while the host
/// has not said.
pub fn sandbox_chip(app: &App) -> Vec<Span<'static>> {
    let Some(sb) = &app.state.sandbox else {
        return Vec::new();
    };
    let chip = low_view::sandbox::chip(sb);
    let st = if chip.warn {
        app.pal.warning()
    } else {
        app.pal.muted()
    };
    // The calm chip ends with a space of its own; Allow everything's block does not.
    let gap = if app.state.mode == low_types::PermissionMode::AllowAll {
        " "
    } else {
        ""
    };
    vec![s(gap, app.pal.text()), s(format!("{} ", chip.text), st)]
}

fn mode_only(app: &App) -> Vec<Span<'static>> {
    use low_types::PermissionMode as M;
    let pal = &app.pal;
    let mode = app.state.mode;
    if mode == M::AllowAll {
        return vec![s(
            " ALLOW ALL ",
            pal.warning()
                .add_modifier(Modifier::BOLD)
                .add_modifier(Modifier::REVERSED),
        )];
    }
    let surface = pal.surface();
    let on = |st: Style| match surface.bg {
        Some(bg) => st.bg(bg),
        None => st,
    };
    // Accept edits is a setting, not a caution: a neutral ring.
    let dot = match mode {
        M::Plan => pal.accent(),
        M::Ask => pal.muted(),
        M::AcceptEdits => pal.text(),
        M::Auto | M::AllowAll => pal.error(),
    };
    let mark = match (mode, app.ascii) {
        (M::AcceptEdits, true) => "o",
        (M::AcceptEdits, false) => "○",
        (_, true) => "*",
        (_, false) => "●",
    };
    vec![
        s(" ", on(pal.text())),
        s(mark, on(dot)),
        s(format!(" {mode} "), on(pal.text())),
    ]
}

/// The words of the label over the window's last row while it does not follow.
pub fn below_label(n: usize) -> String {
    let lines = if n == 1 { "line" } else { "lines" };
    format!(" ↓ {n} {lines} below · End ")
}

fn draw_transcript(f: &mut Frame, app: &mut App, area: Rect) {
    app.transcript_width = area.width.saturating_sub(1);
    app.transcript_height = area.height;
    app.below_label = None;
    if app.state.cells.is_empty() {
        let mut welcome = vec![
            Line::from(""),
            Line::from(vec![
                s(
                    "  Welcome to LOW. ",
                    app.pal.accent().add_modifier(Modifier::BOLD),
                ),
                s("Ask anything about this project.", app.pal.text()),
            ]),
            Line::from(s(
                "  Type / for commands, ? for keys. Shift+Tab switches plan / ask / accept-edits.",
                app.pal.muted(),
            )),
        ];
        if let Some(note) = app.welcome_note {
            welcome.push(Line::from(s(format!("  {note}"), app.pal.muted())));
        }
        app.view = crate::app::View::FOLLOW;
        f.render_widget(Paragraph::new(welcome), area);
        app.view_info = crate::TranscriptView {
            area,
            following: true,
            ..Default::default()
        };
        return;
    }
    app.sync_cache();
    let h = area.height as usize;
    let total = app.cache.total();
    let top = app.window_top();
    // Only the window's lines are copied out of the cache.
    let visible = app.cache.lines(top, h);
    let shown = visible.len();
    f.render_widget(Paragraph::new(visible), area);
    let below = total.saturating_sub(top + shown);
    app.view_info = crate::TranscriptView {
        area,
        following: app.view.follow,
        total,
        top,
        below,
        anchor: (!app.view.follow).then_some(app.view.top),
    };
    if !app.view.follow {
        let label = below_label(below);
        let w = (label.width() as u16).min(area.width);
        let r = Rect {
            x: area.x + area.width.saturating_sub(w + 1),
            y: area.y + area.height.saturating_sub(1),
            width: w,
            height: area.height.min(1),
        };
        f.render_widget(
            Paragraph::new(s(label, app.pal.accent().add_modifier(Modifier::REVERSED))),
            r,
        );
        app.below_label = Some(r);
    }
}

fn draw_todos(f: &mut Frame, app: &App, area: Rect) {
    let spans = todo_spans(app, area.width as usize);
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// `spans` cut to `width` cells: a line that does not fit ends with "…" at the right
/// instead of being clipped mid-word by the frame.
pub fn fit(spans: Vec<Span<'static>>, width: usize, pal: &Palette) -> Vec<Span<'static>> {
    let total: usize = spans.iter().map(|s| s.content.width()).sum();
    if total <= width {
        return spans;
    }
    let room = width.saturating_sub(1);
    let mut out = Vec::new();
    let mut used = 0;
    for sp in spans {
        let w = sp.content.width();
        if used + w <= room {
            used += w;
            out.push(sp);
            continue;
        }
        let mut cut = String::new();
        for ch in sp.content.chars() {
            let cw = ch.width().unwrap_or(0);
            if used + cw > room {
                break;
            }
            used += cw;
            cut.push(ch);
        }
        let cut = cut.trim_end().to_string();
        if !cut.is_empty() {
            out.push(Span::styled(cut, sp.style));
        }
        break;
    }
    out.push(s("…", pal.muted()));
    out
}

/// A sent file under its message (plan-attachments 7.13), with the marker and style of
/// a mention: `  ▸ report.pdf · PDF · 12 pages · as text        #6.f2`.
pub fn file_line(card: &low_types::FileCard, width: usize, pal: &Palette) -> Line<'static> {
    let facts = match card.state {
        Some(st) => low_view::attach::gone(st).to_string(),
        None if card.kind == low_types::FileKind::Image
            && card.facts.starts_with(|c: char| c.is_ascii_digit()) =>
        {
            format!("image {}", card.facts)
        }
        None => card.facts.clone(),
    };
    let name_style = if card.state.is_some() {
        pal.muted()
    } else {
        pal.text()
    };
    let handle = card.handle.to_string();
    let room = width.saturating_sub(handle.width() + 2);
    let mut spans = fit(
        vec![
            s("  ▸ ", pal.muted()),
            s(card.name.clone(), name_style),
            s(format!(" · {facts}"), pal.muted()),
        ],
        room,
        pal,
    );
    let used: usize = spans.iter().map(|s| s.content.width()).sum();
    let pad = width.saturating_sub(used + handle.width()).max(2);
    spans.push(s(" ".repeat(pad), pal.muted()));
    spans.push(s(handle, pal.quiet()));
    Line::from(spans)
}

/// The tray (plan-attachments 7.13): a line a file above the message box, in the dim
/// style of the queued rows. A file that waits for a choice has `!` and its way out.
///
/// ```text
///  files  1  screenshot.png   1456 × 819 · ~1.6K tok
///         2  report.pdf       PDF · 12 pages · as text · ~9.1K tok
///      !  3  scan.pdf         no text; this model does not read images    /detach 3
/// ```
pub fn tray_lines(app: &App, width: usize) -> Vec<Line<'static>> {
    let pal = &app.pal;
    let files = &app.tray.files;
    let name_w = files
        .iter()
        .map(|f| low_view::attach::middle(&f.name, 24).width())
        .max()
        .unwrap_or(0);
    let num_w = files.len().to_string().len();
    let mut out = Vec::new();
    for (i, f) in files.iter().enumerate() {
        let held = f.held();
        let error = f
            .plan
            .as_ref()
            .is_some_and(|p| p.level == low_types::Level::Error);
        let lead = if held {
            vec![
                s("     ", pal.muted()),
                s("!", if error { pal.error() } else { pal.warning() }),
                s(" ", pal.muted()),
            ]
        } else if i == 0 {
            vec![s(" files ", pal.muted())]
        } else {
            vec![s("       ", pal.muted())]
        };
        let name = low_view::attach::middle(&f.name, 24);
        let pad = name_w.saturating_sub(name.width());
        let mut spans = lead;
        spans.push(s(format!(" {:>num_w$}  ", i + 1), pal.muted()));
        spans.push(s(
            format!("{name}{}   ", " ".repeat(pad)),
            if held { pal.text() } else { pal.muted() },
        ));
        let facts = crate::files::row_facts(f);
        if held {
            let way = format!("/detach {}", i + 1);
            let used: usize = spans.iter().map(|s| s.content.width()).sum();
            let room = width.saturating_sub(used + way.width() + 4);
            let body = fit(vec![s(facts, pal.text())], room, pal);
            let body_w: usize = body.iter().map(|s| s.content.width()).sum();
            spans.extend(body);
            let gap = width.saturating_sub(used + body_w + way.width()).max(2);
            spans.push(s(" ".repeat(gap), pal.muted()));
            spans.push(s(way, pal.muted()));
        } else {
            let used: usize = spans.iter().map(|s| s.content.width()).sum();
            spans.extend(fit(
                vec![s(facts, pal.muted())],
                width.saturating_sub(used),
                pal,
            ));
        }
        out.push(Line::from(spans));
    }
    out
}

/// The waiting messages, oldest first, and how to send the oldest now.
fn draw_queued(f: &mut Frame, app: &App, area: Rect) {
    let pal = &app.pal;
    let q = &app.state.queued;
    let Some(first) = q.first() else { return };
    let text = first.text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut spans = vec![s("  queued ", pal.muted())];
    let hint = if app.composer.is_empty() {
        format!("  Enter: {}", low_view::format::SEND_NOW.to_lowercase())
    } else {
        String::new()
    };
    let more = if q.len() > 1 {
        format!(" +{}", q.len() - 1)
    } else {
        String::new()
    };
    // The hint and the count keep their place; the message gives way.
    let room = (area.width as usize).saturating_sub(9 + hint.width() + more.width());
    spans.extend(fit(vec![s(text, pal.text())], room, pal));
    spans.push(s(more, pal.muted()));
    spans.push(s(hint, pal.muted()));
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// The plan's line: "todo 3/5 · ◐ <the step in progress>", or the next step when none is
/// in progress. The count keeps its place; the step gives way, as the queued line's
/// message does.
fn todo_spans(app: &App, width: usize) -> Vec<Span<'static>> {
    let pal = &app.pal;
    let todos = &app.state.todos;
    let done = todos
        .iter()
        .filter(|t| t.status == TodoStatus::Done)
        .count();
    let head = format!("  todo {done}/{}", todos.len());
    let step = todos
        .iter()
        .find(|t| t.status == TodoStatus::InProgress)
        .map(|t| ("◐ ", pal.accent(), t))
        .or_else(|| {
            todos
                .iter()
                .find(|t| t.status == TodoStatus::Pending)
                .map(|t| ("○ ", pal.muted(), t))
        });
    let Some((mark, st, t)) = step else {
        return fit(vec![s(head, pal.muted())], width, pal);
    };
    let text = t.text.split_whitespace().collect::<Vec<_>>().join(" ");
    let lead = format!("{head} · ");
    let room = width.saturating_sub(lead.width() + mark.width());
    let mut spans = vec![s(lead, pal.muted()), s(mark, st)];
    spans.extend(fit(vec![s(text, pal.text())], room, pal));
    spans
}

/// The working light (ui-spec.md 5.9): the mark's bars in `text` with the light gliding
/// along the lower bar and back every `motion.working_ms`, a lit run of `accent` cells, the
/// light's in bold and its trail behind it; `◆` in `warning` while it waits for the user.
/// In ASCII a turning bar. With reduced motion it is still, the light at the hole.
fn working_light(app: &App) -> Vec<Span<'static>> {
    use crate::mark::Run;
    let pal = &app.pal;
    if app.state.phase == Phase::Waiting || !app.state.pending.is_empty() {
        return vec![s("  ◆ ", pal.warning())];
    }
    let still = still(app);
    if app.ascii {
        let turn = if still {
            TURNING_ASCII[0]
        } else {
            TURNING_ASCII[app.spinner % TURNING_ASCII.len()]
        };
        return vec![s(format!("  {turn} "), pal.accent())];
    }
    // The spinner counts ticks of about 100 ms.
    let elapsed = if still {
        0.0
    } else {
        app.spinner as f32 / 10.0
    };
    let (at, from) = low_view::motion::working_light(low_view::motion::Tier::Full, elapsed, still);
    let (cells, runs) = crate::mark::working_run(crate::mark::CELLS, at, from);
    let mut out = vec![s("  ", pal.text())];
    for (c, run) in cells.chars().zip(runs) {
        let st = match run {
            Run::Light => pal.accent().add_modifier(Modifier::BOLD),
            Run::Trail => pal.accent(),
            Run::Bar => pal.text(),
        };
        out.push(s(c.to_string(), st));
    }
    out.push(s(" ", pal.text()));
    out
}

fn draw_activity(f: &mut Frame, app: &App, area: Rect) {
    let pal = &app.pal;
    let st = &app.state;
    let secs = st.phase_since.elapsed().as_secs();
    let line = if !st.busy && !app.tray.is_empty() {
        // With files in the tray: what holds Enter, else what the files cost.
        match app.tray.hold() {
            Some(h) if h.choice => Line::from(vec![
                s("  ! ", pal.warning()),
                s(
                    clip(&h.words, (area.width as usize).saturating_sub(4)),
                    pal.text(),
                ),
            ]),
            Some(h) => Line::from(s(format!("  {}", h.words), pal.muted())),
            None => {
                let room = crate::files::room(&app.state);
                Line::from(s(format!("  {}", app.tray.total_line(&room)), pal.muted()))
            }
        }
    } else if !st.busy {
        let keys =
            "Enter send · Alt+Enter newline · / commands · ? keys · Shift+Tab mode · Esc stop";
        // A local model that has not loaded: it loads with the next message.
        let local = st.place == Some(low_types::ModelPlace::Local);
        // Background commands that run: "1 background command running", first.
        let running = low_view::procs::status_words(st.running_processes())
            .map(|w| crate::agents::plain(&format!("{w} · "), app.ascii))
            .unwrap_or_default();
        if local && !st.loaded && st.loading.is_none() {
            Line::from(s(
                format!("  {running}{} · {keys}", low_view::format::NOT_LOADED),
                pal.muted(),
            ))
        } else {
            Line::from(s(format!("  {running}{keys}"), pal.muted()))
        }
    } else if let Some(l) = &st.loading {
        // The session's local model loads (ui-spec.md 5.10): its stage and the time left.
        let mut text = low_view::format::load_line(
            &l.model,
            l.stage,
            l.eta_ms,
            st.phase_since.elapsed().as_secs_f64(),
        );
        if let (Some(need), Some(budget)) = (l.needed_mib, l.budget_mib) {
            text += &format!(" · needs {}", low_view::format::memory_of(need, budget));
        }
        let mut spans = working_light(app);
        spans.push(s(text, pal.muted()));
        spans.push(s("   esc to stop", pal.muted()));
        Line::from(spans)
    } else if let low_view::format::Activity::Agents { counts, step } =
        low_view::format::Activity::of(st)
    {
        // The batch's time: from its first start (as the phase's, but by the nodes'
        // own clock).
        let now = app.now_ms();
        let batch = st
            .agents
            .of_turn(st.turn())
            .filter(|e| e.node.status.is_live())
            .filter_map(|e| e.node.started_ms)
            .min()
            .map_or(secs, |start| now.saturating_sub(start) / 1000);
        agents_activity(app, &counts, step, batch, area.width as usize)
    } else {
        let text = match &st.phase {
            Phase::Reading => match &st.reading {
                Some(r) if r.total > 0 => {
                    let eta = st
                        .read_eta()
                        .map(|e| format!(" · ~{e:.0}s left"))
                        .unwrap_or_default();
                    format!(
                        "reading {}/{} tok · {} cached · {:.0} t/s{eta}",
                        fmt_k(r.processed),
                        fmt_k(r.total),
                        fmt_k(r.cached),
                        r.tok_per_s
                    )
                }
                _ => format!("reading… {secs}s"),
            },
            Phase::Thinking => format!("thinking… {secs}s"),
            Phase::Writing => format!("writing… {secs}s"),
            Phase::Tool(t) => format!("running {t} · {secs}s"),
            Phase::Waiting => "waiting for you".to_string(),
            Phase::Idle => String::new(),
        };
        let mut spans = working_light(app);
        spans.push(s(text, pal.muted()));
        spans.push(s("   esc to stop", pal.muted()));
        Line::from(spans)
    };
    f.render_widget(Paragraph::new(line), area);
}

/// The activity line while the turn's sub-agents are live (the plan for parallel
/// sub-agents, 4.8, T1): their counts in lower case, the batch's time unless one waits for
/// the user, then "esc to stop" and the key to the Agents screen, which goes first when the
/// line does not fit.
fn agents_activity(
    app: &App,
    counts: &low_types::AgentCounts,
    step: Option<&str>,
    secs: u64,
    width: usize,
) -> Line<'static> {
    let pal = &app.pal;
    let (text, then) = low_view::agents::status_words(counts, step).unwrap_or_else(|| {
        (
            counts.working_words().unwrap_or_else(|| "waiting".into()),
            String::new(),
        )
    });
    let waits = counts.waiting > 0;
    let mut words = crate::agents::lower_first(&text);
    if !then.is_empty() {
        words += &format!(" · {then}");
    }
    if !waits {
        words += &format!(" · {secs}s");
    }
    let words = crate::agents::plain(&words, app.ascii);
    let light = working_light(app);
    let light_w: usize = light.iter().map(|s| s.content.width()).sum();
    let mut keys: Vec<&str> = Vec::new();
    if !waits {
        keys.push("esc to stop");
    }
    keys.push(low_view::words::TUI_AGENTS_HINT);
    // The hint to the screen goes first, then "esc to stop".
    while !keys.is_empty() {
        let tail = 3 + keys.join(" · ").width();
        if light_w + words.width() + tail <= width {
            break;
        }
        keys.pop();
    }
    let mut spans = light;
    spans.push(s(clip(&words, width.saturating_sub(light_w)), pal.muted()));
    if !keys.is_empty() {
        spans.push(s(format!("   {}", keys.join(" · ")), pal.muted()));
    }
    Line::from(spans)
}

/// The empty message box's hint gains this where the terminal can read the clipboard.
pub const PASTE_HINT: &str = "Ctrl+V pastes an image";

/// The command menu above the message box (ui-spec.md 5.17): at most eight rows, then it
/// scrolls; each a command, its arguments and what it does; the keys at its foot.
fn draw_menu(f: &mut Frame, app: &mut App, open: &crate::menu::Open, composer: Rect, top: u16) {
    let pal = &app.pal;
    let n = open.items.len();
    // Room above the box, below the header: the rows, and the frame's two lines.
    let room = composer.y.saturating_sub(top) as usize;
    let rows = n.clamp(1, crate::menu::ROWS).min(room.saturating_sub(2));
    let width = composer.width;
    if rows == 0 || width < 24 {
        app.menu.drawn = None;
        return;
    }
    let area = Rect {
        x: composer.x,
        y: composer.y - rows as u16 - 2,
        width,
        height: rows as u16 + 2,
    };
    f.render_widget(Clear, area);
    let inner_w = (width - 2) as usize;
    let ascii = app.ascii;
    let keys = clip(
        &menu_words(low_view::slash::MENU_KEYS, ascii),
        inner_w.saturating_sub(2),
    );
    let mut block = Block::new()
        .borders(Borders::ALL)
        .border_style(pal.border())
        .style(pal.base())
        .title(s(format!(" {} ", low_view::slash::MENU_NAME), pal.muted()))
        .title_bottom(s(format!(" {keys} "), pal.muted()));
    if n > rows {
        block = block.title(
            Line::from(s(format!(" {}/{n} ", open.selected + 1), pal.muted())).right_aligned(),
        );
    }
    let inner = block.inner(area);
    f.render_widget(block, area);
    if n == 0 {
        let line = Line::from(s(format!(" {}", low_view::slash::NO_MATCH), pal.muted()));
        f.render_widget(Paragraph::new(line), inner);
        app.menu.drawn = None;
        return;
    }
    let first = crate::menu::first_shown(open.selected, rows);
    // The names and arguments in one column, as wide as the widest shown (at most half).
    let shown = &open.items[first..(first + rows).min(n)];
    let col = shown
        .iter()
        .map(|i| {
            i.name.width()
                + if i.args.is_empty() {
                    0
                } else {
                    1 + i.args.width()
                }
        })
        .max()
        .unwrap_or(0)
        .min(inner_w / 2);
    let about_w = inner_w.saturating_sub(1 + col + 2);
    let mut lines = Vec::new();
    for (k, item) in shown.iter().enumerate() {
        let on = first + k == open.selected;
        let name = clip(&item.name, col);
        let mut used = name.width();
        let mut spans = vec![
            s(pointer(on, ascii), pal.accent()),
            s(
                name,
                if on {
                    pal.accent().add_modifier(Modifier::BOLD)
                } else {
                    pal.text()
                },
            ),
        ];
        if !item.args.is_empty() && used + 1 < col {
            let args = clip(&item.args, col - used - 1);
            used += 1 + args.width();
            spans.push(s(format!(" {args}"), pal.muted()));
        }
        spans.push(s(" ".repeat(col.saturating_sub(used) + 2), pal.muted()));
        spans.push(s(clip(&item.about, about_w), pal.muted()));
        let mut line = Line::from(spans);
        if on {
            line = line.style(pal.selected());
        }
        lines.push(line);
    }
    f.render_widget(Paragraph::new(ascii_lines(lines, ascii)), inner);
    app.menu.drawn = Some((
        Rect {
            height: shown.len() as u16,
            ..inner
        },
        (first..first + shown.len()).map(Some).collect(),
    ));
}

/// The selected row's pointer.
fn pointer(on: bool, ascii: bool) -> &'static str {
    match (on, ascii) {
        (false, _) => " ",
        (true, false) => "›",
        (true, true) => ">",
    }
}

/// The menu's words as the terminal can draw them: in ASCII (`LOW_ASCII=1`, a locale that
/// is not UTF-8) the arrows, pointer, ellipsis and dots become plain letters.
fn menu_words(text: &str, ascii: bool) -> String {
    if !ascii {
        return text.to_string();
    }
    text.replace("↑↓", "up/down")
        .replace('›', ">")
        .replace('…', "...")
        .replace('·', "-")
        .replace('●', "*")
        .chars()
        .map(|c| if c.is_ascii() { c } else { '?' })
        .collect()
}

fn ascii_lines(lines: Vec<Line<'static>>, ascii: bool) -> Vec<Line<'static>> {
    if !ascii {
        return lines;
    }
    lines
        .into_iter()
        .map(|mut l| {
            for sp in l.spans.iter_mut() {
                sp.content = menu_words(&sp.content, true).into();
            }
            l
        })
        .collect()
}

/// The menu's second stage (ui-spec.md 5.17): a command's choices in the same box, under
/// its title ("/model · choose a model"): headings, each choice with the value in effect
/// marked "current" and a short detail, notes such as "Loading…". At most eight rows, then
/// it scrolls with its "k/n". A free-text argument shows its usage instead.
fn draw_args(f: &mut Frame, app: &mut App, args: &crate::menu::Args, composer: Rect, top: u16) {
    use low_view::slash::{ArgLine, args as words};
    let pal = &app.pal;
    let ascii = app.ascii;
    let menu = &args.menu;
    let choices = menu.choices();
    let n = choices.len();
    // The lines: the list, or the usage, or the one row saying nothing matches.
    let mut list: Vec<ArgLine> = menu.lines.clone();
    if let Some(hint) = &menu.hint {
        list = vec![ArgLine::Note {
            text: hint.clone(),
            detail: String::new(),
        }];
    } else if list.is_empty() || (n == 0 && list.iter().all(|l| matches!(l, ArgLine::Heading(_)))) {
        list = vec![ArgLine::Note {
            text: words::NO_CHOICE.into(),
            detail: String::new(),
        }];
    }
    // Each line's choice, by its place among the choices.
    let mut k = 0;
    let index: Vec<Option<usize>> = list
        .iter()
        .map(|l| match l {
            ArgLine::Choice(_) => {
                k += 1;
                Some(k - 1)
            }
            _ => None,
        })
        .collect();
    let room = composer.y.saturating_sub(top) as usize;
    let rows = list
        .len()
        .clamp(1, crate::menu::ROWS)
        .min(room.saturating_sub(2));
    let width = composer.width;
    if rows == 0 || width < 24 {
        app.menu.drawn = None;
        return;
    }
    let area = Rect {
        x: composer.x,
        y: composer.y - rows as u16 - 2,
        width,
        height: rows as u16 + 2,
    };
    f.render_widget(Clear, area);
    let inner_w = (width - 2) as usize;
    let foot = if menu.hint.is_some() {
        words::HINT_KEYS
    } else {
        words::ARG_KEYS
    };
    let keys = clip(&menu_words(foot, ascii), inner_w.saturating_sub(2));
    let title = clip(&menu_words(&menu.title, ascii), inner_w.saturating_sub(10));
    let mut block = Block::new()
        .borders(Borders::ALL)
        .border_style(pal.border())
        .style(pal.base())
        .title(s(format!(" {title} "), pal.muted()))
        .title_bottom(s(format!(" {keys} "), pal.muted()));
    if list.len() > rows && n > 0 {
        block = block.title(
            Line::from(s(format!(" {}/{n} ", args.selected + 1), pal.muted())).right_aligned(),
        );
    }
    let inner = block.inner(area);
    f.render_widget(block, area);
    // The selected choice's line is in view, at the bottom once the list scrolls; on the
    // last choice, the headings and notes after it too ("Loading…").
    let at = if n > 0 && args.selected + 1 == n {
        list.len() - 1
    } else {
        index
            .iter()
            .position(|i| *i == Some(args.selected))
            .unwrap_or(0)
    };
    let first = crate::menu::first_shown(at, rows);
    let shown = &list[first..(first + rows).min(list.len())];
    let theme_swatch = menu.command == "/theme";
    let swatch_w = if theme_swatch { 5 } else { 0 };
    // The labels in one column, as wide as the widest shown (at most half), with the
    // "current" mark after the label of the value in effect.
    let mark = format!("  {}", words::CURRENT);
    let col = shown
        .iter()
        .map(|l| match l {
            ArgLine::Choice(c) => c.label.width() + if c.current { mark.width() } else { 0 },
            ArgLine::Note { text, detail } if !detail.is_empty() => text.width(),
            _ => 0,
        })
        .max()
        .unwrap_or(0)
        .min(inner_w / 2);
    let detail_w = inner_w.saturating_sub(1 + col + 2 + swatch_w);
    let mut lines = Vec::new();
    for (k, line) in shown.iter().enumerate() {
        let on = index[first + k] == Some(args.selected);
        let l = match line {
            ArgLine::Heading(h) => Line::from(vec![
                s(" ", pal.muted()),
                s(
                    clip(h, inner_w.saturating_sub(1)),
                    pal.muted().add_modifier(Modifier::BOLD),
                ),
            ]),
            ArgLine::Note { text, detail } => {
                let mut spans = vec![s(" ", pal.muted())];
                if detail.is_empty() {
                    spans.push(s(clip(text, inner_w.saturating_sub(1)), pal.muted()));
                } else {
                    let t = clip(text, col.max(1));
                    let pad = col.saturating_sub(t.width()) + 2;
                    spans.push(s(t, pal.muted()));
                    spans.push(s(" ".repeat(pad), pal.muted()));
                    spans.push(s(clip(detail, detail_w + swatch_w), pal.muted()));
                }
                Line::from(spans)
            }
            ArgLine::Choice(c) => {
                let room = if c.current {
                    col.saturating_sub(mark.width())
                } else {
                    col
                };
                let label = clip(&c.label, room.max(1));
                let mut used = label.width();
                let mut spans = vec![
                    s(pointer(on, ascii), pal.accent()),
                    s(
                        label,
                        if on {
                            pal.accent().add_modifier(Modifier::BOLD)
                        } else {
                            pal.text()
                        },
                    ),
                ];
                if c.current && used + mark.width() <= col {
                    used += mark.width();
                    spans.push(s(mark.clone(), pal.accent()));
                }
                spans.push(s(" ".repeat(col.saturating_sub(used) + 2), pal.muted()));
                if theme_swatch {
                    spans.extend(swatch(app, &c.value, ascii));
                }
                spans.push(s(clip(&c.detail, detail_w), pal.muted()));
                let mut l = Line::from(spans);
                if on {
                    l = l.style(pal.selected());
                }
                l
            }
        };
        lines.push(l);
    }
    f.render_widget(Paragraph::new(ascii_lines(lines, ascii)), inner);
    app.menu.drawn = Some((
        Rect {
            height: shown.len() as u16,
            ..inner
        },
        index[first..first + shown.len()].to_vec(),
    ));
}

/// A theme's preview in its row: its text and accent on its own background.
fn swatch(app: &App, name: &str, ascii: bool) -> Vec<Span<'static>> {
    let Ok(theme) = low_view::theme::load(&app.themes_dir, name) else {
        return vec![s("     ", app.pal.muted())];
    };
    if theme.terminal_default {
        return vec![s(" Aa  ", app.pal.text())];
    }
    let c = &theme.colors;
    let bg = app.pal.color(c.background);
    let dot = if ascii { "*" } else { "●" };
    vec![
        s(" Aa", Style::default().fg(app.pal.color(c.text)).bg(bg)),
        s(
            format!("{dot} "),
            Style::default().fg(app.pal.color(c.accent)).bg(bg),
        ),
    ]
}

fn draw_composer(f: &mut Frame, app: &App, area: Rect) {
    let pal = &app.pal;
    let asking = matches!(app.state.pending.front(), Some(Pending::Ask(_)));
    let title = if asking {
        " your answer "
    } else if app.state.busy {
        " message (sent after this turn) "
    } else {
        " message "
    };
    // The command the message starts with: in the accent when there is one of that name,
    // in the warning colour with a quiet hint when there is none.
    let validity = if asking { None } else { app.validity() };
    let mut block = Block::new()
        .borders(Borders::ALL)
        .border_style(if !app.state.pending.is_empty() && !asking {
            pal.border()
        } else if app.state.mode == low_types::PermissionMode::AllowAll {
            pal.warning()
        } else {
            pal.accent()
        })
        .title(s(title, pal.muted()));
    if validity == Some(low_view::slash::Validity::Unknown) {
        let hint = low_view::slash::unknown_hint(app.composer.first_word());
        let hint = clip(&hint, (area.width as usize).saturating_sub(4));
        block = block.title_bottom(s(format!(" {hint} "), pal.warning()));
    }
    let inner = block.inner(area);
    f.render_widget(block, area);
    if app.composer.is_empty() {
        let mut hint = if asking {
            "type an answer, or a number to pick an option".to_string()
        } else {
            "Ask LOW anything about this project…".to_string()
        };
        let paste = format!(" · {PASTE_HINT}");
        if !asking
            && app.clipboard.is_some()
            && app.files.is_some()
            && hint.width() + paste.width() <= inner.width as usize
        {
            hint.push_str(&paste);
        }
        f.render_widget(Paragraph::new(s(hint, pal.muted())), inner);
        f.set_cursor_position((inner.x, inner.y));
        return;
    }
    let (rows, (cr, cc)) = app.composer.layout(inner.width as usize);
    let h = inner.height as usize;
    if h == 0 {
        return;
    }
    let first = if cr >= h { cr + 1 - h } else { 0 };
    let command = match validity {
        Some(low_view::slash::Validity::Known) => Some(pal.accent()),
        Some(low_view::slash::Validity::Unknown) => Some(pal.warning()),
        _ => None,
    };
    let lines: Vec<Line<'static>> = rows
        .iter()
        .enumerate()
        .skip(first)
        .take(h)
        .map(|(i, r)| match command {
            // The command is the first row's first word.
            Some(style) if i == 0 => {
                let end = r.find(char::is_whitespace).unwrap_or(r.len());
                Line::from(vec![
                    s(r[..end].to_string(), style),
                    s(r[end..].to_string(), pal.text()),
                ])
            }
            _ => Line::from(s(r.clone(), pal.text())),
        })
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
    f.set_cursor_position((inner.x + cc as u16, inner.y + (cr - first) as u16));
}

fn draw_status(f: &mut Frame, app: &App, area: Rect) {
    let pal = &app.pal;
    let m = &app.state.meter;
    let bar_w = 12usize;
    let frac = if m.window > 0 {
        (m.used as f32 / m.window as f32).min(1.0)
    } else {
        0.0
    };
    let filled = (frac * bar_w as f32).round() as usize;
    let mstyle = pal.meter(m.used, m.warn_at, m.compact_at);
    let mut spans = vec![
        s(" ctx ", pal.muted()),
        s("█".repeat(filled), mstyle),
        s("░".repeat(bar_w - filled), pal.border()),
        s(
            format!(
                " {}/{} {:.0}%",
                fmt_k(m.used),
                fmt_k(m.window),
                frac * 100.0
            ),
            mstyle,
        ),
    ];
    // The last turn's tokens in the apps' words ("input 8.1K · output 412 · 97 % cached");
    // before a turn, what the server holds.
    match app.state.last_turn.as_ref() {
        Some(t) => spans.push(s(
            format!(" · {}", low_view::format::turn_tokens(t)),
            pal.muted(),
        )),
        None if m.cached_prefix > 0 => spans.push(s(
            format!(" · cached {}", fmt_k(m.cached_prefix)),
            pal.muted(),
        )),
        None => {}
    }
    // While a turn runs, the background commands that run are said here (idle, the line
    // above says them).
    if app.state.busy
        && let Some(w) = low_view::procs::status_words(app.state.running_processes())
    {
        spans.push(s(
            crate::agents::plain(&format!(" · {w}"), app.ascii),
            pal.muted(),
        ));
    }
    // A local model's speeds in the apps' words: "input 118 tok/s · output 12.4 tok/s".
    if let Some(line) = app
        .state
        .last_timings
        .as_ref()
        .and_then(|t| low_view::format::speeds(t.read_tps(), t.gen_tps()))
    {
        spans.push(s(format!(" · {line}"), pal.muted()));
    }
    // Who pays, in the words the apps use (ui-spec.md 5.18); a plan the line names below
    // is not said twice.
    let plan_named = app.plan().is_some();
    if let Some(cost) = cost_words(app).filter(|_| !(plan_named && is_plan(app))) {
        spans.push(s(format!(" · {cost}"), pal.muted()));
    }
    if let Some(plan) = app.plan() {
        // Requests use the ChatGPT plan: say so, then who and where usage is managed, as
        // far as the width allows.
        let mut used: usize = spans.iter().map(|s| s.content.width()).sum();
        let usage_link = low_types::CHATGPT_USAGE_URL.trim_start_matches("https://");
        let mut parts = vec![(" · Using ChatGPT plan".to_string(), pal.accent())];
        if let Some(a) = &plan.account {
            parts.push((format!(" · {a}"), pal.muted()));
        }
        parts.push((format!(" · {usage_link}"), pal.muted()));
        for (text, st) in parts {
            let w = text.width();
            if used + w > area.width as usize {
                break;
            }
            used += w;
            spans.push(s(text, st));
        }
    }
    f.render_widget(Paragraph::new(Line::from(spans)).style(pal.surface()), area);
}

/// The title of the engine's `/usage` report (`Event::Report`).
pub const USAGE_REPORT: &str = "Usage";

/// What the status bar says of the session's cost, as the apps' status line does
/// (`low_view::usage::session_cost`): nothing for a local model.
fn cost_words(app: &App) -> Option<String> {
    let st = &app.state;
    low_view::usage::session_cost(&st.stats, st.billing, st.price.as_ref()).status
}

fn is_plan(app: &App) -> bool {
    app.state.billing == Some(low_types::Billing::Plan)
}

/// `text` cut to `width` columns, with an ellipsis when it was longer.
pub(crate) fn clip(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w + 1 > width {
            break;
        }
        used += w;
        out.push(c);
    }
    out.push('…');
    out
}

fn modal_area(body: Rect, lines: usize) -> Rect {
    let h = (lines as u16 + 2).min(body.height.saturating_sub(1)).max(5);
    let w = body.width.saturating_sub(4).min(110);
    Rect {
        x: body.x + (body.width - w) / 2,
        y: body.y + body.height.saturating_sub(h),
        width: w,
        height: h,
    }
}

fn draw_pending(f: &mut Frame, app: &App, body: Rect, p: &Pending) {
    let pal = &app.pal;
    let mut lines: Vec<Line<'static>> = Vec::new();
    let (title, footer) = match p {
        Pending::Approval(r) => {
            if let Some(from) = low_view::format::approval_from(r) {
                lines.push(Line::from(s(from, pal.muted())));
            }
            if let Some(heading) = low_view::format::approval_heading(r) {
                lines.push(Line::from(s(heading, pal.accent())));
            }
            for risk in &r.risk {
                lines.push(Line::from(vec![
                    s("! ", pal.warning()),
                    s(risk.clone(), pal.warning()),
                ]));
            }
            if let Some((kind, prev)) = low_view::format::approval_preview(r) {
                let max = (body.height as usize).saturating_sub(8).max(4);
                let all: Vec<&str> = prev.lines().collect();
                for l in all.iter().take(max) {
                    let st = match kind {
                        PreviewKind::Diff => diff_line(l, pal),
                        PreviewKind::Command => pal.code(),
                        PreviewKind::Text => pal.text(),
                    };
                    let prefix = if kind == PreviewKind::Command {
                        "$ "
                    } else {
                        ""
                    };
                    lines.push(Line::from(s(format!("{prefix}{l}"), st)));
                }
                if all.len() > max {
                    lines.push(Line::from(s(
                        format!("… {} more lines", all.len() - max),
                        pal.muted(),
                    )));
                }
            }
            let is_plan = r.kind == low_types::ToolKind::Meta;
            let offers = crate::app::Offers::of(r);
            let footer = if is_plan {
                "[a] approve, allow edits   [y] approve, ask per edit   [n] keep planning   [esc] stop".to_string()
            } else if r.scopes.is_empty() {
                let always = r
                    .suggested_rule
                    .as_ref()
                    .map(|x| format!("[a] always ({x})"))
                    .unwrap_or_else(|| "[a] allow for this session".into());
                format!("[y] yes   {always}   [n] no   [esc] stop")
            } else {
                // The line under the prompt says what `a` grants, or why only once.
                let rules = if r.rules.is_empty() {
                    r.suggested_rule.iter().cloned().collect()
                } else {
                    r.rules.clone()
                };
                // A grant that is more than a pattern (leaving the sandbox, one exact
                // command, a folder to read) says what it covers.
                let grant = offers
                    .rule
                    .then(|| low_view::format::session_grant_line(&rules))
                    .flatten();
                let scope = if let Some(grant) = grant {
                    format!("[a] {grant}")
                } else if offers.rule && !rules.is_empty() {
                    format!("[a] allows {} for this session", rules.join(", "))
                } else if offers.rule {
                    "[a] allows this for the session".to_string()
                } else if offers.tool {
                    format!("[t] allows {}", crate::app::tool_scope(r))
                } else {
                    r.why.clone().unwrap_or_else(|| {
                        "Asked every time: it cannot be allowed for longer".into()
                    })
                };
                lines.push(Line::from(""));
                // How long a grant can last ("For this session at most: …"), when more
                // than once is offered; with only once, `scope` is that line.
                if let Some(why) = r.why.as_deref().filter(|w| !w.trim().is_empty())
                    && (offers.rule || offers.tool)
                {
                    lines.push(Line::from(s(why.to_string(), pal.muted())));
                }
                lines.push(Line::from(s(scope, pal.muted())));
                let mut keys = vec!["[y] once".to_string()];
                if offers.rule {
                    keys.push("[a] this pattern".into());
                }
                if offers.tool {
                    keys.push(format!("[t] {}", crate::app::tool_scope(r)));
                }
                keys.push("[n] no".into());
                keys.push("[esc] stop".into());
                keys.join("   ")
            };
            // A command the model labelled asks in its words: "Run the parser tests?" The
            // request carries the label; an older engine's only in the tool cell.
            let label = r.label.as_deref().or_else(|| {
                app.state
                    .cells
                    .iter()
                    .rev()
                    .find(|c| c.call.as_deref() == Some(r.call.id.as_str()))
                    .and_then(|c| c.label.as_deref())
            });
            let question = match low_view::format::label_question(label) {
                _ if is_plan => r.title.clone(),
                Some(q) => q,
                None => format!("Allow {}?", r.title),
            };
            (format!(" {question} "), footer)
        }
        Pending::Ask(q) => {
            lines.extend(wrap(
                vec![s(q.question.clone(), pal.text())],
                100,
                vec![],
                vec![],
            ));
            for (i, o) in q.options.iter().enumerate() {
                lines.push(Line::from(vec![
                    s(format!("  [{}] ", i + 1), pal.accent()),
                    s(o.clone(), pal.text()),
                ]));
            }
            (
                " Question ".to_string(),
                "type below and press Enter · a number picks an option · [esc] stop".to_string(),
            )
        }
    };
    lines.push(Line::from(""));
    // More requests wait (several sub-agents ask): Tab shows the next (4.8, T5).
    let more = app.state.pending.len().saturating_sub(1);
    if more > 0 {
        let words = low_view::words::fill(
            low_view::words::TUI_MORE_WAITING,
            &[("n", &more.to_string())],
        );
        lines.push(Line::from(s(
            crate::agents::plain(&words, app.ascii),
            pal.warning(),
        )));
    }
    lines.push(Line::from(s(footer, pal.accent())));
    let area = modal_area(body, lines.len());
    f.render_widget(Clear, area);
    let block = Block::new()
        .borders(Borders::ALL)
        .border_style(pal.warning())
        .title(s(title, pal.warning().add_modifier(Modifier::BOLD)))
        .style(pal.base());
    let inner = block.inner(area);
    f.render_widget(block, area);
    let take = inner.height as usize;
    let skip = lines.len().saturating_sub(take);
    // Keep the footer visible: drop preview lines from the top if needed.
    let shown: Vec<Line<'static>> = lines.into_iter().skip(skip).collect();
    f.render_widget(Paragraph::new(shown), inner);
}

/// The confirmation before Allow everything (plan 3.1.3): the same three lines as the
/// apps' dialog; `y` confirms, anything else cancels.
fn draw_allow_all(f: &mut Frame, app: &App, body: Rect, info: Option<&low_types::AllowAllInfo>) {
    let pal = &app.pal;
    let project = std::path::Path::new(&app.state.session.cwd)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| app.cwd_label.clone());
    let width = body.width.saturating_sub(8).min(100) as usize;
    let mut lines = wrap(
        vec![s(
            "LOW will edit files and run commands in this session without asking.",
            pal.text(),
        )],
        width,
        vec![],
        vec![],
    );
    lines.push(Line::from(""));
    let mut item = |mark: &str, st: Style, text: String| {
        lines.extend(wrap(
            vec![s(text, pal.text())],
            width,
            vec![s(format!("{mark} "), st)],
            vec![s("  ", st)],
        ));
    };
    // The session's own sandbox; while the host has not said, what Settings says.
    use low_view::sandbox::AllowAllLine;
    let fallback = info.map(|i| low_types::SessionSandbox {
        state: if i.sandbox {
            low_types::SandboxState::Verified
        } else {
            low_types::SandboxState::Off
        },
        net: low_types::NetMode::from_bool(i.network),
        ..Default::default()
    });
    match app.state.sandbox.as_ref().or(fallback.as_ref()) {
        Some(sb) => match low_view::sandbox::allow_all_line(sb) {
            AllowAllLine::Shield(words) => item("◆", pal.accent(), words),
            AllowAllLine::Warning(words) => item("!", pal.warning(), format!("{words}.")),
        },
        None => item(
            "◆",
            pal.accent(),
            "Commands start inside the sandbox when it is on.".into(),
        ),
    }
    let asks = info.map_or(0, |i| i.ask_rules.len());
    let ask_rules = match asks {
        0 => String::new(),
        1 => "; your 1 \"ask first\" rule".into(),
        n => format!("; your {n} \"ask first\" rules"),
    };
    item(
        "!",
        pal.warning(),
        format!("Still asked: erasing a disk or your home folder{ask_rules}."),
    );
    let deny = if info.is_some_and(|i| !i.deny_rules.is_empty()) {
        "; your deny rules"
    } else {
        ""
    };
    item(
        "✗",
        pal.error(),
        format!("Still blocked: keys and credentials{deny}."),
    );
    lines.push(Line::from(""));
    lines.extend(wrap(
        vec![s(
            "It lasts until you change the mode or this session closes. It is never a default.",
            pal.muted(),
        )],
        width,
        vec![],
        vec![],
    ));
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        s(
            "[y] allow everything",
            pal.warning().add_modifier(Modifier::BOLD),
        ),
        s("   any other key cancels", pal.muted()),
    ]));
    let area = modal_area(body, lines.len());
    f.render_widget(Clear, area);
    let block = Block::new()
        .borders(Borders::ALL)
        .border_style(pal.warning())
        .title(s(
            format!(" Allow everything in {project}? "),
            pal.warning().add_modifier(Modifier::BOLD),
        ))
        .style(pal.base());
    let inner = block.inner(area);
    f.render_widget(block, area);
    // Keep the keys in view on a short screen.
    let skip = lines.len().saturating_sub(inner.height as usize);
    f.render_widget(Paragraph::new(lines.split_off(skip)), inner);
}

/// Quitting while background commands run: "This session has 2 background commands
/// running. Closing it stops them." with Close and stop and Cancel.
fn draw_quit(f: &mut Frame, app: &App, body: Rect, running: usize) {
    use low_view::words;
    let pal = &app.pal;
    let width = body.width.saturating_sub(8).min(72) as usize;
    let text = low_view::procs::close_words(running).unwrap_or_default();
    let mut lines = wrap(vec![s(text, pal.text())], width, vec![], vec![]);
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        s(
            format!("[y] {}", words::CLOSE_AND_STOP),
            pal.warning().add_modifier(Modifier::BOLD),
        ),
        s(format!("   [Esc] {}", words::CANCEL), pal.muted()),
    ]));
    let area = modal_area(body, lines.len());
    f.render_widget(Clear, area);
    let block = Block::new()
        .borders(Borders::ALL)
        .border_style(pal.warning())
        .style(pal.base());
    let inner = block.inner(area);
    f.render_widget(block, area);
    let skip = lines.len().saturating_sub(inner.height as usize);
    f.render_widget(Paragraph::new(lines.split_off(skip)), inner);
}

/// Chords as the help lists them: `Ctrl+T`, `Shift+Tab`, `Esc`, `End / Ctrl+End`; "none"
/// for an action left without a key.
pub(crate) fn keycaps(chords: &[low_view::keymap::Chord]) -> String {
    if chords.is_empty() {
        return "none".into();
    }
    let one = |c: &low_view::keymap::Chord| {
        let m = c.mods;
        let mut parts: Vec<String> = [
            (m.cmd, "Cmd"),
            (m.ctrl, "Ctrl"),
            (m.alt, "Alt"),
            (m.shift, "Shift"),
        ]
        .into_iter()
        .filter(|(on, _)| *on)
        .map(|(_, name)| name.to_string())
        .collect();
        let key = c.key.wire();
        parts.push(match key.as_str() {
            "page_up" => "PgUp".into(),
            "page_down" => "PgDn".into(),
            k if k.chars().count() == 1 => k.to_uppercase(),
            k => {
                let mut cs = k.chars();
                cs.next()
                    .map(|f| f.to_uppercase().chain(cs).collect())
                    .unwrap_or_default()
            }
        });
        parts.join("+")
    };
    chords.iter().map(one).collect::<Vec<_>>().join(" / ")
}

fn draw_help(f: &mut Frame, app: &App, body: Rect) {
    let pal = &app.pal;
    let mut lines = vec![Line::from(s(
        "Keys",
        pal.accent().add_modifier(Modifier::BOLD),
    ))];
    use low_view::keymap::Action;
    // The rebindable keys as the keymap has them (`[keys]` in config.toml).
    let key = |a: Action| keycaps(app.keymap.chords(a));
    for (k, d) in [
        ("Enter".to_string(), "send"),
        ("Alt+Enter / Ctrl+J".into(), "new line"),
        (key(Action::StopTurn), "stop the current turn"),
        (
            key(Action::CycleMode),
            "cycle mode: ask → accept-edits → plan",
        ),
        (key(Action::ToggleReasoning), "show/hide reasoning"),
        (key(Action::ToggleLastTool), "expand the last tool output"),
        ("Ctrl+G".into(), "agents: this session's sub-agents"),
        ("PgUp / PgDn, Ctrl+↑/↓".into(), "scroll · End follows"),
        (
            "Wheel".into(),
            "scroll · Shift (Option in iTerm2) selects text",
        ),
        (
            "↑ / ↓".into(),
            "message history · in an empty box, scroll while a turn runs",
        ),
        ("/".into(), "commands: ↑ ↓ choose, Tab or Enter put one in"),
        ("Ctrl+V".into(), "paste an image or copied files"),
        ("Ctrl+D".into(), "quit"),
    ] {
        lines.push(Line::from(vec![
            s(format!("  {k:<24}"), pal.text()),
            s(d, pal.muted()),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(s(
        "Commands",
        pal.accent().add_modifier(Modifier::BOLD),
    )));
    let user = app.commands.iter().map(|c| {
        (
            c.name.as_str(),
            c.argument_hint.as_deref().unwrap_or(""),
            c.description.as_deref().unwrap_or("your command"),
        )
    });
    for (c, a, d) in low_view::slash::COMMANDS.iter().copied().chain(user) {
        lines.push(Line::from(vec![
            s(
                format!(
                    "  {:<24}",
                    format!("{c} {a}")
                        .trim_end()
                        .chars()
                        .take(24)
                        .collect::<String>()
                ),
                pal.text(),
            ),
            s(d.to_string(), pal.muted()),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(s("any key closes", pal.muted())));
    let area = modal_area(body, lines.len());
    f.render_widget(Clear, area);
    let block = Block::new()
        .borders(Borders::ALL)
        .border_style(pal.accent())
        .title(s(" Help ", pal.accent()))
        .style(pal.base());
    let inner = block.inner(area);
    f.render_widget(block, area);
    f.render_widget(Paragraph::new(lines), inner);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: &[Line<'static>]) -> Vec<String> {
        lines
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect()
    }

    #[test]
    fn a_web_search_is_one_line_and_an_answer_names_its_sources() {
        let pal = Palette::new(low_view::theme::low_dark());
        use low_types::{WebSearch, WebSource};
        let found = WebSearch {
            id: "s1".into(),
            query: "rust 2027 edition release".into(),
            results: Some(
                (0..5)
                    .map(|i| WebSource::new(format!("https://a{i}.org/"), "A"))
                    .collect(),
            ),
            error: None,
            ..Default::default()
        };
        let failed = WebSearch {
            id: "s2".into(),
            query: "rust 2027 gen blocks".into(),
            results: None,
            error: Some("search limit reached".into()),
            ..Default::default()
        };
        let mut out = Vec::new();
        for s in [&found, &failed] {
            trace_tool(&low_view::search::cell(s), false, 100, &pal, None, &mut out);
        }
        assert_eq!(
            text(&out),
            [
                "  │ ⌕ searched the web · rust 2027 edition release · 5 results",
                "  │ ⌕ web search failed · search limit reached",
            ]
        );
        // While the provider runs it: one live line, in the present tense, in both views.
        let running = low_view::search::live_cell(&low_types::HostedCall {
            index: 0,
            phase: low_types::HostedPhase::Running,
            search: WebSearch {
                id: "s3".into(),
                query: "rust 2027 gen".into(),
                ..Default::default()
            },
        });
        let mut out = Vec::new();
        trace_tool(&running, false, 100, &pal, None, &mut out);
        assert_eq!(text(&out), ["  │ ⌕ searching the web · rust 2027 gen…"]);
        assert_eq!(
            text(&own_lines(&running, 100, &pal, false, None)),
            ["  ⌕ searching the web · rust 2027 gen…"]
        );
        let mut answer = Cell::new(CellKind::Assistant, "Rust 2027 is out.");
        answer.sources = vec![
            WebSource::new("https://blog.rust-lang.org/a", "A"),
            WebSource::new("https://www.lwn.net/b", "B"),
            WebSource::new("https://blog.rust-lang.org/c", "C"),
        ];
        let lines = text(&own_lines(&answer, 100, &pal, false, None));
        assert_eq!(
            lines.last().map(String::as_str),
            Some("  Sources · blog.rust-lang.org · lwn.net")
        );
    }

    #[test]
    fn the_usage_report_is_cut_at_the_width_not_wrapped() {
        let body = "Usage, 23 to 29 Nov 2026 · all projects        prices as of 2026-11-29\nModel                     Requests   Read   Written   Cost\nclaude-opus-5-5                289   3.3M       52K   $2.45\nTotal                          412   5.9M      185K   $2.45 · 12 requests have no price";
        let snap = low_types::Snapshot {
            processes: Vec::new(),
            agents_off: None,
            agents: Vec::new(),
            inputs: None,
            profile: None,
            vision: None,
            session: low_types::SessionInfo {
                id: low_types::SessionId("t".into()),
                cwd: "/work/app".into(),
                title: None,
                created: "now".into(),
            },
            items: Vec::new(),
            live: None,
            pending: Vec::new(),
            meter: Default::default(),
            todos: Vec::new(),
            changes: Vec::new(),
            pins: Vec::new(),
            queued: Vec::new(),
            mode: low_types::PermissionMode::Ask,
            model: low_types::ModelRef::new("mock", "m"),
            reasoning: None,
            reasoning_control: None,
            stats: Default::default(),
            server: None,
            busy: false,
            problem: None,
            place: None,
            auto_allowed: None,
            modes: Vec::new(),
            billing: None,
            price: None,
        };
        let mut st = low_view::AppState::new(&snap, false);
        st.apply(&low_types::Event::Report {
            title: USAGE_REPORT.into(),
            body: body.into(),
        });
        let cell = st.cells.last().unwrap().clone();
        let pal = Palette::new(low_view::theme::low_dark());
        let t = text(&cell_lines(&cell, 64, &pal, false, &Place::OWN, None));
        // A blank line, the title, then one line for each of the report's.
        assert_eq!(t.len(), 2 + 4);
        assert_eq!(t[1], "  Usage");
        assert_eq!(
            t[4],
            "  claude-opus-5-5                289   3.3M       52K   $2.45"
        );
        for l in &t {
            assert!(l.width() <= 64, "{l:?}");
        }
        assert!(t[5].ends_with('…'));
        assert_eq!(clip("abc", 3), "abc");
        assert_eq!(clip("abcdef", 4), "abc…");
    }

    #[test]
    fn the_status_bar_says_who_pays() {
        use low_types::{Billing, SessionStats};
        let words = |billing, cost: f64, unpriced: u32| {
            let stats = SessionStats {
                cost_usd: cost,
                unpriced,
                requests: 4,
                ..Default::default()
            };
            low_view::usage::session_cost(&stats, billing, None).status
        };
        assert_eq!(words(Some(Billing::Local), 0.0, 0), None);
        assert_eq!(
            words(Some(Billing::Plan), 0.0, 0).as_deref(),
            Some("ChatGPT plan")
        );
        assert_eq!(
            words(Some(Billing::Metered), 0.042, 3).as_deref(),
            Some("$0.042 +")
        );
        assert_eq!(words(None, 0.042, 0).as_deref(), Some("$0.042"));
    }

    #[test]
    fn wraps_words_and_keeps_prefixes() {
        let lines = wrap(
            vec![Span::raw("the quick brown fox jumps over")],
            12,
            vec![Span::raw("> ")],
            vec![Span::raw("  ")],
        );
        let t = text(&lines);
        assert_eq!(t, vec!["> the quick", "  brown fox", "  jumps over"]);
        for l in &t {
            assert!(l.width() <= 12);
        }
    }

    #[test]
    fn a_sub_agents_approval_says_which_task_asks_and_mcp_names_its_server() {
        use low_types::{
            ApprovalRequest, ContextMeter, Event, ModelRef, PermissionMode, RequestId, SessionId,
            SessionInfo, SessionStats, Snapshot, ToolCall, ToolKind,
        };
        use ratatui::{Terminal, backend::TestBackend};
        let snap = Snapshot {
            processes: Vec::new(),
            agents_off: None,
            agents: Vec::new(),
            inputs: None,
            profile: None,
            vision: None,
            session: SessionInfo {
                id: SessionId("t".into()),
                cwd: "/work/app".into(),
                title: None,
                created: "now".into(),
            },
            items: Vec::new(),
            live: None,
            pending: Vec::new(),
            meter: ContextMeter::default(),
            todos: Vec::new(),
            changes: Vec::new(),
            pins: Vec::new(),
            queued: Vec::new(),
            mode: PermissionMode::Ask,
            model: ModelRef::new("mock", "m"),
            reasoning: None,
            reasoning_control: None,
            stats: SessionStats::default(),
            server: None,
            busy: true,
            problem: None,
            place: None,
            auto_allowed: None,
            modes: Vec::new(),
            billing: None,
            price: None,
        };
        let opts = crate::TuiOptions {
            theme: low_view::theme::low_dark(),
            themes_dir: std::env::temp_dir(),
            prefs: Default::default(),
            prefs_file: std::env::temp_dir().join("low-ui-agents-test.toml"),
            auto_allowed: false,
            gui_available: false,
            intro: false,
        };
        let pal = crate::style::Palette::new(opts.theme.clone());
        let mut app = App::new(&snap, pal, &opts);
        let request = |id: u64, kind, title: &str, agent: Option<&str>| ApprovalRequest {
            id: RequestId(id),
            call: ToolCall {
                id: "t1".into(),
                name: "x".into(),
                input: Default::default(),
            },
            kind,
            title: title.into(),
            label: None,
            preview: (kind == ToolKind::Mcp).then(|| "{\"query\": \"parser\"}".to_string()),
            preview_kind: low_types::PreviewKind::Text,
            risk: Vec::new(),
            suggested_rule: None,
            scopes: Vec::new(),
            rules: Vec::new(),
            why: None,
            agent: agent.map(String::from),
        };
        let screen = |app: &mut App| {
            let mut term = Terminal::new(TestBackend::new(90, 24)).unwrap();
            term.draw(|f| draw(f, app)).unwrap();
            let buf = term.backend().buffer().clone();
            let mut out = String::new();
            for y in 0..buf.area.height {
                for x in 0..buf.area.width {
                    out.push_str(buf[(x, y)].symbol());
                }
                out.push('\n');
            }
            out
        };
        app.state.apply(&Event::ToolStarted {
            call: "t1".into(),
            name: "task".into(),
            title: "task Find the parser".into(),
            label: None,
        });
        app.state.apply(&Event::ApprovalRequested(request(
            1,
            ToolKind::Execute,
            "bash cargo test",
            Some("Find the parser"),
        )));
        let s = screen(&mut app);
        assert!(s.contains("From the sub-agent: Find the parser"), "{s}");
        assert!(s.contains("Allow bash cargo test?"), "{s}");
        app.state.pending.clear();
        app.state.apply(&Event::ApprovalRequested(request(
            2,
            ToolKind::Mcp,
            "mcp github:search_issues",
            None,
        )));
        let s = screen(&mut app);
        assert!(s.contains("MCP tool · github"), "{s}");
        assert!(s.contains("\"query\": \"parser\""), "{s}");
        assert!(!s.contains("From the sub-agent"), "{s}");
    }

    #[test]
    fn tabs_draw_as_four_spaces() {
        let lines = wrap(vec![s("a\tb", Style::new())], 40, vec![], vec![]);
        assert_eq!(text(&lines), vec!["a    b"]);
        assert_eq!(s("\tx", Style::new()).content, "    x");
    }

    #[test]
    fn splits_long_words_and_newlines() {
        let lines = wrap(
            vec![Span::raw("abcdefghijklmnopqrstuvwxyz\nnext")],
            10,
            vec![],
            vec![],
        );
        let t = text(&lines);
        assert_eq!(t[0], "abcdefghij");
        assert_eq!(t.last().unwrap(), "next");
    }
}
