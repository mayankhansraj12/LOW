//! The transcript (ui-spec.md 6.1.3): the virtual list of a session's cells, following new
//! content (7.6).
//!
//! Every cell of the session is in the one scroll range, from the first (5.19: earlier
//! history needs no button). Rows are the cells, with every tool call in a titled step
//! ([`low_view::group::steps`], ui-spec.md 5.20): a step line on the trace rail, folded
//! once done, the live one showing its last trace rows. While a turn runs, only the rows
//! of the cells from the last message of the user's on are made again; the rows before it
//! are kept. A row is laid out before it is drawn ([`Laid`]), so its height is known
//! first. Layouts are cached by the row's key (its cells' versions, what the user opened,
//! the width, the look and the reasoning setting), and kept while used in the last two
//! frames or among the `limits.layout_cache_rows` rows used last (10.2), so scrolling
//! back over rows just read lays nothing out. Each frame lays out the rows from a pivot to
//! one screen above and below the view: from the end while following, else from the top
//! visible row (the anchor), whose place on screen stays put while rows above or below it
//! change height, as rows above are laid out for the first time. Rows not laid out count
//! with an estimate from their text.
//!
//! The scroll offset is egui's (`ScrollArea::show_viewport`). The transcript moves it only
//! to follow the end or to keep the anchor in place, so the wheel, dragging, kinetic
//! scrolling and the scroll bar work as everywhere else, and any other change of the offset
//! is the user's: [`Follow`] decides from it.

use super::{cells, filechip, jump, md, new_session, reasoning, tool};
use crate::ui::a11y::names;
use crate::ui::motion::{self, Motion};
use crate::ui::theme::{self, Look};
use crate::ui::widgets::{Menu, MenuEntry, MenuItem, focus_ring};
use cells::BlockItem;
use egui::{
    Context, EventFilter, Id, Key, Modifiers, Rect, Role, ScrollArea, Sense, Ui, UiBuilder, pos2,
    vec2,
};
use low_core::config::{AppConfig, ToolSteps};
use low_types::Handle;
use low_types::{ItemId, Level, Op, Pending, PermissionMode};
use low_view::group::{self, Step, StepRow, ToolState};
use low_view::motion::{Curve, Settle, Spring, SpringState};
use low_view::{AppState, Cell, CellKind, Tokens};
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

pub use jump::Pill;

/// The settings of Settings › Appearance that change the transcript.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// "Tool steps": grouped (default), each on its own row, or every card open.
    pub tool_steps: ToolSteps,
    /// "Wide transcript": the column is 960 wide instead of 760.
    pub wide: bool,
    /// "Wrap code".
    pub wrap_code: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            tool_steps: ToolSteps::Grouped,
            wide: false,
            wrap_code: false,
        }
    }
}

impl Settings {
    /// The settings in `config.toml`'s `[app]`.
    pub fn of(app: &AppConfig) -> Settings {
        Settings {
            tool_steps: app.tool_steps,
            wide: app.wide_transcript,
            wrap_code: app.wrap_code,
        }
    }
}

/// What the user did in the transcript that the session view carries out.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Put this text in the composer, in place of its draft (a new-session suggestion).
    Compose(String),
    /// The new session's "Choose a folder…" (in a scratch folder): pick one of the
    /// user's folders and start there instead.
    ChooseFolder,
    /// Insert `@path ` at the composer's caret (a file chip's "Mention in the composer").
    Mention(String),
    /// Send an operation to the engine (a suggestion that switches to Plan mode).
    Op(Op),
    /// "Rewind to here" on a user message: the rewind dialog asks first (6.10).
    Rewind(ItemId),
    /// Ctrl+T: show or hide reasoning.
    ToggleThinking,
    /// A file chip: the file's diff in the inspector when the session changed it, else the
    /// file in the system's default application.
    OpenFile(String),
    /// A file chip's "Show in the file manager".
    RevealFile(String),
    /// "Quote in reply": put this quote at the composer's caret.
    Quote(String),
    /// "Fork from here": a new session from this one's log up to and including the item.
    Fork(Option<ItemId>),
    /// "Copy link": `low://session/<id>#6.3` (the session view knows its id).
    CopyLink(Handle),
    /// Something done with file `file` of user cell `cell`'s attachments (7.8).
    File {
        cell: usize,
        outcome: super::files_view::FilesOutcome,
    },
    /// A reference to a file (`#6.f1:p3`) in prose: file `file` of user cell `cell`, at
    /// `page`.
    FileRef {
        cell: usize,
        file: usize,
        page: Option<u32>,
    },
    /// "Show in Agents" on a sub-agent's row or report: the Agents tab on the sub-agent of
    /// this `task` call.
    ShowAgent(String),
    /// "Open log" of a sub-agent: its log file.
    OpenLog(String),
    /// A click, Enter or Space on a sub-agent's line, or "Open transcript" in its menu: its
    /// transcript in the sub-agent sheet (ui-spec.md 6.18), by its `task` call.
    OpenAgent(String),
}

/// The marker in `Blocks::whole` of a message whose cards all show ("Show 3 more files").
const ALL_FILES: usize = usize::MAX - 1;

// ---------------------------------------------------------------------------------------
// Following (7.6)

/// Whether the transcript follows new content, and whether the "Jump to latest" pill shows
/// (ui-spec.md 5.25, 7.6; plan-frontier 4.2; `tests/fixtures/ui/follow.json`).
///
/// Events change following; [`Follow::place`], called after them with the view's geometry,
/// decides the pill: never while a glide the app started runs; otherwise when the end is
/// more than `max(pill_distance, pill_view_frac × view)` below the view, a waiting card is
/// below and not fully in view, or following is paused and more than a view of content has
/// arrived since. Once shown it stays until the end is back within `follow_threshold`, so
/// it cannot flicker at the boundary.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Follow {
    following: bool,
    pill: bool,
    /// Points of content arrived since following paused.
    arrived: f32,
    /// A block arrived since following paused (the pill's dot).
    unseen: bool,
    /// A waiting card is below the view and not fully in it.
    waiting: bool,
    /// A glide the app started runs (to the end after a jump, or following).
    gliding: bool,
}

/// What happens to a transcript that [`Follow`] decides on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FollowEvent {
    /// The user scrolled `by` points (negative: up), leaving the end `from_end` points
    /// below the bottom of the view.
    Scrolled { by: f32, from_end: f32 },
    /// A block was added or grew (an approval or a question included), by `by` points.
    Grew { by: f32 },
    /// A waiting card is below the view and not fully in it (`true`), or not.
    Waiting(bool),
    /// The pill, the "Jump to latest" key (End), or a message sent: following at once, and
    /// a glide to the end starts.
    Jump,
    /// The app's glide (or the follow spring) runs (`true`) or has landed (`false`).
    Glide(bool),
    /// Everything fits in the view: there is nothing to scroll to.
    Fits,
}

impl Default for Follow {
    fn default() -> Self {
        Follow::new()
    }
}

impl Follow {
    /// A session opened afresh starts at its end, following.
    pub fn new() -> Follow {
        Follow {
            following: true,
            pill: false,
            arrived: 0.0,
            unseen: false,
            waiting: false,
            gliding: false,
        }
    }

    /// A view whose end is `from_end` below it: following when that is within the
    /// threshold, the pill as [`Follow::place`] says.
    pub fn at(from_end: f32, view: f32) -> Follow {
        let near = Tokens::get().limits.follow_threshold;
        let mut f = Follow::new();
        f.following = from_end <= near;
        f.place(from_end, view);
        f
    }

    pub fn following(&self) -> bool {
        self.following
    }

    /// New content arrived since the transcript stopped following.
    pub fn unseen(&self) -> bool {
        self.unseen
    }

    /// A glide the app started runs.
    pub fn gliding(&self) -> bool {
        self.gliding
    }

    /// Whether the pill shows (whatever it says).
    pub fn shows_pill(&self) -> bool {
        self.pill
    }

    pub fn apply(&mut self, e: FollowEvent) {
        let near = Tokens::get().limits.follow_threshold;
        match e {
            // Any upward scroll stops following at once (and the glide with it); scrolling
            // back to within the threshold of the end resumes it.
            FollowEvent::Scrolled { by, .. } if by < 0.0 => {
                if self.following {
                    self.arrived = 0.0;
                    self.unseen = false;
                }
                self.following = false;
                self.gliding = false;
            }
            FollowEvent::Scrolled { by, from_end } if by > 0.0 && from_end <= near => {
                self.resume();
            }
            FollowEvent::Scrolled { .. } => {}
            FollowEvent::Grew { by } => {
                if !self.following {
                    self.arrived += by.max(0.0);
                    self.unseen = true;
                }
            }
            FollowEvent::Waiting(w) => self.waiting = w,
            FollowEvent::Jump => {
                self.resume();
                self.gliding = true;
            }
            FollowEvent::Glide(on) => self.gliding = on && self.following,
            FollowEvent::Fits => self.resume(),
        }
    }

    fn resume(&mut self) {
        self.following = true;
        self.arrived = 0.0;
        self.unseen = false;
    }

    /// The pill's rule, after the events of a frame: the end is `from_end` below a view
    /// `view` high.
    pub fn place(&mut self, from_end: f32, view: f32) {
        if self.gliding {
            self.pill = false;
            return;
        }
        let l = &Tokens::get().limits;
        let far = from_end > l.pill_distance.max(l.pill_view_frac * view);
        let a_view_arrived = !self.following && self.arrived > view;
        self.pill =
            (self.pill && from_end > l.follow_threshold) || far || self.waiting || a_view_arrived;
    }

    /// The pill to show, if any: what waits below, else whether new content arrived
    /// (ui-spec.md 5.25).
    pub fn pill(&self, waiting: Option<&Pending>) -> Option<Pill> {
        if !self.pill {
            return None;
        }
        Some(match waiting {
            Some(Pending::Approval(_)) => Pill::Approval,
            Some(Pending::Ask(_)) => Pill::Question,
            None if self.unseen => Pill::NewContent,
            None => Pill::Latest,
        })
    }
}

/// The user's scroll between the offset a frame set (`base`) and the one egui ended it at,
/// both clamped to `[0, max_off]`: an overscroll bounce at either end moves neither, so it
/// is never mistaken for a scroll (follow.json `bounce`).
pub fn scrolled_by(base: f32, now: f32, max_off: f32) -> f32 {
    now.clamp(0.0, max_off) - base.clamp(0.0, max_off)
}

// ---------------------------------------------------------------------------------------
// Rows

/// What a row of the transcript shows.
#[derive(Clone, Debug, PartialEq)]
enum RowKind {
    Cell(usize),
    Step(Step),
}

/// A row of the transcript: a cell, or a step.
#[derive(Clone, Debug, PartialEq)]
struct RowInfo {
    row: RowKind,
    /// Its first cell and the cell after its last.
    first: usize,
    end: usize,
    /// A user message: `turn_gap` above it.
    user: bool,
    /// The turn ends after it: the line with "Copy reply".
    foot: Option<Foot>,
    /// A user message comes after it (a report closes then).
    user_after: bool,
    /// A step whose neighbour above (below) is a step too: the rail joins them.
    rail_above: bool,
    rail_below: bool,
}

/// The end of a finished turn: its reply's cells, and whether it is the latest turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Foot {
    cells: (usize, usize),
    latest: bool,
}

/// A row laid out.
pub(crate) enum Laid {
    User(cells::UserLayout),
    Assistant(md::MdLayout),
    Notice(cells::NoticeLayout),
    Divider(cells::DividerLayout),
    Report(cells::ReportLayout),
    Reasoning(reasoning::ReasoningLayout),
    Tool(tool::ToolLayout),
    Step(StepLayout),
}

/// A step laid out: its line and, when open, its trace rows (cell, top below the row's
/// top, layout).
pub(crate) struct StepLayout {
    open: bool,
    rows: Vec<(usize, f32, Trace)>,
    height: f32,
}

/// A trace row: a tool call or reasoning; in a sub-agent's step, one of its own steps,
/// its line in a batch, or its report card. The cell of a sub-agent's row is its `task`
/// call's.
pub(crate) enum Trace {
    Tool(tool::ToolLayout),
    Reasoning(reasoning::ReasoningLayout),
    /// Step `step` of the sub-agent's steps (`AgentEntry::steps`).
    AgentStep {
        step: usize,
        height: f32,
    },
    /// A sub-agent's line in a batch; `open` when its report shows below it.
    Agent {
        open: bool,
        chevron: bool,
        height: f32,
    },
    /// A sub-agent's report.
    Report(tool::ReportLayout),
}

impl Trace {
    fn height(&self) -> f32 {
        match self {
            Trace::Tool(l) => l.height,
            Trace::Reasoning(l) => l.height,
            Trace::AgentStep { height, .. } | Trace::Agent { height, .. } => *height,
            Trace::Report(l) => l.height,
        }
    }

    fn open(&self) -> bool {
        match self {
            Trace::Tool(l) => l.open.is_open(),
            Trace::Reasoning(l) => l.open,
            Trace::AgentStep { .. } | Trace::Agent { .. } => false,
            Trace::Report(_) => true,
        }
    }
}

impl Laid {
    fn height(&self) -> f32 {
        match self {
            Laid::User(l) => l.height,
            Laid::Assistant(l) => l.height,
            Laid::Notice(l) => l.height,
            Laid::Divider(l) => l.height,
            Laid::Report(l) => l.height,
            Laid::Reasoning(l) => l.height,
            Laid::Tool(l) => l.height,
            Laid::Step(l) => l.height,
        }
    }
}

/// A row's height: measured when it was last laid out, or an estimate before that.
#[derive(Clone, Copy, Debug)]
struct Height {
    h: f32,
}

struct Cached {
    key: u64,
    laid: Laid,
    /// The frame it was last used in, and its place among every use ([`Transcript::uses`]).
    frame: u64,
    used: u64,
}

/// The rows of the cells before the last message of the user's: kept while a turn runs,
/// under the key of the cells they were made from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PrefixKey {
    /// The index of the last message of the user's: the prefix is the cells before it.
    split: usize,
    /// The newest version among those cells: any change to one of them gives a newer one.
    newest: u64,
    pending: Option<u64>,
    steps: ToolSteps,
}

/// The top visible row (by its first cell) and how far into it the view starts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Anchor {
    cell: usize,
    offset: f32,
}

/// Where a key (or [`Transcript::scroll_by`]) moves the view.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Move {
    /// To the end, following.
    End,
    /// By this many points from what is on screen (Page Up and Page Down, a scroll).
    By(f32),
    /// Row `k` with its top this far below the view's (Home, a block, a message).
    Row(usize, f32),
}

/// What a frame did, for tests and measurements.
#[derive(Clone, Debug, Default)]
pub struct FrameStats {
    /// The scroll offset and the view's height, in content coordinates.
    pub offset: f32,
    pub view: f32,
    /// The content's height.
    pub total: f32,
    pub rows: usize,
    /// The rows laid out this frame: (first cell, top, bottom) in content coordinates.
    pub laid_out: Vec<(usize, f32, f32)>,
    /// The rows whose layout was made this frame (not taken from the cache).
    pub fresh: usize,
    /// The rows drawn this frame.
    pub drawn: usize,
}

/// What a copy's "Copied" check stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Copied {
    Reply(usize),
    Code(usize, usize),
    /// A block's handle in the gutter, by its cell.
    Handle(usize),
}

/// A reasoning cell seen streaming: since when, when last, and how long it ran once it
/// ended, when the session was on screen the whole time.
#[derive(Clone, Copy, Debug)]
struct Seen {
    since: f64,
    last: f64,
    secs: Option<f64>,
    away: bool,
}

/// What the user opened and asked for, by cell, while the session is in memory.
#[derive(Default)]
struct Blocks {
    /// Tool cards, reasoning rows and reports opened (true) or closed (false).
    open: HashMap<usize, bool>,
    /// Steps opened or closed, by their row's first cell.
    steps: HashMap<usize, bool>,
    /// User messages (`usize::MAX`) and code blocks (their block index) shown whole.
    whole: HashSet<(usize, usize)>,
    /// Bumped on each change above: part of the row's key.
    rev: HashMap<usize, u32>,
    copied: Option<(Copied, f64)>,
    thinking: HashMap<usize, Seen>,
    /// The word count a streaming reasoning row shows, and when it last changed.
    words: HashMap<usize, (usize, f64)>,
    /// When a tool cell was first seen running.
    started: HashMap<usize, f64>,
    /// The ink edges of streaming replies, by cell.
    edges: HashMap<usize, Edge>,
    /// The block menu open (a right click on an answer or a tool call): its row's first
    /// cell and the cell it is for.
    menu: Option<(usize, usize)>,
    /// The clock sub-agents' times count on, in Unix milliseconds: the app's (the
    /// sidebar's and the Agents tab's), so a still screen keeps its words. `None`: the
    /// wall clock (a view on its own).
    clock_ms: Option<u64>,
}

/// A streaming reply's ink edge (1.7 #6): where the text ends, where the veil's leading
/// edge is on its way there, and when the stream ended.
#[derive(Clone, Copy, Debug)]
struct Edge {
    at: md::InkEdge,
    x: SpringState,
    ended: Option<f64>,
}

impl Blocks {
    fn bump(&mut self, cell: usize) {
        *self.rev.entry(cell).or_default() += 1;
    }

    fn set_open(&mut self, cell: usize, open: bool) {
        self.open.insert(cell, open);
        self.bump(cell);
    }

    fn set_step_open(&mut self, first: usize, open: bool) {
        self.steps.insert(first, open);
        self.bump(first);
    }

    /// Forget what belongs to cells from `len` on (the transcript was rewound).
    fn truncate(&mut self, len: usize) {
        self.open.retain(|k, _| *k < len);
        self.steps.retain(|k, _| *k < len);
        self.whole.retain(|(k, _)| *k < len);
        self.rev.retain(|k, _| *k < len);
        self.thinking.retain(|k, _| *k < len);
        self.words.retain(|k, _| *k < len);
        self.started.retain(|k, _| *k < len);
        self.edges.retain(|k, _| *k < len);
        self.copied = None;
        self.menu = None;
    }
}

/// What laying out a row needs.
struct Cx<'a> {
    ctx: &'a Context,
    look: &'a Look,
    state: &'a AppState,
    settings: Settings,
    /// The column's width.
    width: f32,
    /// The window is compact (ui-spec.md 4.5).
    compact: bool,
    /// The hash of everything above that every row's layout depends on.
    env: u64,
}

/// The transcript of one session, with what it keeps between frames.
pub struct Transcript {
    follow: Follow,
    /// The rows: first those of the prefix (`prefix_len` of them), then the running turn's.
    rows: Vec<RowInfo>,
    rows_key: Option<(u64, Option<u64>, ToolSteps, bool, usize)>,
    prefix_key: Option<PrefixKey>,
    prefix_len: usize,
    /// How many times the prefix's rows were made ([`Self::prefix_builds`]).
    prefix_builds: u64,
    heights: Vec<Option<Height>>,
    cache: HashMap<usize, Cached>,
    /// Layouts taken or made so far: each use's place in the order of use.
    uses: u64,
    /// The rows (by their first cell) laid out this frame, from the cache or afresh.
    laid_now: Vec<usize>,
    blocks: Blocks,
    anchor: Anchor,
    /// The rows were rebuilt: keep the anchor's offset within its row when next laid out.
    refit_anchor: bool,
    /// The offset egui reported last frame.
    egui_offset: Option<f32>,
    /// The scroll area's id, as egui gave it last frame (for its scroll bar's fade).
    scroll_id: Option<egui::Id>,
    /// Cells, the newest version and pending requests, as last seen.
    stamp: (usize, u64, usize),
    /// New content was seen this frame (its growth is measured once laid out).
    grew: bool,
    /// The content's height last frame.
    last_total: f32,
    /// How the offset is moving to the end (1.7 #7, #8).
    glide: Glide,
    /// A jump to the end was asked for: its glide starts this frame.
    jumped: bool,
    /// A fade-through of a long jump started then (egui time).
    fade: Option<f64>,
    generation: u64,
    look: Option<Arc<Look>>,
    look_rev: u64,
    /// The glyph atlas the layouts were made with ([`crate::ui::fonts::atlas_epoch`]).
    atlas: Option<u64>,
    /// The waiting card's measured height, by its key.
    pending_h: Option<(u64, f32)>,
    /// The row with keyboard focus (by its first cell), while the transcript has focus.
    focus: Option<usize>,
    /// The list's node: the transcript's one Tab stop.
    list_id: Option<Id>,
    stats: FrameStats,
    frame: u64,
    /// The previous (false) or next (true) message of the user's was asked for.
    to_user: Option<bool>,
    /// A cell to scroll to on the next frame ([`Self::reveal`]).
    reveal: Option<usize>,
    /// A scroll asked for by [`Self::scroll_by`], made on the next frame.
    scroll: Option<f32>,
    /// The cells there were when the transcript was first drawn: a message sent after
    /// that rises in (1.7 #5).
    seen: Option<usize>,
    /// The approval card drawn last frame, and the one folding into its tool row after
    /// an Allow, with the number of its fold (1.7 #17).
    card: Option<CardSpot>,
    fold: Option<(CardSpot, u32)>,
    folds: u32,
    /// The new-session state's load sequence.
    extras: new_session::Extras,
    /// Low-memory mode: no thumbnails; a message's images are cards.
    low_memory: bool,
    /// A guest: a sub-agent's conversation in the sub-agent sheet (ui-spec.md 6.18), read
    /// only. No gutter handles, no cost on the reply line, no Rewind, Fork, Quote or
    /// reference items, never the new-session state; its list is "Sub-agent conversation".
    guest: bool,
}

/// Where an approval card was drawn: in which pass, for which call, and its place in the
/// list.
#[derive(Clone, Debug)]
struct CardSpot {
    pass: u64,
    call: String,
    y: f32,
    h: f32,
}

impl Default for Transcript {
    fn default() -> Self {
        Transcript::new()
    }
}

/// How the offset reaches the end while following.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Glide {
    None,
    /// New content arrived below: the offset springs to the end on `smooth`.
    Follow(SpringState),
    /// A jump: from `from` to the end over `duration` seconds on `in_out`.
    Jump {
        from: f32,
        start: f64,
        duration: f32,
    },
}

/// A waiting card's height before it is first measured.
const PENDING_ESTIMATE: f32 = 160.0;

impl Transcript {
    pub fn new() -> Transcript {
        Transcript {
            follow: Follow::new(),
            rows: Vec::new(),
            rows_key: None,
            prefix_key: None,
            prefix_len: 0,
            prefix_builds: 0,
            heights: Vec::new(),
            cache: HashMap::new(),
            uses: 0,
            laid_now: Vec::new(),
            blocks: Blocks::default(),
            anchor: Anchor::default(),
            refit_anchor: false,
            egui_offset: None,
            scroll_id: None,
            stamp: (0, 0, 0),
            grew: false,
            last_total: 0.0,
            glide: Glide::None,
            jumped: false,
            fade: None,
            generation: 0,
            look: None,
            look_rev: 0,
            atlas: None,
            pending_h: None,
            focus: None,
            list_id: None,
            stats: FrameStats::default(),
            frame: 0,
            to_user: None,
            reveal: None,
            scroll: None,
            seen: None,
            card: None,
            fold: None,
            folds: 0,
            extras: new_session::Extras::default(),
            low_memory: false,
            guest: false,
        }
    }

    /// A guest transcript: a sub-agent's conversation in the sub-agent sheet, read only
    /// (ui-spec.md 6.18).
    pub fn guest() -> Transcript {
        Transcript {
            guest: true,
            ..Transcript::new()
        }
    }

    /// The clock sub-agents' times count on, in Unix milliseconds (the app's clock, which
    /// the Agents tab reads too).
    pub fn set_clock_ms(&mut self, ms: u64) {
        self.blocks.clock_ms = Some(ms);
    }

    /// Low-memory mode: a message's images are cards, with no thumbnails.
    pub fn set_low_memory(&mut self, on: bool) {
        self.low_memory = on;
    }

    /// What the new-session state shows beyond the project and model: a loading model's
    /// load sequence.
    pub fn set_new_session(&mut self, extras: new_session::Extras) {
        self.extras = extras;
    }

    /// The transcript's one Tab stop, once drawn (F6 moves the focus to it).
    pub fn list_id(&self) -> Option<Id> {
        self.list_id
    }

    /// How many times the rows of the cells before the last message of the user's were
    /// made: once for each change among those cells, never for a streamed update of the
    /// turn after it (tests and measurements).
    pub fn prefix_builds(&self) -> u64 {
        self.prefix_builds
    }

    /// Scroll by `dy` points on the next frame (negative: up), as the user's wheel would:
    /// following stops when it goes up. The self-test's `history` case scrolls with it.
    pub fn scroll_by(&mut self, dy: f32) {
        *self.scroll.get_or_insert(0.0) += dy;
    }

    pub fn follow(&self) -> &Follow {
        &self.follow
    }

    /// An allowed approval card is folding into its tool row (1.7 #17).
    pub fn folding(&self) -> bool {
        self.fold.is_some()
    }

    /// Whether the view is moving to the end by itself (a glide, the follow spring or the
    /// fade-through of a long jump).
    pub fn gliding(&self) -> bool {
        self.glide != Glide::None || self.fade.is_some()
    }

    /// The user sent a message, used the pill, or pressed End: back to the end, following,
    /// with a glide (1.7 #8).
    pub fn jump(&mut self) {
        self.jumped = true;
        self.follow.apply(FollowEvent::Jump);
    }

    /// What the last frame did.
    pub fn stats(&self) -> &FrameStats {
        &self.stats
    }

    /// Draw the transcript in the space left in `ui`. `pending` draws the card that waits
    /// for the user (approval, plan or question) as the last block, when there is one.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        state: &AppState,
        settings: Settings,
        pending: Option<&mut dyn FnMut(&mut Ui)>,
    ) -> Vec<Action> {
        let mut out = Vec::new();
        let ctx = ui.ctx().clone();
        let look = theme::look(ui);
        let t = look.tokens();
        self.frame += 1;
        self.stats = FrameStats::default();
        self.laid_now.clear();
        let now = ui.input(|i| i.time);
        self.sync_look(
            &look,
            ctx.pixels_per_point(),
            crate::ui::fonts::atlas_epoch(&ctx),
        );
        let area = ui.available_rect_before_wrap();
        // The scope's id, not the ui's unique one: that one counts the widgets added before
        // it, so opening the inspector beside the chat area would give the scroll area (and
        // the pill's motion) a new id, with its offset back at the top.
        let id = ui.scope_id().with("transcript");
        let pad = if area.width() < t.layout.column_pad_narrow_below {
            t.layout.column_pad_min
        } else {
            t.layout.column_pad
        };
        let column = if settings.wide {
            t.layout.column_wide
        } else {
            t.layout.column
        };
        let width = column.min(area.width() - 2.0 * pad).max(1.0).floor();
        let compact = ctx.content_rect().width() < t.layout.breakpoint_compact;
        self.observe(state, now);

        // A guest never shows the new-session state: a sub-agent's task is its first cell.
        if self.guest && state.cells.is_empty() {
            self.follow = Follow::new();
            return out;
        }
        if state.cells.is_empty() && state.pending.is_empty() && !problem_block(state) {
            self.follow = Follow::new();
            let project = new_session::project_name(&state.session.cwd);
            let model = new_session::model_line(&state.model, &state.meter);
            let o = new_session::show(ui, area, project, &model, &self.extras, id.with("new"));
            if o.choose_folder {
                out.push(Action::ChooseFolder);
            }
            if let Some(s) = o.suggestion {
                out.push(Action::Compose(s.text().to_string()));
                if s.plans() {
                    out.push(Action::Op(Op::SetMode {
                        mode: PermissionMode::Plan,
                    }));
                }
            }
            return out;
        }

        let mut env = DefaultHasher::new();
        (
            width.to_bits(),
            self.look_rev,
            compact,
            settings.tool_steps as u8,
            settings.wrap_code,
            state.show_thinking,
            self.low_memory,
        )
            .hash(&mut env);
        let cx = Cx {
            ctx: &ctx,
            look: &look,
            state,
            settings,
            width,
            compact,
            env: env.finish(),
        };
        self.sync_rows(state, settings.tool_steps);
        self.detect_content(state);
        self.seen.get_or_insert(state.cells.len());
        let n = self.rows.len();
        let view_h = area.height();
        // The last block: the card that waits for the user, and a problem's error block.
        let has_pending = (!state.pending.is_empty() || problem_block(state)) && pending.is_some();
        let pending_key = pending_key(state, width, self.look_rev);
        let pending_h = match self.pending_h {
            Some((k, h)) if Some(k) == pending_key => h,
            _ => PENDING_ESTIMATE,
        };
        let pending_part = if has_pending {
            look.size.block_gap + pending_h
        } else {
            0.0
        };
        let top_pad = t.space.sp16;

        // Rows not laid out yet count with an estimate.
        for k in 0..n {
            let first = self.rows[k].first;
            if self.heights[first].is_none() {
                let h = self.estimate(k, &cx);
                self.heights[first] = Some(Height { h });
            }
        }
        // End and Mod+Down (Ctrl+End) jump before the layout, so the rows at the end are
        // laid out in this frame and the offset is the true end at once. A transcript under
        // a modal (the chat under the sub-agent sheet) leaves the keys to the modal.
        let behind = ctx
            .memory(|m| m.top_modal_layer())
            .is_some_and(|l| l != ui.layer_id());
        let focused = self.list_id.is_some_and(|l| ctx.memory(|m| m.has_focus(l)));
        if !behind && self.jump_keys(&ctx, focused) {
            self.jump();
            ctx.request_repaint();
        }
        self.lay_view(&cx, &look, view_h, top_pad + pending_part);
        let (mut pos, mut total, mut pending_y) = self.positions(&look, has_pending, pending_h);
        let mut max_off = (total - view_h).max(0.0);
        if std::mem::take(&mut self.grew) {
            self.follow.apply(FollowEvent::Grew {
                by: total - self.last_total,
            });
        }
        self.last_total = total;
        if max_off <= 0.0 && !self.follow.following() {
            self.follow.apply(FollowEvent::Fits);
        }
        let mut target = if self.follow.following() || n == 0 {
            max_off
        } else {
            (pos[self.row_of(self.anchor.cell)] + self.anchor.offset).clamp(0.0, max_off)
        };
        // Keys: moving between blocks, and scrolling.
        let mut want = None;
        if !behind {
            want = self.focus_keys(&ctx, focused, state, &pos, target, view_h, &mut out);
        }
        if want.is_none() {
            let keys = (!behind).then_some(focused);
            want = self.scroll_keys(&ctx, keys, &pos, target, max_off, view_h);
        }
        if let Some(want) = want {
            match self.moved(want, &pos, target, max_off) {
                None => {
                    self.jump();
                    target = max_off;
                }
                Some((anchor, y)) => {
                    self.follow.apply(FollowEvent::Scrolled {
                        by: y - target,
                        from_end: max_off - y,
                    });
                    target = y;
                    self.anchor = anchor;
                    // The rows the move brings into view and near it are laid out in this
                    // frame, however far it went, and the view is placed by its anchor
                    // after that: nothing on screen changes height in the next frame, and
                    // rows above that were estimates move nothing.
                    if !self.follow.following() && n > 0 {
                        self.lay_view(&cx, &look, view_h, top_pad + pending_part);
                        (pos, total, pending_y) = self.positions(&look, has_pending, pending_h);
                        max_off = (total - view_h).max(0.0);
                        let k = self.row_of(self.anchor.cell);
                        target = (pos[k] + self.anchor.offset).clamp(0.0, max_off);
                        self.last_total = total;
                    }
                }
            }
            ctx.request_repaint();
        }
        // Last frame's offset, clamped to this frame's content: egui clamps its own offset
        // so at the end of this frame. Content that got shorter under a view at its end is
        // then not a scroll up.
        let prev = self.egui_offset.map(|o| o.clamp(0.0, max_off));
        // While following, the offset glides to the end instead of jumping to it.
        let clock = Motion::clock(&ctx);
        let target = self.glide(&ctx, prev, target, view_h, clock);
        let set = prev.is_none_or(|o| (target - o).abs() > 0.5);
        let base = match prev {
            Some(o) if !set => o,
            _ => target,
        };

        // The scroll area, and the rows in view.
        let col_left = (area.center().x - width / 2.0).round();
        let mut area_ui = ui.new_child(UiBuilder::new().max_rect(area).id_salt("transcript"));
        // The offset follows the end as the content grows, beyond last frame's bounds: no
        // rubber band may spring it back. Scrolls asked for by focus jump at once, so that
        // what the user reads stays where it is.
        area_ui.spacing_mut().scroll.kinetic.rubber_band = false;
        let mut scroll = ScrollArea::vertical()
            .id_salt(id.with("scroll"))
            .auto_shrink([false, false])
            .content_margin(0.0)
            .animated(false);
        if set {
            scroll = scroll.vertical_scroll_offset(target);
        }
        // The scroll bar comes and goes at once: egui would fade it in over a dozen frames
        // the moment the reply outgrows the view, drawing at 60 a second while it streams
        // (ui-spec.md 10.2). This sets the fade's state ahead of the scroll area.
        if let Some(scroll_id) = self.scroll_id {
            ctx.animate_bool_with_time(scroll_id.with("v"), max_off > 0.0, 0.0);
        }
        let output = scroll.show_viewport(&mut area_ui, |ui, vp| {
            self.paint_rows(
                ui,
                vp,
                &cx,
                PaintPlan {
                    pos: &pos,
                    total,
                    pending_y,
                    col_left,
                    id,
                    focused,
                },
                pending,
                &mut out,
                now,
            )
        });
        self.scroll_id = Some(output.id);
        // A long jump fades through: the view at the end comes in from the background.
        if let Some(t0) = self.fade {
            let secs = f64::from(t.motion.fade_through_ms.max(1)) / 1000.0;
            let veil = 1.0 - ((clock - t0) / secs).clamp(0.0, 1.0) as f32;
            ui.painter()
                .rect_filled(area, 0.0, look.colors().background.gamma_multiply(veil));
        }
        let measured = output.inner;
        if has_pending && let (Some(k), Some(h)) = (pending_key, measured) {
            let old = self.pending_h.map(|p| p.1);
            self.pending_h = Some((k, h));
            if old.is_none_or(|o| (o - h).abs() > 0.5) {
                ctx.request_repaint();
            }
        }
        // What the user did to the offset.
        let now_off = output.state.unclamped_offset().y;
        let clamped = output.state.clamped_offset().y;
        let by = scrolled_by(base, now_off, max_off);
        if by.abs() > 0.5 {
            let from_end = max_off - clamped;
            // A widget that scrolled itself into view (the waiting card does when it takes
            // the focus) is not the user: at the end, the view stays there and follows.
            let user = ctx.input(|i| {
                i.smooth_scroll_delta != egui::Vec2::ZERO
                    || i.raw
                        .events
                        .iter()
                        .any(|e| matches!(e, egui::Event::MouseWheel { .. }))
                    || i.pointer.any_down()
            }) || ctx.dragged_id().is_some()
                || output.state.velocity() != egui::Vec2::ZERO;
            let near = Tokens::get().limits.follow_threshold;
            if user || !self.follow.following() || from_end > near {
                self.follow.apply(FollowEvent::Scrolled { by, from_end });
            }
            ctx.request_repaint();
        }
        if n > 0 {
            self.anchor = anchor_at(&self.rows, &pos, clamped);
        }
        self.egui_offset = Some(now_off);
        self.stats.offset = clamped;
        self.stats.view = view_h;
        self.stats.total = total;
        self.stats.rows = n;
        let mut laid = std::mem::take(&mut self.laid_now);
        laid.sort_unstable();
        laid.dedup();
        self.stats.laid_out = laid
            .iter()
            .map(|&first| {
                let k = self.row_of(first);
                let h = self.heights[first].map_or(0.0, |h| h.h);
                (first, pos[k], pos[k] + h)
            })
            .collect();
        self.laid_now = laid;
        // Layouts kept: those used in the last two frames, and the rows used last.
        let keep = if look.low_memory {
            t.low_memory.layout_cache_rows
        } else {
            t.limits.layout_cache_rows
        };
        self.trim_cache(keep, &ctx, state);
        // The pill: a waiting card below the view and not wholly in it, then the rule.
        let waiting = has_pending
            && !state.pending.is_empty()
            && pending_y.is_some_and(|y| {
                let h = self.pending_h.map_or(pending_h, |p| p.1);
                y + h > clamped + view_h + 0.5
            });
        self.follow.apply(FollowEvent::Waiting(waiting));
        self.follow.place(max_off - clamped, view_h);
        let pill = self
            .follow
            .pill(state.current_pending())
            .or_else(|| previewing_pill(&ctx).then_some(Pill::Latest));
        if jump::show(ui, area, pill, id.with("pill")) {
            self.jump();
            ctx.request_repaint();
        }
        if let Some((_, at)) = self.blocks.copied {
            let left = f64::from(t.motion.copied_ms) / 1000.0 - (now - at);
            if left > 0.0 {
                ctx.request_repaint_after_secs(left as f32);
            } else {
                self.blocks.copied = None;
            }
        }
        out
    }

    /// The look changed, or egui started a new glyph atlas: every layout is out of date
    /// (heights stay as estimates). A kept galley points into the atlas it was laid out
    /// with, so after a new one it would draw pieces of other glyphs.
    fn sync_look(&mut self, look: &Arc<Look>, ppp: f32, atlas: u64) {
        let same = self
            .look
            .as_ref()
            .is_some_and(|l| Arc::ptr_eq(l, look) || **l == **look);
        if !same || self.atlas != Some(atlas) {
            self.look = Some(look.clone());
            self.atlas = Some(atlas);
            self.look_rev += 1;
        }
        let ppp_rev = u64::from(ppp.to_bits());
        if self.look_rev & 0xffff_ffff_0000_0000 != ppp_rev << 32 {
            self.look_rev = (self.look_rev & 0xffff_ffff) | (ppp_rev << 32);
        }
    }

    /// Rebuild the rows when the cells, the first pending request or the setting changed.
    /// The rows of the cells before the last message of the user's (the prefix) are made
    /// again only when one of those cells, the pending request or the setting changed, so
    /// a streamed update regroups the running turn alone.
    fn sync_rows(&mut self, state: &AppState, steps: ToolSteps) {
        let pending = pending_id(state);
        let key = (
            state.generation,
            pending,
            steps,
            state.busy,
            state.cells.len(),
        );
        if self.rows_key == Some(key) {
            return;
        }
        self.rows_key = Some(key);
        // The span of the row that holds the anchor, before the rebuild.
        let anchored = (!self.rows.is_empty()).then(|| {
            let r = &self.rows[self.row_of(self.anchor.cell)];
            (r.first, r.end)
        });
        let cells = &state.cells;
        let split = cells
            .iter()
            .rposition(|c| c.kind == CellKind::User)
            .unwrap_or(0);
        let prefix = PrefixKey {
            split,
            newest: cells[..split].iter().map(|c| c.version).max().unwrap_or(0),
            pending,
            steps,
        };
        if self.prefix_key == Some(prefix) {
            self.rows.truncate(self.prefix_len);
        } else {
            self.prefix_key = Some(prefix);
            self.rows = prefix_rows(state, steps, split);
            self.prefix_len = self.rows.len();
            self.prefix_builds += 1;
        }
        let mut turn = rows_between(state, steps, split, cells.len(), state.busy);
        finish_rows(&mut turn, state, false);
        self.rows.extend(turn);
        self.heights.resize(cells.len(), None);
        // When the row that holds the anchor changed (steps folded into a group, or a
        // group came apart), the anchor names the first cell of the row that holds it now,
        // and its offset is kept within that row when laid out.
        if let Some(old) = anchored.filter(|_| !self.rows.is_empty()) {
            let r = &self.rows[self.row_of(self.anchor.cell)];
            if (r.first, r.end) != old && r.first <= self.anchor.cell {
                self.anchor.cell = r.first;
                self.refit_anchor = true;
            }
        }
    }

    /// New content and rewinds: the first is told to the follow state machine once its
    /// growth is measured, and what belonged to cells that are gone goes.
    fn detect_content(&mut self, state: &AppState) {
        if state.generation == self.generation && self.stamp.0 == state.cells.len() {
            return;
        }
        self.generation = state.generation;
        let newest = state.cells.iter().map(|c| c.version).max().unwrap_or(0);
        let stamp = (state.cells.len(), newest, state.pending.len());
        let (len, version, pending) = self.stamp;
        if stamp.0 < len {
            self.blocks.truncate(stamp.0);
            self.heights.truncate(stamp.0);
            self.cache.retain(|k, _| *k < stamp.0);
            self.anchor.cell = self.anchor.cell.min(stamp.0.saturating_sub(1));
        } else if stamp.0 > len || stamp.1 > version || stamp.2 > pending {
            self.grew = true;
        }
        self.stamp = stamp;
    }

    /// Notice when reasoning starts and ends and when tools start, by the egui clock.
    fn observe(&mut self, state: &AppState, now: f64) {
        let turn = state
            .cells
            .iter()
            .rposition(|c| c.kind == CellKind::User)
            .unwrap_or(0);
        for (i, c) in state.cells.iter().enumerate().skip(turn) {
            match c.kind {
                CellKind::Thinking => {
                    let seen = self.blocks.thinking.entry(i);
                    if c.streaming {
                        let s = seen.or_insert(Seen {
                            since: now,
                            last: now,
                            secs: None,
                            away: false,
                        });
                        // More than a second without a frame: the session was not on
                        // screen, and the duration is not known.
                        s.away |= now - s.last > 1.0;
                        s.last = now;
                    } else if let std::collections::hash_map::Entry::Occupied(mut e) = seen {
                        let s = e.get_mut();
                        if s.secs.is_none() && !s.away && now - s.last <= 1.0 {
                            s.secs = Some(now - s.since);
                        }
                        s.away = true;
                    }
                }
                CellKind::Tool if c.streaming => {
                    self.blocks.started.entry(i).or_insert(now);
                }
                _ => {}
            }
        }
    }

    fn row_of(&self, cell: usize) -> usize {
        self.rows
            .partition_point(|r| r.first <= cell)
            .saturating_sub(1)
            .min(self.rows.len().saturating_sub(1))
    }

    /// The space above row `k` (plan-design-pass 2.2): `turn_gap` before a user message,
    /// `step_gap` between the steps of one run, `block_gap` around the run and elsewhere.
    /// Prose, then a tight cluster of steps, then prose.
    fn gap(&self, k: usize, look: &Look) -> f32 {
        if k == 0 {
            0.0
        } else if self.rows[k].user {
            look.size.turn_gap
        } else if self.rows[k].rail_above {
            look.size.step_gap
        } else {
            look.size.block_gap
        }
    }

    /// Lay out the rows from the pivot to one view beyond the view on both sides: from the
    /// end while following (`below` is what comes after the last row: the bottom pad and
    /// the waiting card), else from the anchor.
    fn lay_view(&mut self, cx: &Cx<'_>, look: &Look, view_h: f32, below: f32) {
        let n = self.rows.len();
        let over = view_h;
        if self.follow.following() {
            let mut covered = below;
            let mut k = n;
            while k > 0 {
                k -= 1;
                covered += self.lay(k, cx) + self.gap(k, look);
                if covered >= view_h + over {
                    break;
                }
            }
        } else if n > 0 {
            let a = self.row_of(self.anchor.cell);
            // After the rows were rebuilt, the anchor stays on its row, whatever the row's
            // height is now: a row that folded keeps at least its last line in view. (The
            // last row's may reach into the waiting card below it.)
            if std::mem::take(&mut self.refit_anchor) && a + 1 < n {
                let h = self.lay(a, cx);
                let keep = (h - look.size.tool_row).max(0.0);
                self.anchor.offset = self.anchor.offset.min(keep);
            }
            let mut y = -self.anchor.offset;
            let mut k = a;
            while k < n && y < view_h + over {
                y += self.lay(k, cx)
                    + if k + 1 < n {
                        self.gap(k + 1, look)
                    } else {
                        0.0
                    };
                k += 1;
            }
            let mut y = -self.anchor.offset;
            let mut k = a;
            while k > 0 && y > -over {
                k -= 1;
                y -= self.lay(k, cx) + self.gap(k + 1, look);
            }
        }
    }

    /// Each row's top, the content's height, and where the waiting card goes.
    fn positions(
        &self,
        look: &Look,
        pending: bool,
        pending_h: f32,
    ) -> (Vec<f32>, f32, Option<f32>) {
        let pad = look.tokens().space.sp16;
        let mut y = pad;
        let mut pos = Vec::with_capacity(self.rows.len());
        for (k, r) in self.rows.iter().enumerate() {
            y += self.gap(k, look);
            pos.push(y);
            y += self.heights[r.first].map_or(0.0, |h| h.h);
        }
        let mut pending_y = None;
        if pending {
            if !self.rows.is_empty() {
                y += look.size.block_gap;
            }
            pending_y = Some(y);
            y += pending_h;
        }
        (pos, y + pad, pending_y)
    }

    /// Row `k`'s key: everything its layout depends on.
    fn key(&self, k: usize, cx: &Cx<'_>) -> u64 {
        let r = &self.rows[k];
        let mut h = DefaultHasher::new();
        cx.env.hash(&mut h);
        (r.first, r.end, r.foot, r.user_after).hash(&mut h);
        for (i, c) in cx.state.cells[r.first..r.end].iter().enumerate() {
            c.version.hash(&mut h);
            self.blocks.rev.get(&(r.first + i)).hash(&mut h);
        }
        // A failure opens once its turn ends in failure, after it was laid out.
        match &r.row {
            RowKind::Cell(i) if cx.state.cells[*i].kind == CellKind::Tool => {
                tool::failure_is_loud(*i, cx.state).hash(&mut h);
            }
            RowKind::Cell(_) => {}
            RowKind::Step(st) => {
                (&st.title, st.state.as_str(), &st.cells).hash(&mut h);
                for &i in &st.cells {
                    cx.state.cells[i].version.hash(&mut h);
                    self.blocks.rev.get(&i).hash(&mut h);
                    if cx.state.cells[i].kind == CellKind::Tool {
                        tool::failure_is_loud(i, cx.state).hash(&mut h);
                    }
                    // A sub-agent's rows come from its node and its steps.
                    if st.task
                        && let Some(e) = entry_of(cx.state, i)
                    {
                        (
                            e.node.status,
                            e.steps.len(),
                            &e.node.error,
                            &e.node.limit.is_some(),
                        )
                            .hash(&mut h);
                    }
                }
            }
        }
        matches!(cx.state.current_pending(), Some(Pending::Approval(_))).hash(&mut h);
        h.finish()
    }

    /// Lay out row `k` (or take its cached layout) and return its height.
    fn lay(&mut self, k: usize, cx: &Cx<'_>) -> f32 {
        let key = self.key(k, cx);
        let first = self.rows[k].first;
        let frame = self.frame;
        self.uses += 1;
        let used = self.uses;
        if self.cache.get(&first).is_none_or(|c| c.frame != frame) {
            self.laid_now.push(first);
        }
        if let Some(c) = self.cache.get_mut(&first)
            && c.key == key
        {
            c.frame = frame;
            c.used = used;
            return self.heights[first].map_or(0.0, |h| h.h);
        }
        let laid = self.make(k, cx);
        self.stats.fresh += 1;
        let foot = if self.rows[k].foot.is_some() {
            cells::FOOT
        } else {
            0.0
        };
        let h = laid.height() + foot;
        self.heights[first] = Some(Height { h });
        self.cache.insert(
            first,
            Cached {
                key,
                laid,
                frame,
                used,
            },
        );
        h
    }

    /// Keep the layouts used in the last two frames and the `keep` used last; the rest go,
    /// and with them the thumbnails of the messages whose rows they were (ui-spec.md 10.2).
    fn trim_cache(&mut self, keep: usize, ctx: &Context, state: &AppState) {
        if self.cache.len() <= keep {
            return;
        }
        // Each use has its own place in the order, so exactly `keep` are at or after this.
        let cut = if keep == 0 {
            u64::MAX
        } else {
            let mut used: Vec<u64> = self.cache.values().map(|c| c.used).collect();
            let at = used.len() - keep;
            *used.select_nth_unstable(at).1
        };
        let frame = self.frame;
        let mut gone = Vec::new();
        self.cache.retain(|first, c| {
            let kept = c.used >= cut || c.frame + 1 >= frame;
            if !kept {
                gone.push(*first);
            }
            kept
        });
        // A message's files are on its own row: its first cell's.
        let thumbs: HashSet<&str> = gone
            .iter()
            .filter_map(|&i| state.cells.get(i))
            .filter(|c| c.kind == CellKind::User)
            .flat_map(|c| c.files.iter().filter_map(|f| f.thumb.as_deref()))
            .collect();
        if !thumbs.is_empty() {
            crate::ui::thumbs::Thumbs::of(ctx)
                .retain(|p| p.to_str().is_none_or(|p| !thumbs.contains(p)));
        }
    }

    fn make(&self, k: usize, cx: &Cx<'_>) -> Laid {
        let r = &self.rows[k];
        let (ctx, look, w) = (cx.ctx, cx.look, cx.width);
        match &r.row {
            RowKind::Step(st) => Laid::Step(self.step_layout(r.first, st, cx)),
            RowKind::Cell(i) => {
                let i = *i;
                let c = &cx.state.cells[i];
                match c.kind {
                    CellKind::User => {
                        let l = cells::user_layout(
                            ctx,
                            look,
                            &c.text,
                            &c.attachments,
                            w,
                            cx.compact,
                            self.blocks.whole.contains(&(i, usize::MAX)),
                            c.images,
                            c.steered,
                        );
                        let group = super::files_view::layout(
                            ctx,
                            look,
                            &c.files,
                            w,
                            look.low_memory || self.low_memory,
                            self.blocks.whole.contains(&(i, ALL_FILES)),
                        );
                        Laid::User(l.with_files(group, c.text.trim().is_empty()))
                    }
                    CellKind::Assistant => {
                        let mut l = md::layout(
                            ctx,
                            look,
                            c.md(),
                            md::MdParams {
                                width: w,
                                streaming: c.streaming,
                                wrap_code: cx.settings.wrap_code,
                            },
                            &|b| self.blocks.whole.contains(&(i, b)),
                        );
                        // The pages it cited: the Sources row under it.
                        if !c.sources.is_empty() {
                            l.height += super::search::sources_height(look);
                        }
                        Laid::Assistant(l)
                    }
                    CellKind::Thinking => Laid::Reasoning(reasoning::layout(
                        ctx,
                        look,
                        &c.text,
                        c.streaming,
                        self.reasoning_open(i, cx.state),
                        w,
                    )),
                    CellKind::Tool => Laid::Tool(self.tool_layout(i, cx, w)),
                    CellKind::Notice(level) => {
                        Laid::Notice(cells::notice_layout(ctx, look, level, &c.text, w))
                    }
                    // A progress note no step titles with: a note row (5.20).
                    CellKind::Note => Laid::Notice(cells::note_layout(ctx, look, &c.text, w)),
                    CellKind::Report => Laid::Report(cells::report_layout(
                        ctx,
                        look,
                        &c.title,
                        &c.text,
                        self.blocks.open.get(&i).copied().unwrap_or(!r.user_after),
                    )),
                    CellKind::Divider => Laid::Divider(cells::divider_layout(ctx, look, &c.text)),
                }
            }
        }
    }

    fn reasoning_open(&self, i: usize, state: &AppState) -> bool {
        self.blocks
            .open
            .get(&i)
            .copied()
            .unwrap_or(state.show_thinking)
    }

    fn tool_open(&self, i: usize, state: &AppState, steps: ToolSteps) -> tool::Open {
        let c = &state.cells[i];
        let st = tool::state_of(c, &state.pending);
        let user = self
            .blocks
            .open
            .get(&i)
            .copied()
            .or(c.expanded.then_some(true));
        let loud = st == group::ToolState::Failed && tool::failure_is_loud(i, state);
        tool::open_of(c, st, user, steps, loud)
    }

    fn tool_layout(&self, i: usize, cx: &Cx<'_>, width: f32) -> tool::ToolLayout {
        let open = self.tool_open(i, cx.state, cx.settings.tool_steps);
        tool::layout(cx.ctx, cx.look, &cx.state.cells[i], open, width)
    }

    /// The trace rows a step shows: all of them once the user opened it, none once they
    /// closed it; else the live step's last rows, every row of a step with a failure that
    /// is the user's to handle, and none for a finished step (ui-spec.md 5.20).
    fn step_shows(&self, first: usize, st: &Step, state: &AppState) -> Vec<usize> {
        match self.blocks.steps.get(&first) {
            Some(true) => st.cells.clone(),
            Some(false) => Vec::new(),
            None if st.state.is_live() => st.live_rows().to_vec(),
            None => {
                let loud = st.cells.iter().any(|&i| {
                    state.cells[i].kind == CellKind::Tool
                        && tool::state_of(&state.cells[i], &state.pending) == ToolState::Failed
                        && tool::failure_is_loud(i, state)
                });
                if loud { st.cells.clone() } else { Vec::new() }
            }
        }
    }

    fn step_layout(&self, first: usize, st: &Step, cx: &Cx<'_>) -> StepLayout {
        if st.task {
            return self.agent_step_layout(first, st, cx);
        }
        let look = cx.look;
        let w = cx.width - tool::STEP_INDENT;
        let shows = self.step_shows(first, st, cx.state);
        let mut y = look.size.tool_row;
        let mut rows: Vec<(usize, f32, Trace)> = Vec::new();
        for i in shows {
            let c = &cx.state.cells[i];
            let trace = match c.kind {
                CellKind::Tool => Trace::Tool(self.tool_layout(i, cx, w)),
                CellKind::Thinking => Trace::Reasoning(reasoning::layout(
                    cx.ctx,
                    look,
                    &c.text,
                    c.streaming,
                    self.reasoning_open(i, cx.state),
                    w,
                )),
                _ => continue,
            };
            if let Some((_, _, above)) = rows.last() {
                y += tool::trace_gap(above.open(), trace.open());
            }
            let h = trace.height();
            rows.push((i, y, trace));
            y += h;
        }
        StepLayout {
            open: !rows.is_empty(),
            rows,
            height: y,
        }
    }

    /// Whether a sub-agent step shows what is under its line: as the user left it, else
    /// while one of its sub-agents runs (4.4).
    fn agent_open(&self, first: usize, st: &Step, state: &AppState) -> bool {
        match self.blocks.steps.get(&first) {
            Some(open) => *open,
            None => task_calls(st, state)
                .iter()
                .any(|&i| state.cells[i].streaming),
        }
    }

    /// A sub-agent step laid out (4.4). One sub-agent: while it runs, its newest steps
    /// (`limits.trace_live_rows`, all once the user opened it; its `task` row while the
    /// engine told of none); once it ended, its report card. Several: a line each, which
    /// opens to its report once it ended. The reasoning before the calls shows only when
    /// the user opened the step.
    fn agent_step_layout(&self, first: usize, st: &Step, cx: &Cx<'_>) -> StepLayout {
        let look = cx.look;
        let state = cx.state;
        let w = cx.width - tool::STEP_INDENT;
        let row = look.size.tool_row;
        let mut y = row;
        let mut rows: Vec<(usize, f32, Trace)> = Vec::new();
        let mut push = |rows: &mut Vec<(usize, f32, Trace)>, i: usize, trace: Trace| {
            if let Some((_, _, above)) = rows.last() {
                y += tool::trace_gap(above.open(), trace.open());
            }
            let h = trace.height();
            rows.push((i, y, trace));
            y += h;
        };
        if self.agent_open(first, st, state) {
            let user = self.blocks.steps.get(&first) == Some(&true);
            if user {
                for &i in &st.cells {
                    let c = &state.cells[i];
                    if c.kind == CellKind::Thinking {
                        let open = self.reasoning_open(i, state);
                        let l = reasoning::layout(cx.ctx, look, &c.text, c.streaming, open, w);
                        push(&mut rows, i, Trace::Reasoning(l));
                    }
                }
            }
            match task_calls(st, state).as_slice() {
                [one] => {
                    let i = *one;
                    if state.cells[i].streaming {
                        match entry_of(state, i).filter(|e| !e.steps.is_empty()) {
                            Some(e) => {
                                let n = e.steps.len();
                                let live = Tokens::get().limits.trace_live_rows;
                                let from = if user { 0 } else { n.saturating_sub(live) };
                                for step in from..n {
                                    let height = row;
                                    push(&mut rows, i, Trace::AgentStep { step, height });
                                }
                            }
                            None => push(&mut rows, i, Trace::Tool(self.tool_layout(i, cx, w))),
                        }
                    } else {
                        let text = report_text(state, i, &self.blocks);
                        let l = tool::report_layout(cx.ctx, look, &text, w);
                        push(&mut rows, i, Trace::Report(l));
                    }
                }
                many => {
                    for &i in many {
                        let ended = !state.cells[i].streaming;
                        let open = ended && self.blocks.open.get(&i) == Some(&true);
                        let line = Trace::Agent {
                            open,
                            chevron: ended,
                            height: row,
                        };
                        push(&mut rows, i, line);
                        if open {
                            let text = report_text(state, i, &self.blocks);
                            let l = tool::report_layout(cx.ctx, look, &text, w);
                            push(&mut rows, i, Trace::Report(l));
                        }
                    }
                }
            }
        }
        StepLayout {
            open: !rows.is_empty(),
            rows,
            height: y,
        }
    }

    /// A row's height from its text, before it is laid out.
    fn estimate(&self, k: usize, cx: &Cx<'_>) -> f32 {
        let r = &self.rows[k];
        let look = cx.look;
        let w = cx.width;
        let lines = |text: &str, width: f32, char_w: f32| -> f32 {
            let per = (width / char_w).max(1.0);
            text.split('\n')
                .map(|l| (l.len() as f32 / per).ceil().max(1.0))
                .sum::<f32>()
        };
        let foot = if r.foot.is_some() { cells::FOOT } else { 0.0 };
        let body = look.size.body_line;
        let h = match &r.row {
            RowKind::Step(st) if st.state.is_live() => {
                look.size.tool_row * (1 + st.live_rows().len()) as f32
            }
            RowKind::Step(_) => look.size.tool_row,
            RowKind::Cell(i) => {
                let c = &cx.state.cells[*i];
                match c.kind {
                    CellKind::User => lines(&c.text, w * 0.85 - 28.0, 7.0).min(12.0) * body + 18.0,
                    CellKind::Assistant => lines(&c.text, w, 7.0) * body,
                    CellKind::Thinking | CellKind::Tool => look.size.tool_row,
                    CellKind::Notice(Level::Error) => lines(&c.text, w - 48.0, 6.5) * 18.0 + 52.0,
                    CellKind::Notice(_) | CellKind::Note => lines(&c.text, w, 6.5) * 16.0,
                    CellKind::Report => 34.0 + lines(&c.text, f32::INFINITY, 7.0) * 18.0 + 22.0,
                    CellKind::Divider => 14.0,
                }
            }
        };
        h + foot
    }

    // -----------------------------------------------------------------------------------
    // Keys

    /// "Open or close the last tool" (`tool.toggle_last`, Ctrl+O): the session view takes
    /// the key through the keyboard map.
    pub fn toggle_last_tool(&mut self, state: &AppState) {
        let Some(i) = state.cells.iter().rposition(|c| c.kind == CellKind::Tool) else {
            return;
        };
        let open = self.tool_open(i, state, ToolSteps::Grouped).is_open();
        self.blocks.set_open(i, !open);
        // A call in a step shows when its step is open.
        if let Some(r) = self
            .rows
            .iter()
            .find(|r| matches!(&r.row, RowKind::Step(st) if st.cells.contains(&i)))
        {
            let first = r.first;
            self.blocks.set_step_open(first, true);
        }
    }

    /// Scroll to the previous (`next` false) or next message of the user's
    /// (`transcript.prev_user`, `transcript.next_user`: Alt+Up, Alt+Down), on the next frame.
    pub fn to_user_message(&mut self, next: bool) {
        self.to_user = Some(next);
    }

    /// Scroll to cell `cell` on the next frame, its row at the top of the view: a Plan
    /// row's "where its step ran" (`InspectorAction::Reveal`). A step that holds the cell
    /// opens. Following stops.
    pub fn reveal(&mut self, cell: usize) {
        self.reveal = Some(cell);
    }

    /// With the transcript focused (one Tab stop): Up and Down move between blocks, which
    /// scroll into view; Enter or Space runs the focused block's main action (ui-spec.md
    /// 6.1.3). Returns the offset that shows the focused block, when it has to move.
    #[expect(clippy::too_many_arguments)]
    fn focus_keys(
        &mut self,
        ctx: &Context,
        focused: bool,
        state: &AppState,
        pos: &[f32],
        offset: f32,
        view_h: f32,
        out: &mut Vec<Action>,
    ) -> Option<Move> {
        let list = self.list_id?;
        if !focused {
            self.focus = None;
            return None;
        }
        ctx.memory_mut(|m| {
            m.set_focus_lock_filter(
                list,
                EventFilter {
                    vertical_arrows: true,
                    ..Default::default()
                },
            )
        });
        let n = self.rows.len();
        if n == 0 {
            return None;
        }
        let (up, down, enter) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::Enter)
                    || i.consume_key(Modifiers::NONE, Key::Space),
            )
        });
        let cur = self.focus.map(|c| self.row_of(c));
        let k = match (cur, up, down) {
            // The first arrow starts at the top visible block.
            (None, true, _) | (None, _, true) => self.row_of(self.anchor.cell),
            (Some(k), true, _) => k.saturating_sub(1),
            (Some(k), _, true) => (k + 1).min(n - 1),
            (Some(k), _, _) => k,
            (None, _, _) => return None,
        };
        self.focus = Some(self.rows[k].first);
        if enter {
            out.extend(self.main_action(k, state));
            ctx.request_repaint();
        }
        if !(up || down) {
            return None;
        }
        let top = pos[k];
        let h = self.heights[self.rows[k].first].map_or(0.0, |h| h.h);
        if top < offset {
            Some(Move::Row(k, look_gap()))
        } else if top + h > offset + view_h {
            // Its bottom in view, or its top when it is taller than the view.
            Some(Move::Row(k, (view_h - h - look_gap()).max(look_gap())))
        } else {
            None
        }
    }

    /// Enter or Space on a block: open or close a tool, group, reasoning row or report. A
    /// sub-agent's own step ("Sub-agent · task") opens its transcript instead (6.18).
    fn main_action(&mut self, k: usize, state: &AppState) -> Option<Action> {
        let r = &self.rows[k];
        let first = r.first;
        let user_after = r.user_after;
        match r.row.clone() {
            RowKind::Step(st) => {
                if let Some(call) = self.sub_agent_line(&st, state) {
                    return Some(Action::OpenAgent(call));
                }
                let open = if st.task {
                    self.agent_open(first, &st, state)
                } else {
                    !self.step_shows(first, &st, state).is_empty()
                };
                self.blocks.set_step_open(first, !open);
            }
            RowKind::Cell(i) => match state.cells[i].kind {
                CellKind::Tool => {
                    let open = self.tool_open(i, state, ToolSteps::Grouped).is_open();
                    self.blocks.set_open(i, !open);
                }
                CellKind::Thinking => {
                    let open = self.reasoning_open(i, state);
                    self.blocks.set_open(i, !open);
                }
                CellKind::Report => {
                    let open = self.blocks.open.get(&i).copied().unwrap_or(!user_after);
                    self.blocks.set_open(i, !open);
                }
                _ => {}
            },
        }
        None
    }

    /// The `task` call whose line a step's line is: the one sub-agent of a "Sub-agent ·
    /// task" step, when the engine told of it (its transcript can be watched). `None` for a
    /// batch, any other step, and in a guest (it opens no sheet).
    fn sub_agent_line(&self, st: &Step, state: &AppState) -> Option<String> {
        if !st.task || self.guest {
            return None;
        }
        match task_calls(st, state).as_slice() {
            [one] => entry_of(state, *one).map(|e| e.node.call.clone()),
            _ => None,
        }
    }

    /// The offset to set this frame on the way to `target` (the end, while following):
    /// after a jump, a glide of at most `page_ms` on `in_out`, or a 120 ms fade-through
    /// when the end is more than three views away (1.7 #8); while new content arrives, a
    /// spring on `smooth` of at most `follow_max_speed` and never more than a view behind
    /// (1.7 #7). At once when not following, on the first frame, in the reduced tier, or
    /// when the content got shorter. The follow state hears whether a glide runs.
    fn glide(
        &mut self,
        ctx: &Context,
        prev: Option<f32>,
        target: f32,
        view_h: f32,
        now: f64,
    ) -> f32 {
        let m = &Tokens::get().motion;
        let jumped = std::mem::take(&mut self.jumped);
        if self
            .fade
            .is_some_and(|t| now - t >= f64::from(m.fade_through_ms) / 1000.0)
        {
            self.fade = None;
        }
        let y = match prev {
            // A long jump fades through: under the veil the view is at the end at once.
            // (With every cell in the scroll range the end can be a long way down.)
            Some(from)
                if jumped
                    && self.follow.following()
                    && motion::tier(ctx).transitions()
                    && (target - from).abs() > m.jump_views as f32 * view_h =>
            {
                self.fade = Some(now);
                self.glide = Glide::None;
                target
            }
            Some(from) if self.follow.following() && motion::tier(ctx).transitions() => {
                if jumped {
                    let d = (target - from).abs();
                    if d > 0.5 {
                        let secs = (d / m.follow_max_speed)
                            .clamp(m.fast_ms as f32 / 1000.0, m.page_ms as f32 / 1000.0);
                        self.glide = Glide::Jump {
                            from,
                            start: now,
                            duration: secs,
                        };
                    }
                }
                self.glide_step(ctx, from, target, view_h, now)
            }
            _ => {
                self.glide = Glide::None;
                target
            }
        };
        if self.gliding() {
            Motion::transition(ctx);
        }
        self.follow.apply(FollowEvent::Glide(self.gliding()));
        y
    }

    fn glide_step(&mut self, ctx: &Context, from: f32, target: f32, view_h: f32, now: f64) -> f32 {
        match self.glide {
            Glide::Jump {
                from: start_y,
                start,
                duration,
            } => {
                let t = ((now - start) as f32 / duration.max(1e-3)).clamp(0.0, 1.0);
                if t >= 1.0 {
                    self.glide = Glide::None;
                    target
                } else {
                    start_y + (target - start_y) * Curve::in_out().at(t)
                }
            }
            Glide::Follow(_) | Glide::None => {
                if target - from <= 0.5 {
                    // At the end, or the content got shorter: there at once.
                    self.glide = Glide::None;
                    return target;
                }
                let mut s = match self.glide {
                    Glide::Follow(s) => s,
                    _ => SpringState::at(from),
                };
                // Never more than a view behind the end.
                s.x = s.x.max(target - view_h);
                let dt = Motion::dt(ctx);
                let before = s.x;
                let arrived = motion::step(&mut s, Spring::smooth(), target, dt, Settle::POINTS);
                let max_speed = Tokens::get().motion.follow_max_speed;
                let cap = before + max_speed * dt;
                if s.x > cap {
                    s.x = cap;
                    s.v = s.v.min(max_speed);
                }
                if arrived && s.x >= target - 0.5 {
                    self.glide = Glide::None;
                    target
                } else {
                    self.glide = Glide::Follow(s);
                    s.x
                }
            }
        }
    }

    /// "Jump to latest" from the keys: End with focus in the transcript (or nowhere), and
    /// Mod+Down (Ctrl+End) from anywhere but a text field.
    fn jump_keys(&mut self, ctx: &Context, focused: bool) -> bool {
        if ctx.text_edit_focused() {
            return false;
        }
        let free = focused || ctx.memory(|m| m.focused()).is_none();
        let mac = ctx.os() == egui::os::OperatingSystem::Mac;
        ctx.input_mut(|i| {
            let latest = if mac {
                i.consume_key(Modifiers::COMMAND, Key::ArrowDown)
            } else {
                i.consume_key(Modifiers::CTRL, Key::End)
            };
            latest || (free && i.consume_key(Modifiers::NONE, Key::End))
        })
    }

    /// Page Up, Page Down and Home with focus in the transcript (or nowhere); the previous
    /// and next message of the user's when [`Self::to_user_message`] asked. `Some(None)`:
    /// jump to the end (Page Down at the end). End and Mod+Down are [`Self::jump_keys`].
    /// `focused`: whether the list has focus; `None` when a modal above takes the keys.
    fn scroll_keys(
        &mut self,
        ctx: &Context,
        focused: Option<bool>,
        pos: &[f32],
        offset: f32,
        max_off: f32,
        view_h: f32,
    ) -> Option<Move> {
        // A scroll asked for by the self-test, as the wheel would make it.
        if let Some(dy) = self.scroll.take() {
            return Some(Move::By(dy));
        }
        let free = focused.is_some_and(|f| f || ctx.memory(|m| m.focused()).is_none());
        let page = (view_h - 2.0 * look_gap() - 24.0).max(view_h * 0.5);
        ctx.input_mut(|i| {
            if free {
                if i.consume_key(Modifiers::NONE, Key::Home) {
                    return Some(Move::Row(0, pos.first().copied().unwrap_or(0.0)));
                }
                if i.consume_key(Modifiers::NONE, Key::PageUp) {
                    return Some(Move::By(-page));
                }
                if i.consume_key(Modifiers::NONE, Key::PageDown) {
                    return Some(if offset + page >= max_off {
                        Move::End
                    } else {
                        Move::By(page)
                    });
                }
            }
            None
        })
        .or_else(|| self.revealed())
        .or_else(|| {
            // The previous or next message of the user's, asked for by its key.
            let next = self.to_user.take()?;
            let mut users = (0..self.rows.len()).filter(|&k| self.rows[k].user);
            let at = |k: usize| pos[k] - look_gap();
            if next {
                Some(match users.find(|&k| at(k) > offset + 1.0) {
                    Some(k) if at(k) < max_off => Move::Row(k, look_gap()),
                    _ => Move::End,
                })
            } else {
                users
                    .rev()
                    .find(|&k| at(k) < offset - 1.0)
                    .map(|k| Move::Row(k, look_gap()))
            }
        })
    }

    /// The move that shows the cell [`Self::reveal`] asked for: its row at the top.
    fn revealed(&mut self) -> Option<Move> {
        let cell = self.reveal.take()?;
        if self.rows.is_empty() {
            return None;
        }
        let k = self.row_of(cell);
        let first = self.rows[k].first;
        if let RowKind::Step(st) = &self.rows[k].row
            && st.cells.contains(&cell)
        {
            // A sub-agent of a batch that ended shows its report.
            if st.task && st.agents > 1 && !st.state.is_live() {
                self.blocks.set_open(cell, true);
            }
            self.blocks.set_step_open(first, true);
        }
        Some(Move::Row(k, look_gap()))
    }

    /// The anchor and offset a move puts the view at, by the rows as they are now; `None`:
    /// to the end. A move by some points keeps to the row on screen now, so the rows it
    /// brings near, laid out once it is made, move nothing that was read.
    fn moved(&self, m: Move, pos: &[f32], target: f32, max_off: f32) -> Option<(Anchor, f32)> {
        match m {
            Move::End => None,
            Move::By(dy) => {
                let y = (target + dy).clamp(0.0, max_off);
                let on = anchor_at(&self.rows, pos, target);
                let anchor = Anchor {
                    cell: on.cell,
                    offset: on.offset + (y - target),
                };
                Some((anchor, y))
            }
            Move::Row(k, at) => {
                let (Some(&top), Some(r)) = (pos.get(k), self.rows.get(k)) else {
                    return Some((Anchor::default(), 0.0));
                };
                let y = (top - at).clamp(0.0, max_off);
                let anchor = Anchor {
                    cell: r.first,
                    offset: y - top,
                };
                Some((anchor, y))
            }
        }
    }

    // -----------------------------------------------------------------------------------
    // Painting

    #[expect(clippy::too_many_arguments)]
    fn paint_rows(
        &mut self,
        ui: &mut Ui,
        vp: Rect,
        cx: &Cx<'_>,
        plan: PaintPlan<'_>,
        pending: Option<&mut dyn FnMut(&mut Ui)>,
        out: &mut Vec<Action>,
        now: f64,
    ) -> Option<f32> {
        let top = ui.max_rect().top();
        let left = ui.max_rect().left();
        ui.set_min_height(plan.total);
        let content = Rect::from_min_size(pos2(left, top), vec2(ui.max_rect().width(), plan.total));
        // The list is the transcript's one Tab stop.
        let mut list = ui.new_child(
            UiBuilder::new()
                .max_rect(content)
                .id_salt("list")
                .sense(Sense::focusable_noninteractive())
                .accessibility_role(Role::List)
                .accessibility_label(if self.guest {
                    names::SUB_AGENT_CONVERSATION
                } else {
                    names::CONVERSATION
                }),
        );
        self.list_id = Some(list.unique_id());
        let n = self.rows.len();
        let lo = vp.top();
        let hi = vp.bottom();
        let first = plan.pos.partition_point(|y| *y < lo).saturating_sub(1);
        let mut relaid = false;
        let mut k = first;
        while k < n && plan.pos[k] <= hi {
            let f = self.rows[k].first;
            let fresh = self.cache.get(&f).is_some_and(|c| c.frame == self.frame);
            if !fresh {
                let before = self.heights[f].map(|h| h.h);
                let h = self.lay(k, cx);
                relaid |= before.is_none_or(|b| (b - h).abs() > 0.5);
            }
            let h = self.heights[f].map_or(0.0, |h| h.h);
            if plan.pos[k] + h >= lo {
                let rect =
                    Rect::from_min_size(pos2(plan.col_left, top + plan.pos[k]), vec2(cx.width, h));
                self.paint_row(&mut list, k, rect, cx, plan.id, plan.focused, out, now);
                self.stats.drawn += 1;
            }
            k += 1;
        }
        if relaid {
            ui.ctx().request_repaint();
        }
        // The card that waits for the user: always drawn, so its keys work wherever the
        // view is, and measured.
        let mut measured = None;
        let mut drawn = None;
        if let (Some(y), Some(draw)) = (plan.pending_y, pending) {
            // A card that comes in rises 12 and fades in over `base_ms` (1.7 #17).
            let m = &cx.look.tokens().motion;
            let k = match pending_id(cx.state) {
                Some(p) => Motion::tween_from(
                    ui.ctx(),
                    plan.id.with(("low-card-rise", p)),
                    Some(0.0),
                    1.0,
                    m.base_ms,
                    Curve::enter(),
                ),
                None => 1.0,
            };
            let rect = Rect::from_min_size(
                pos2(plan.col_left, top + y + (1.0 - k) * m.rise),
                vec2(cx.width, f32::INFINITY),
            );
            let mut card = list.new_child(UiBuilder::new().max_rect(rect).id_salt("pending"));
            if k < 1.0 {
                card.multiply_opacity(k);
            }
            draw(&mut card);
            let h = card.min_rect().height().max(0.0);
            measured = Some(h);
            drawn = cx.state.current_pending().and_then(|p| match p {
                Pending::Approval(a) => Some(CardSpot {
                    pass: ui.ctx().cumulative_pass_nr(),
                    call: a.call.id.clone(),
                    y,
                    h,
                }),
                Pending::Ask(_) => None,
            });
        }
        self.fold_card(&list, drawn, cx, &plan, top);
        measured
    }

    /// An approval card that leaves because it was allowed folds into its tool row
    /// (1.7 #17): its surface shrinks up towards the row and fades over `base_ms`, while
    /// the row's glyph pops as it starts running (#10). Painted only: nothing of the card
    /// is left to press or to read. None in the reduced tier, nor when another card waits.
    fn fold_card(
        &mut self,
        list: &Ui,
        drawn: Option<CardSpot>,
        cx: &Cx<'_>,
        plan: &PaintPlan<'_>,
        top: f32,
    ) {
        let ctx = list.ctx();
        // Only a card that was on screen just now folds, not one answered elsewhere while
        // this view was away.
        let pass = ctx.cumulative_pass_nr();
        if let Some(last) = self.card.take()
            && last.pass + 2 >= pass
            && drawn.is_none()
            && cx.state.pending.is_empty()
            && cx.look.transitions()
            && allowed(cx.state, &last.call)
        {
            self.folds = self.folds.wrapping_add(1);
            self.fold = Some((last, self.folds));
        }
        if drawn.is_some() {
            self.fold = None;
        }
        self.card = drawn;
        let Some((spot, n)) = &self.fold else {
            return;
        };
        let t = cx.look.tokens();
        let k = Motion::tween_from(
            ctx,
            plan.id.with(("low-card-fold", *n)),
            Some(0.0),
            1.0,
            t.motion.base_ms,
            Curve::in_out(),
        );
        if k >= 1.0 {
            self.fold = None;
            return;
        }
        let c = cx.look.colors();
        let lift = cx.look.size.block_gap * k;
        let rect = Rect::from_min_size(
            pos2(plan.col_left, top + spot.y - lift),
            vec2(cx.width, (spot.h * (1.0 - k)).max(1.0)),
        );
        let fade = 1.0 - k;
        list.painter().rect(
            rect,
            theme::corner(t.radius.lg),
            c.surface.gamma_multiply(fade),
            egui::Stroke::new(t.stroke.hairline, c.border_strong.gamma_multiply(fade)),
            egui::StrokeKind::Inside,
        );
    }

    #[expect(clippy::too_many_arguments)]
    fn paint_row(
        &mut self,
        list: &mut Ui,
        k: usize,
        rect: Rect,
        cx: &Cx<'_>,
        id: Id,
        focused: bool,
        out: &mut Vec<Action>,
        now: f64,
    ) {
        let r = self.rows[k].clone();
        let state = cx.state;
        let look = cx.look;
        let rid = id.with(("row", r.first));
        let gap_above = self.gap(k, look);
        let (role, name, value) = match &r.row {
            RowKind::Cell(i) => match state.cells[*i].kind {
                CellKind::User => (
                    Role::ListItem,
                    Some(names::YOU),
                    Some(state.cells[*i].text.clone()),
                ),
                CellKind::Assistant => (
                    Role::ListItem,
                    Some(names::LOW),
                    Some(state.cells[*i].text.clone()),
                ),
                _ => (Role::GenericContainer, None, None),
            },
            RowKind::Step(_) => (Role::GenericContainer, None, None),
        };
        // A message sent while the session is on screen rises 12 from the composer and
        // fades in over `base_ms` (1.7 #5).
        let mut rise = 1.0;
        if r.user && self.seen.is_some_and(|n| r.first >= n) {
            let m = &look.tokens().motion;
            rise = Motion::tween_from(
                list.ctx(),
                rid.with("low-rise"),
                Some(0.0),
                1.0,
                m.base_ms,
                Curve::enter(),
            );
        }
        let rect = rect.translate(vec2(0.0, (1.0 - rise) * look.tokens().motion.rise));
        let mut b = UiBuilder::new()
            .max_rect(rect)
            .id_salt(("row", r.first))
            .accessibility_role(role);
        if let Some(name) = name {
            b = b.accessibility_label(name);
        }
        let mut ui = list.new_child(b);
        if rise < 1.0 {
            ui.multiply_opacity(rise);
        }
        if let Some(v) = value {
            ui.ctx()
                .accesskit_node_builder(ui.unique_id(), |n| n.set_value(v));
        }
        let foot_h = if r.foot.is_some() { cells::FOOT } else { 0.0 };
        let body = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - foot_h));
        let hovered = ui.rect_contains_pointer(rect.expand2(vec2(48.0, 0.0)));
        let is_focus = focused && self.focus == Some(r.first);
        let low_memory = self.low_memory;
        let guest = self.guest;
        // The one sub-agent of a "Sub-agent · task" step: its line opens its transcript.
        let line_call = match &r.row {
            RowKind::Step(st) => self.sub_agent_line(st, state),
            RowKind::Cell(_) => None,
        };
        let Transcript {
            cache,
            blocks,
            reveal: reveal_to,
            ..
        } = self;
        let Some(cached) = cache.get(&r.first) else {
            return;
        };
        let copied = blocks.copied.map(|c| c.0);
        let mut self_reveal: Option<usize> = None;
        // The handles in the gutter, each level with its block's first line: (cell, y).
        let mut handles: Vec<(usize, f32)> = Vec::new();
        let first_line = look.size.body_line / 2.0;
        match (&cached.laid, &r.row) {
            (Laid::User(l), RowKind::Cell(i)) => {
                let i = *i;
                let cell = &state.cells[i];
                if (hovered || is_focus) && !l.no_bubble {
                    handles.push((i, body.top() + l.text_at().y + first_line));
                }
                if !l.files.pieces.is_empty() {
                    let mut fouts = Vec::new();
                    super::files_view::paint(
                        &mut ui,
                        body.min,
                        body.width(),
                        &l.files,
                        &cell.files,
                        rid,
                        look.low_memory || low_memory,
                        &mut fouts,
                    );
                    for o in fouts {
                        if o == super::files_view::FilesOutcome::ShowAll {
                            blocks.whole.insert((i, ALL_FILES));
                            blocks.bump(i);
                        } else {
                            out.push(Action::File {
                                cell: i,
                                outcome: o,
                            });
                        }
                    }
                }
                let mut outs = Vec::new();
                // A guest's message has Copy alone: no Rewind, Fork, Quote or reference.
                cells::user_paint(
                    &mut ui,
                    body,
                    l,
                    rid,
                    hovered || is_focus,
                    cell.item.is_some() && !guest,
                    cell.handle.is_some() && !guest,
                    &mut outs,
                );
                for o in outs {
                    match o {
                        cells::UserOutcome::Copy => ui.ctx().copy_text(cell.text.clone()),
                        cells::UserOutcome::Block(b) => block_action(&ui, cell, b, out),
                        cells::UserOutcome::Rewind => {
                            if let Some(item) = cell.item {
                                out.push(Action::Rewind(item));
                            }
                        }
                        cells::UserOutcome::ShowAll => {
                            blocks.whole.insert((i, usize::MAX));
                            blocks.bump(i);
                        }
                        cells::UserOutcome::Chip(a, path) => chip_action(&ui, a, path, out),
                    }
                }
            }
            (Laid::Assistant(l), RowKind::Cell(i)) => {
                let i = *i;
                if hovered || is_focus {
                    handles.push((i, body.top() + first_line));
                }
                let mut outs = Vec::new();
                md::paint(
                    &mut ui,
                    body.min,
                    l,
                    rid,
                    &|b| copied == Some(Copied::Code(i, b)),
                    &mut outs,
                );
                ink_edge(&ui, body.min, l, i, blocks, look);
                let sources = &state.cells[i].sources;
                if !sources.is_empty() {
                    let h = super::search::sources_height(look);
                    let top = body.top() + l.height - h;
                    let r = Rect::from_min_max(
                        pos2(body.left(), top),
                        pos2(body.right(), body.top() + l.height),
                    );
                    super::search::paint_sources(&mut ui, r, sources, rid.with("sources"));
                }
                for o in outs {
                    match o {
                        md::MdOutcome::CopyCode(b, text) => {
                            ui.ctx().copy_text(text);
                            blocks.copied = Some((Copied::Code(i, b), now));
                        }
                        md::MdOutcome::ShowAll(b) => {
                            blocks.whole.insert((i, b));
                            blocks.bump(i);
                        }
                        md::MdOutcome::Ref(r) => go_to_ref(state, r, out, &mut self_reveal),
                    }
                }
            }
            (Laid::Reasoning(l), RowKind::Cell(i)) => {
                reasoning_paint(&mut ui, body, l, state, *i, blocks, now, rid);
            }
            (Laid::Tool(l), RowKind::Cell(i)) => {
                let i = *i;
                if hovered || is_focus {
                    handles.push((i, body.top() + look.size.tool_row / 2.0));
                }
                let o = tool_paint(&mut ui, body, l, state, i, blocks, now, 0.0, rid);
                if let Some(o) = o {
                    tool_outcome(&ui, blocks, i, l.open, o);
                }
            }
            (Laid::Step(l), RowKind::Step(st)) => {
                let t = look.tokens();
                let c = look.colors();
                let row = look.size.tool_row;
                let line = Rect::from_min_size(body.min, vec2(body.width(), row));
                // The focus pull: hovering or focusing a step lifts its rows (1.2).
                let pulled = ui.rect_contains_pointer(body) || is_focus;
                let lift = Motion::fade(ui.ctx(), rid.with("pull"), pulled, t.motion.fast_ms);
                // The rail: from the step above, and on along the trace or to the step below.
                let x = body.left() + tool::RAIL_X;
                let node = line.center().y;
                let rail = egui::Stroke::new(t.stroke.hairline, c.border_subtle);
                if r.rail_above {
                    ui.painter().vline(
                        x,
                        (rect.top() - gap_above)..=(node - tool::NODE / 2.0),
                        rail,
                    );
                }
                if l.open || r.rail_below {
                    let to = if r.rail_below {
                        body.bottom()
                    } else {
                        l.rows.last().map_or(body.bottom(), |(_, y, tr)| {
                            body.top() + y + tr.height().min(row) / 2.0
                        })
                    };
                    if to > node + tool::NODE / 2.0 {
                        ui.painter().vline(x, (node + tool::NODE / 2.0)..=to, rail);
                    }
                }
                let (meta, name) = if st.task {
                    agent_step_words(st, state, blocks)
                } else {
                    (tool::step_meta(st), None)
                };
                let facts = tool::StepFacts {
                    title: &st.title,
                    name: name.as_deref(),
                    meta: &meta,
                    state: st.state,
                    open: l.open,
                    lift,
                };
                let sid = rid.with("step");
                if tool::step_line_paint(&mut ui, line, &facts, sid) {
                    // One sub-agent's line opens its transcript; its chevron opens and
                    // closes what is under it, as any step's line does (6.18).
                    let chevron = step_chevron(&ui, line, &facts);
                    match line_call.clone() {
                        Some(call) if !on_chevron(&ui, sid, chevron) => {
                            out.push(Action::OpenAgent(call));
                        }
                        _ => blocks.set_step_open(r.first, !l.open),
                    }
                }
                // The step line shows its first call's handle; an open step's calls their own.
                let gutter = |r: Rect| r.expand2(vec2(48.0, 0.0)).with_max_x(r.right());
                if (ui.rect_contains_pointer(gutter(line)) || (is_focus && !l.open))
                    && let Some(&c0) = st.cells.iter().find(|&&c| state.cells[c].handle.is_some())
                {
                    handles.push((c0, line.center().y));
                }
                for (i, y, trace) in &l.rows {
                    let tr = Rect::from_min_size(
                        pos2(body.left() + tool::STEP_INDENT, body.top() + y),
                        vec2(body.width() - tool::STEP_INDENT, trace.height()),
                    );
                    if matches!(trace, Trace::Tool(_))
                        && ui.rect_contains_pointer(
                            tr.with_min_x(body.left() - 48.0)
                                .with_max_y(tr.top() + look.size.tool_row),
                        )
                    {
                        handles.push((*i, tr.top() + look.size.tool_row / 2.0));
                    }
                    let tid = rid.with(("trace", *i));
                    match trace {
                        Trace::Tool(tl) => {
                            if let Some(o) =
                                tool_paint(&mut ui, tr, tl, state, *i, blocks, now, lift, tid)
                            {
                                tool_outcome(&ui, blocks, *i, tl.open, o);
                            }
                        }
                        // Its rows' changes are in the step's key (their revisions).
                        Trace::Reasoning(rl) => {
                            reasoning_paint(&mut ui, tr, rl, state, *i, blocks, now, tid);
                        }
                        Trace::AgentStep { step, .. } => {
                            agent_step_paint(&mut ui, tr, state, blocks, *i, *step, lift, tid);
                        }
                        Trace::Agent { open, chevron, .. } => {
                            let w = agent_line(state, *i, blocks, now);
                            let name = sub_agent_name(&w.title);
                            let facts = tool::AgentLineFacts {
                                glyph: w.glyph,
                                title: &w.title,
                                details: &w.details,
                                chevron: *chevron,
                                open: *open,
                                name: &name,
                                value: &w.value,
                            };
                            // A line the engine told of opens the sub-agent's transcript
                            // (6.18), an ended one's chevron (hit area `hit_min`) its
                            // report; a line without a node opens its report as before.
                            let watched = (!guest)
                                .then(|| entry_of(state, *i).map(|e| e.node.call.clone()))
                                .flatten();
                            if !*chevron && watched.is_some() && ui.rect_contains_pointer(tr) {
                                line_hover(&ui, tr, tid);
                            }
                            let toggled = tool::agent_line_paint(&mut ui, tr, &facts, tid);
                            let at = pos2(tr.right() - CHEVRON / 2.0, tr.center().y);
                            let on = watched.is_none() || on_chevron(&ui, tid, at);
                            match (toggled && on, watched) {
                                (true, _) => blocks.set_open(*i, !*open),
                                (false, Some(call)) if line_pressed(&ui, tid) => {
                                    out.push(Action::OpenAgent(call));
                                }
                                _ => {}
                            }
                        }
                        Trace::Report(rl) => {
                            let log = log_of(state, *i);
                            let watched = entry_of(state, *i).map(|e| e.node.call.clone());
                            let transcript = watched.is_some();
                            match tool::report_paint(
                                &mut ui,
                                tr,
                                rl,
                                transcript,
                                log.is_some(),
                                tid,
                            ) {
                                Some(tool::ReportOutcome::OpenTranscript) => {
                                    out.extend(watched.map(Action::OpenAgent));
                                }
                                Some(tool::ReportOutcome::ShowInAgents) => {
                                    if let Some(call) = state.cells[*i].call.clone() {
                                        out.push(Action::ShowAgent(call));
                                    }
                                }
                                Some(tool::ReportOutcome::OpenLog) => {
                                    out.extend(log.map(Action::OpenLog));
                                }
                                None => {}
                            }
                        }
                    }
                }
            }
            (Laid::Notice(l), RowKind::Cell(i)) => {
                if cells::notice_paint(&mut ui, body, l, rid) {
                    ui.ctx().copy_text(state.cells[*i].text.clone());
                }
            }
            (Laid::Divider(l), _) => cells::divider_paint(&mut ui, body, l, rid),
            (Laid::Report(l), RowKind::Cell(i)) if cells::report_paint(&mut ui, body, l, rid) => {
                blocks.set_open(*i, !l.open);
            }
            _ => {}
        }
        // A guest draws no handles: they name blocks of the session the composer is for.
        for (i, y) in handles.into_iter().filter(|_| !guest) {
            let Some(h) = state.cells[i].handle.as_ref() else {
                continue;
            };
            let copied_here = copied == Some(Copied::Handle(i));
            if gutter_handle(
                &mut ui,
                rect.left(),
                y,
                h,
                rid.with(("handle", i)),
                copied_here,
            ) {
                ui.ctx().copy_text(h.to_string());
                blocks.copied = Some((Copied::Handle(i), now));
            }
        }
        // The block menu of an answer or a tool call: a right click opens it (7.5). A
        // user message's is its text's own (cells::user_paint).
        if !r.user {
            let pointer = ui.input(|i| {
                i.pointer
                    .secondary_clicked()
                    .then(|| i.pointer.interact_pos())
                    .flatten()
            });
            let anchor = ui.response();
            if let Some(at) = pointer.filter(|p| body.contains(*p)) {
                let target = match &r.row {
                    RowKind::Cell(i) => Some(*i),
                    RowKind::Step(st) => match &cached.laid {
                        Laid::Step(l) => l
                            .rows
                            .iter()
                            .filter(|(_, _, t)| st.task || matches!(t, Trace::Tool(_)))
                            .find(|(_, y, t)| {
                                let top = body.top() + y;
                                at.y >= top && at.y < top + t.height()
                            })
                            .map(|(i, _, _)| *i)
                            // One sub-agent's step line is its row too.
                            .or_else(|| match task_calls(st, state).as_slice() {
                                [one] if st.task => Some(*one),
                                _ => None,
                            }),
                        _ => None,
                    },
                };
                if let Some(i) = target.filter(|&i| {
                    matches!(state.cells[i].kind, CellKind::Assistant | CellKind::Tool)
                }) {
                    blocks.menu = Some((r.first, i));
                    Menu::open_at(ui.ctx(), anchor.id, at);
                }
            }
            if let Some((_, i)) = blocks.menu.filter(|(f, _)| *f == r.first)
                && is_task(&state.cells[i])
            {
                // A sub-agent's row (4.4).
                let items = agent_items(state, i);
                let entries: Vec<MenuEntry> = items
                    .iter()
                    .map(|a| MenuEntry::from(MenuItem::new(a.label())))
                    .collect();
                match Menu::new(&entries)
                    .context(&mut ui, &anchor)
                    .map(|k| items[k])
                {
                    // "Show report": its report card opens where its line is.
                    Some(AgentItem::ShowReport) => match &r.row {
                        RowKind::Step(st) if task_calls(st, state).len() == 1 => {
                            blocks.set_step_open(r.first, true);
                        }
                        RowKind::Step(_) => {
                            blocks.set_open(i, true);
                            blocks.set_step_open(r.first, true);
                        }
                        RowKind::Cell(_) => blocks.set_open(i, true),
                    },
                    Some(item) => agent_action(&ui, state, i, item, out),
                    None => {}
                }
                if !Menu::is_open(ui.ctx(), anchor.id) {
                    blocks.menu = None;
                }
            } else if let Some((_, i)) = blocks.menu.filter(|(f, _)| *f == r.first) {
                let cell = &state.cells[i];
                let mut items = cells::block_items(cell);
                if guest {
                    // Read only: copying, nothing that names a block or changes a session.
                    items.retain(|b| matches!(b, BlockItem::CopyReply | BlockItem::CopyOutput));
                }
                let entries: Vec<MenuEntry> = items
                    .iter()
                    .map(|b| MenuEntry::from(MenuItem::new(b.label())))
                    .collect();
                if let Some(k) = Menu::new(&entries).context(&mut ui, &anchor) {
                    block_action(&ui, cell, items[k], out);
                }
                if !Menu::is_open(ui.ctx(), anchor.id) {
                    blocks.menu = None;
                }
            }
        }
        if let Some(cell) = self_reveal {
            *reveal_to = Some(cell);
        }
        if let Some(foot) = r.foot {
            let fr = Rect::from_min_max(pos2(rect.left(), rect.bottom() - foot_h), rect.max);
            // A guest's reply line says no cost: the sub-agent's are the parent's.
            let totals = foot
                .latest
                .then_some(state.last_turn.as_ref())
                .flatten()
                .filter(|_| !guest)
                .map(low_view::format::turn_foot);
            let shown = foot.latest || hovered || is_focus;
            let copied_here = copied == Some(Copied::Reply(r.first));
            if cells::foot_paint(
                &mut ui,
                fr,
                rid.with("foot"),
                totals.as_deref(),
                shown,
                copied_here,
            ) {
                ui.ctx()
                    .copy_text(cells::reply_text(&state.cells[foot.cells.0..foot.cells.1]));
                blocks.copied = Some((Copied::Reply(r.first), now));
            }
        }
        if is_focus && theme::focus_visible(ui.ctx()) {
            focus_ring(
                ui.painter(),
                rect.expand(4.0),
                look.tokens().radius.md,
                look,
            );
        }
    }
}

/// What painting the rows needs from the plan.
struct PaintPlan<'a> {
    pos: &'a [f32],
    total: f32,
    pending_y: Option<f32>,
    col_left: f32,
    id: Id,
    focused: bool,
}

/// The space kept above a block scrolled to the top of the view.
fn look_gap() -> f32 {
    Tokens::get().space.sp8
}

/// The anchor for an offset: the row whose span (with the gap below it) holds it.
fn anchor_at(rows: &[RowInfo], pos: &[f32], offset: f32) -> Anchor {
    if rows.is_empty() {
        return Anchor::default();
    }
    let k = pos.partition_point(|y| *y <= offset).saturating_sub(1);
    Anchor {
        cell: rows[k].first,
        offset: offset - pos[k],
    }
}

/// Whether the call an approval asked about went ahead: the session runs it (an allowed
/// call is the phase at once, `AppState::decided`) or it is done.
fn allowed(state: &AppState, call: &str) -> bool {
    state
        .cells
        .iter()
        .rev()
        .find(|c| c.call.as_deref() == Some(call))
        .is_some_and(|c| {
            matches!(&state.phase, low_view::Phase::Tool(t) if *t == c.title)
                || group::tool_state(c, &state.pending) == ToolState::Done
        })
}

fn pending_id(state: &AppState) -> Option<u64> {
    state.current_pending().map(|p| match p {
        Pending::Approval(a) => a.id.0,
        Pending::Ask(q) => q.id.0,
    })
}

fn pending_key(state: &AppState, width: f32, look_rev: u64) -> Option<u64> {
    let id = pending_id(state);
    let problem = problem_block(state).then(|| format!("{:?}", state.problem));
    if id.is_none() && problem.is_none() {
        return None;
    }
    let mut h = DefaultHasher::new();
    (id, problem, state.pending.len(), width.to_bits(), look_rev).hash(&mut h);
    Some(h.finish())
}

/// The session's problem has an error block at the end of the transcript (6.11).
fn problem_block(state: &AppState) -> bool {
    state
        .problem
        .as_ref()
        .is_some_and(|p| crate::ui::problems::block(p).is_some())
}

fn pill_preview_id() -> Id {
    Id::unique("low-pill-preview")
}

/// Show the pill (or stop) without scrolling: the self-test's `settle` case brings it in
/// and out to prove its motion ends (ui-spec.md 10.5).
pub fn preview_pill(ctx: &Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(pill_preview_id(), on));
}

fn previewing_pill(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(pill_preview_id()))
        .unwrap_or(false)
}

/// A retry the transcript does not show (ui-spec.md 5.19): the engine's warning "…;
/// retrying in 2s (1/3)" for one of the first `limits.silent_retries` attempts.
pub fn silent_retry(cell: &Cell) -> bool {
    if cell.kind != CellKind::Notice(Level::Warn) || !cell.text.contains("; retrying in ") {
        return false;
    }
    let attempt = cell
        .text
        .trim_end()
        .strip_suffix(')')
        .and_then(|t| t.rsplit_once('('))
        .and_then(|(_, n)| n.split_once('/'))
        .and_then(|(k, _)| k.parse::<usize>().ok());
    attempt.is_some_and(|k| k <= Tokens::get().limits.silent_retries)
}

fn chip_action(ui: &Ui, a: filechip::ChipAction, path: String, out: &mut Vec<Action>) {
    use filechip::ChipAction::*;
    let file = filechip::file_of(&path).to_string();
    match a {
        Open => out.push(Action::OpenFile(file)),
        Reveal => out.push(Action::RevealFile(file)),
        CopyPath => ui.ctx().copy_text(path),
        Mention => out.push(Action::Mention(path)),
    }
}

/// Draw a tool cell (a row of its own or a group's step).
#[expect(clippy::too_many_arguments)]
fn tool_paint(
    ui: &mut Ui,
    rect: Rect,
    l: &tool::ToolLayout,
    state: &AppState,
    i: usize,
    blocks: &mut Blocks,
    now: f64,
    lift: f32,
    id: Id,
) -> Option<tool::CardOutcome> {
    let cell: &Cell = &state.cells[i];
    let st = tool::state_of(cell, &state.pending);
    let details = match st {
        ToolState::Running => {
            let since = blocks.started.get(&i).copied().unwrap_or(now);
            let secs = (now - since).max(0.0);
            // The time so far changes once a second.
            ui.ctx()
                .request_repaint_after_secs((1.0 - secs.fract()).max(0.05) as f32);
            group::tool_details(cell, st, secs)
        }
        // Waiting says nothing: the card is directly below (ui-spec.md 5.20).
        ToolState::Waiting => String::new(),
        _ => group::tool_details(cell, st, 0.0),
    };
    // A command that ran outside the sandbox, in a session whose commands start inside it.
    let ran = !matches!(st, ToolState::Waiting | ToolState::Denied);
    let details = low_view::sandbox::with_mark(details, state.outside_mark(cell).filter(|_| ran));
    let mut name = names::fill(names::TOOL, &[("verb", &l.verb), ("argument", &l.argument)])
        .trim()
        .to_string();
    let word = tool::state_word(st);
    let mut value = if details.is_empty() || details == word {
        word.to_string()
    } else {
        format!("{word}, {details}")
    };
    let mut details = details;
    // A web search says what it found, or why it failed (`low_view::search`).
    if let Some(s) = &cell.search {
        let live = low_view::search::running(cell);
        details = low_view::search::words(s, live).details;
        name = low_view::search::a11y_row(s);
        value = match (&s.error, details.is_empty()) {
            _ if live => tool::state_word(st).to_string(),
            (Some(_), true) => "failed".into(),
            (Some(_), false) => format!("failed, {details}"),
            (None, _) => details.clone(),
        };
    }
    let path = matches!(l.verb.as_str(), "read" | "write" | "edit");
    // A sub-agent on its own row (Tool steps › Each, Open): "Sub-agent · task", its
    // node's details (4.4).
    let mut verb = l.verb.as_str();
    let mut argument = l.argument.clone();
    if is_task(cell) {
        let w = agent_line(state, i, blocks, now);
        verb = SUB_AGENT;
        if !w.title.is_empty() {
            argument = w.title.clone();
        }
        name = sub_agent_name(&argument);
        if st != ToolState::Waiting {
            details = w.details;
        }
        value = w.value;
    }
    let facts = tool::RowFacts {
        glyph: st,
        verb,
        argument: &argument,
        details: &details,
        path,
        chevron: l.output,
        open: l.open.is_open(),
        name: &name,
        value: &value,
        lift,
        prose: cell.search.is_some() || is_task(cell),
    };
    tool::paint(ui, rect, l, &facts, id)
}

/// The ink edge of a streaming reply (1.7 #6): a veil `motion.veil` wide over the newest
/// text, with the text past its leading edge not yet shown. Between layouts (at most
/// `stream_fps` a second) the edge glides to the text's new end on `snappy`, so new words
/// ink in at the display's rate; on a new line it starts from the line's left. It fades
/// out over `stream_reveal_ms` once the stream ends, and is not drawn in the reduced tier.
fn ink_edge(
    ui: &Ui,
    origin: egui::Pos2,
    l: &md::MdLayout,
    i: usize,
    blocks: &mut Blocks,
    look: &Look,
) {
    let ctx = ui.ctx();
    if !motion::tier(ctx).stream_reveal() {
        blocks.edges.remove(&i);
        return;
    }
    let m = &Tokens::get().motion;
    let clock = Motion::clock(ctx);
    let e = match (l.edge, blocks.edges.get_mut(&i)) {
        (Some(at), Some(e)) => {
            if (at.end.y - e.at.end.y).abs() > 0.5 {
                // A new line: the edge sweeps it from its left.
                e.x = SpringState::at(at.line_left.min(at.end.x));
            } else if at.end.x < e.x.x {
                e.x = SpringState::at(at.end.x);
            }
            e.at = at;
            e.ended = None;
            e
        }
        (Some(at), None) => blocks.edges.entry(i).or_insert(Edge {
            at,
            x: SpringState::at(at.line_left.min(at.end.x)),
            ended: None,
        }),
        (None, Some(e)) => {
            e.ended.get_or_insert(clock);
            e
        }
        (None, None) => return,
    };
    let target = e.at.end.x;
    let arrived = motion::step(
        &mut e.x,
        Spring::snappy(),
        target,
        Motion::dt(ctx),
        Settle::POINTS,
    );
    let strength = match e.ended {
        None => 1.0,
        Some(t0) => {
            let secs = f64::from(m.stream_reveal_ms.max(1)) / 1000.0;
            1.0 - ((clock - t0) / secs).clamp(0.0, 1.0) as f32
        }
    };
    let at = e.at;
    let x = origin.x + e.x.x;
    if strength <= 0.0 {
        blocks.edges.remove(&i);
        return;
    }
    if !arrived || e.ended.is_some() {
        Motion::transition(ctx);
    }
    let c = look.colors();
    let bg = if at.on_code { c.surface } else { c.background }.gamma_multiply(strength);
    let top = origin.y + at.end.y - at.line_h / 2.0;
    let bottom = top + at.line_h;
    let end = origin.x + at.end.x + 1.0;
    let p = ui.painter();
    if end > x {
        p.rect_filled(Rect::from_min_max(pos2(x, top), pos2(end, bottom)), 0.0, bg);
    }
    let left = (x - m.veil).max(origin.x + at.line_left);
    if x > left {
        p.add(egui::Shape::gradient_rect(
            Rect::from_min_max(pos2(left, top), pos2(x, bottom)),
            egui::epaint::Direction::LeftToRight,
            [egui::Color32::TRANSPARENT, bg],
        ));
    }
}

/// Draw a reasoning row (of its own or in a step's trace); a click opens or closes it.
#[expect(clippy::too_many_arguments)]
fn reasoning_paint(
    ui: &mut Ui,
    body: Rect,
    l: &reasoning::ReasoningLayout,
    state: &AppState,
    i: usize,
    blocks: &mut Blocks,
    now: f64,
    rid: Id,
) {
    let look = theme::look(ui);
    let cell = &state.cells[i];
    let words = cell.text.split_whitespace().count();
    let shown = if cell.streaming {
        let e = blocks.words.entry(i).or_insert((words, now));
        let due = reasoning::WORDS_EVERY_S - (now - e.1);
        if e.0 != words {
            if due <= 0.0 {
                *e = (words, now);
            } else {
                // No sooner than streamed text is drawn anyway.
                let t = Tokens::get();
                let fps = if look.low_memory {
                    t.low_memory.stream_fps
                } else {
                    t.motion.stream_fps
                };
                let frame = 1.0 / f64::from(fps.max(1));
                ui.ctx().request_repaint_after_secs(due.max(frame) as f32);
            }
        }
        e.0
    } else {
        words
    };
    // The committed answer's time, else the one seen on screen.
    let secs = cell
        .elapsed_ms
        .map(|ms| ms as f64 / 1000.0)
        .or_else(|| blocks.thinking.get(&i).and_then(|s| s.secs));
    let label = reasoning::label(cell.streaming, shown, secs);
    if reasoning::paint(ui, body, l, &label, shown, rid) {
        blocks.set_open(i, !l.open);
    }
}

fn tool_outcome(ui: &Ui, blocks: &mut Blocks, i: usize, open: tool::Open, o: tool::CardOutcome) {
    match o {
        tool::CardOutcome::Toggle => blocks.set_open(i, !open.is_open()),
        tool::CardOutcome::ShowAll => blocks.set_open(i, true),
        tool::CardOutcome::CopyPath(p) => ui.ctx().copy_text(p),
    }
}

/// A step's first and end cells: the span its row stands for. A step titled by text
/// starts after that text (the text is a row of its own before it), even when reasoning
/// before the text belongs to it; rows stay in the order of their first cells.
/// A block's handle in the gutter at the left of the column, level with its first line at
/// `y`: `micro` in `text_disabled` (`text_muted` under the pointer), "Copied #6.3" for a
/// moment after a click. Drawn only while the block is hovered or focused, so it asks for
/// no frame of its own. Returns whether it was clicked.
fn gutter_handle(ui: &mut Ui, col_left: f32, y: f32, h: &Handle, id: Id, copied: bool) -> bool {
    let look = theme::look(ui);
    let t = look.tokens();
    let c = look.colors();
    let handle = h.to_string();
    let text = if copied {
        format!("Copied {handle}")
    } else {
        handle.clone()
    };
    let g = look.layout(
        ui.ctx(),
        &text,
        crate::ui::theme::Type::Micro,
        egui::Color32::PLACEHOLDER,
        crate::ui::theme::Fit::Extend,
    );
    let size = g.size() + vec2(2.0 * t.space.sp2, 2.0 * t.space.sp2);
    let rect = Rect::from_min_size(
        pos2(col_left - t.space.sp8 - size.x, y - size.y / 2.0),
        size,
    );
    let resp = ui.interact(rect, id, Sense::click());
    let ink = if resp.hovered() {
        c.text_muted
    } else {
        c.text_disabled
    };
    ui.painter().galley(
        pos2(rect.left() + t.space.sp2, rect.top() + t.space.sp2),
        g,
        ink,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let name = names::COPY_REFERENCE.replace("{handle}", &handle);
    resp.widget_info(|| egui::WidgetInfo::labeled(Role::Button, true, &name));
    resp.clicked()
}

/// What a block's menu item does (ui-spec.md 7.5).
fn block_action(ui: &Ui, cell: &Cell, item: BlockItem, out: &mut Vec<Action>) {
    match item {
        BlockItem::CopyReply | BlockItem::CopyOutput => ui.ctx().copy_text(cell.text.clone()),
        BlockItem::CopyReference => {
            if let Some(h) = &cell.handle {
                ui.ctx().copy_text(h.to_string());
            }
        }
        BlockItem::QuoteInReply => {
            if let Some(h) = &cell.handle {
                out.push(Action::Quote(cells::quote(h, cell)));
            }
        }
        BlockItem::ForkFromHere => out.push(Action::Fork(cell.item)),
        BlockItem::CopyLink => {
            if let Some(h) = &cell.handle {
                out.push(Action::CopyLink(*h));
            }
        }
    }
    ui.ctx().request_repaint();
}

/// A reference chip in prose, or a link to a local file: a handle scrolls to its block; a
/// path opens Review when the session changed that file, else the file
/// (`Action::OpenFile` decides).
fn go_to_ref(
    state: &AppState,
    r: low_view::markdown::Ref,
    out: &mut Vec<Action>,
    reveal: &mut Option<usize>,
) {
    use low_view::markdown::RefKind;
    match r.kind {
        RefKind::Handle => {
            // A file's handle opens the file, at its page, in the preview.
            if let Ok(h) = r.target.parse::<Handle>()
                && let Some(n) = h.file
            {
                let turn = Handle::turn(h.turn);
                let at = state.cells.iter().enumerate().find_map(|(i, c)| {
                    let file = c.files.iter().position(|f| f.n == n)?;
                    (c.handle.as_ref() == Some(&turn)).then_some((i, file))
                });
                if let Some((cell, file)) = at {
                    out.push(Action::FileRef {
                        cell,
                        file,
                        page: h.pages.map(|p| p.0),
                    });
                }
                return;
            }
            if let Some(i) = cell_of(state, &r.target) {
                *reveal = Some(i);
            }
        }
        RefKind::Path => {
            let (path, _) = low_view::markdown::split_lines(&r.target);
            out.push(Action::OpenFile(path.to_string()));
        }
    }
}

/// The cell a handle names (`#6.3`, also with lines), if the transcript holds it.
pub fn cell_of(state: &AppState, handle: &str) -> Option<usize> {
    let h: Handle = handle.parse().ok()?;
    let want = Handle { lines: None, ..h };
    state
        .cells
        .iter()
        .position(|c| c.handle.as_ref() == Some(&want))
}

// ---------------------------------------------------------------------------------------
// Sub-agents (the plan for parallel sub-agents, 4.4)

/// The verb of a sub-agent's own row: "Sub-agent · Find the parser".
const SUB_AGENT: &str = "Sub-agent";

/// A `task` cell: a sub-agent's.
fn is_task(cell: &Cell) -> bool {
    cell.kind == CellKind::Tool && group::verb_and_argument(&cell.title).0 == group::TASK
}

/// The `task` cells of a sub-agent step, in order.
fn task_calls(st: &Step, state: &AppState) -> Vec<usize> {
    st.cells
        .iter()
        .copied()
        .filter(|&i| state.cells[i].kind == CellKind::Tool)
        .collect()
}

/// The sub-agent of `task` cell `i`, when the engine told of it.
fn entry_of(state: &AppState, i: usize) -> Option<&low_view::agents::AgentEntry> {
    state.agents.get(state.cells[i].call.as_deref()?)
}

/// Now, in Unix milliseconds: the clock sub-agents' times count on (the app's, the one
/// the Agents tab reads; else the wall clock).
fn now_ms(blocks: &Blocks) -> u64 {
    blocks.clock_ms.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64)
    })
}

/// "Sub-agent: Find the parser", a sub-agent's accessible name.
fn sub_agent_name(task: &str) -> String {
    low_view::words::fill(low_view::words::SUB_AGENT_NAME, &[("task", task)])
}

/// A sub-agent step line's meta and accessible name: "live · 0:42" while it runs (the
/// batch's own wall time), nothing while one waits, else its sub-agents' totals; one
/// sub-agent's line is named "Sub-agent: {task}".
fn agent_step_words(st: &Step, state: &AppState, blocks: &Blocks) -> (String, Option<String>) {
    let calls = task_calls(st, state);
    let meta = match st.state {
        group::StepState::Live => {
            let started = calls
                .iter()
                .filter_map(|&i| entry_of(state, i)?.node.started_ms)
                .min();
            match started {
                Some(at) => format!(
                    "live · {}",
                    low_view::format::elapsed(now_ms(blocks).saturating_sub(at) as f64 / 1000.0)
                ),
                None => "live".into(),
            }
        }
        _ => tool::step_meta(st),
    };
    let name = match calls.as_slice() {
        [one] => {
            let task = entry_of(state, *one)
                .map(|e| e.node.title.clone())
                .unwrap_or_else(|| {
                    group::verb_and_argument(&state.cells[*one].title)
                        .1
                        .to_string()
                });
            (!task.trim().is_empty()).then(|| sub_agent_name(task.trim()))
        }
        _ => None,
    };
    (meta, name)
}

/// What a sub-agent's line says.
struct AgentLine {
    glyph: low_view::agents::Glyph,
    title: String,
    details: String,
    value: String,
}

/// A sub-agent's line from its node, or from its `task` cell when the engine told of none
/// (a session from before sub-agents had nodes): the title and today's details.
fn agent_line(state: &AppState, i: usize, blocks: &Blocks, now: f64) -> AgentLine {
    use low_view::agents::Glyph as G;
    let cell = &state.cells[i];
    if let Some(e) = entry_of(state, i) {
        let w = low_view::agents::node_words(&e.node, now_ms(blocks));
        let glyph = match w.glyph {
            G::Running => G::Spinner,
            g => g,
        };
        return AgentLine {
            glyph,
            title: w.title,
            details: w.row_details,
            value: w.value,
        };
    }
    let st = tool::state_of(cell, &state.pending);
    let secs = blocks
        .started
        .get(&i)
        .map_or(0.0, |since| (now - since).max(0.0));
    let details = group::tool_details(cell, st, secs);
    let word = tool::state_word(st);
    let value = if details.is_empty() || details == word {
        word.to_string()
    } else {
        format!("{word}, {details}")
    };
    let glyph = match st {
        ToolState::Running => G::Spinner,
        ToolState::Waiting => G::Waiting,
        ToolState::Done => G::Done,
        ToolState::Failed => G::Failed,
        ToolState::Denied | ToolState::Stopped => G::Stopped,
    };
    AgentLine {
        glyph,
        title: group::verb_and_argument(&cell.title).1.to_string(),
        details,
        value,
    }
}

/// One of a sub-agent's own steps as a trace row: its verb and argument, and what it found
/// ("23 matches"), its time while it runs.
#[allow(clippy::too_many_arguments)]
fn agent_step_paint(
    ui: &mut Ui,
    rect: Rect,
    state: &AppState,
    blocks: &Blocks,
    i: usize,
    k: usize,
    lift: f32,
    id: Id,
) {
    let Some(step) = entry_of(state, i).and_then(|e| e.steps.get(k)) else {
        return;
    };
    let st = tool::agent_step_state(step.state);
    let (verb, argument) = group::verb_and_argument(&step.title);
    let details = match (st, &step.detail) {
        (_, Some(d)) if !d.is_empty() => d.clone(),
        (ToolState::Running, _) => {
            low_view::format::elapsed(now_ms(blocks).saturating_sub(step.at_ms) as f64 / 1000.0)
        }
        (ToolState::Waiting, _) => low_view::words::AGENT_WAITING.to_string(),
        (_, _) => step
            .elapsed_ms
            .filter(|ms| *ms >= 1000)
            .map(low_view::format::took)
            .unwrap_or_default(),
    };
    let name = names::fill(names::TOOL, &[("verb", verb), ("argument", argument)])
        .trim()
        .to_string();
    let word = tool::state_word(st);
    let value = if details.is_empty() || details == word {
        word.to_string()
    } else {
        format!("{word}, {details}")
    };
    let facts = tool::RowFacts {
        glyph: st,
        verb,
        argument,
        details: &details,
        path: matches!(verb, "read" | "write" | "edit"),
        chevron: false,
        open: false,
        name: &name,
        value: &value,
        lift,
        prose: false,
    };
    tool::row_paint(ui, rect, &facts, false, id);
}

/// A sub-agent's report as its card shows it: what it wrote, and why it failed or what
/// stopped it; else what its row says.
fn report_text(state: &AppState, i: usize, blocks: &Blocks) -> String {
    use low_types::AgentStatus;
    let cell = &state.cells[i];
    let mut text = group::task_report(cell).unwrap_or("").to_string();
    if let Some(e) = entry_of(state, i) {
        let n = &e.node;
        let end = match n.status {
            AgentStatus::Failed => n.error.clone(),
            AgentStatus::Stopped => Some(low_view::agents::node_words(n, now_ms(blocks)).doing),
            _ => None,
        };
        if let Some(end) = end.filter(|e| !e.is_empty() && !text.contains(e.as_str())) {
            if !text.is_empty() {
                text += "\n\n";
            }
            text += &end;
        }
        if text.is_empty() {
            text = low_view::agents::node_words(n, now_ms(blocks)).doing;
        }
    }
    if text.is_empty() {
        let st = tool::state_of(cell, &state.pending);
        text = group::tool_details(cell, st, 0.0);
    }
    text
}

/// A sub-agent's log file: its node's, else the `sub-agent log: <path>` line of its result.
fn log_of(state: &AppState, i: usize) -> Option<String> {
    entry_of(state, i)
        .and_then(|e| e.node.log.clone())
        .or_else(|| {
            state.cells[i]
                .text
                .lines()
                .rev()
                .find_map(|l| l.strip_prefix("sub-agent log: "))
                .map(|p| p.trim().to_string())
        })
        .filter(|p| !p.is_empty())
}

/// The chevron's size on a step's and a sub-agent's line, as `tool.rs` draws it.
const CHEVRON: f32 = 12.0;

/// Where a step line's chevron is: after its title and its meta, as
/// `tool::step_line_paint` places it.
fn step_chevron(ui: &Ui, line: Rect, f: &tool::StepFacts<'_>) -> egui::Pos2 {
    let look = theme::look(ui);
    let t = look.tokens();
    let ink = egui::Color32::PLACEHOLDER;
    let x = line.left() + tool::STEP_INDENT;
    let meta = look.layout(
        ui.ctx(),
        f.meta,
        theme::Type::Micro,
        ink,
        theme::Fit::Extend,
    );
    let meta_w = if f.meta.is_empty() {
        0.0
    } else {
        t.space.sp8 + meta.size().x
    };
    let room = (line.right() - x - (meta_w + t.space.sp6 + CHEVRON)).max(0.0);
    let title = look.layout(
        ui.ctx(),
        f.title,
        theme::Type::UiMedium,
        ink,
        theme::Fit::Truncate(room),
    );
    let after = x + title.size().x + meta_w;
    pos2(after + t.space.sp6 + CHEVRON / 2.0, line.center().y)
}

/// Whether the click widget `id` took this frame was the pointer's on the chevron at `at`
/// (its hit area `hit_min` square). Keys and assistive technology's clicks are the line's.
fn on_chevron(ui: &Ui, id: Id, at: egui::Pos2) -> bool {
    let hit = Tokens::get().size.fixed.hit_min;
    ui.ctx()
        .read_response(id)
        .filter(|r| r.clicked())
        .and_then(|r| r.interact_pointer_pos())
        .is_some_and(|p| Rect::from_center_size(at, vec2(hit, hit)).contains(p))
}

/// A click, Enter or Space on the line widget `id` this frame.
fn line_pressed(ui: &Ui, id: Id) -> bool {
    ui.ctx().read_response(id).is_some_and(|r| {
        r.clicked()
            || (r.has_focus()
                && ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space)))
    })
}

/// The hover layer and the hand under the pointer on a live sub-agent's line, which opens
/// its transcript (`tool::agent_line_paint` draws them only for an ended one's chevron).
fn line_hover(ui: &Ui, rect: Rect, id: Id) {
    let look = theme::look(ui);
    let t = look.tokens();
    let hit = rect.expand2(vec2(t.space.sp6, 0.0));
    let pressed = ui
        .ctx()
        .read_response(id)
        .is_some_and(|r| r.is_pointer_button_down_on());
    let fill = if pressed {
        look.colors().pressed
    } else {
        look.colors().hover
    };
    ui.painter()
        .rect_filled(hit, theme::corner(t.radius.sm), fill);
    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
}

/// The items of a sub-agent row's menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AgentItem {
    OpenTranscript,
    ShowReport,
    ShowInAgents,
    Stop,
    OpenLog,
    CopyReport,
}

impl AgentItem {
    fn label(self) -> &'static str {
        use low_view::words;
        match self {
            AgentItem::OpenTranscript => words::OPEN_TRANSCRIPT,
            AgentItem::ShowReport => words::SHOW_REPORT,
            AgentItem::ShowInAgents => words::SHOW_IN_AGENTS,
            AgentItem::Stop => words::STOP_AGENT,
            AgentItem::OpenLog => words::OPEN_LOG,
            AgentItem::CopyReport => words::COPY_REPORT,
        }
    }
}

/// A sub-agent row's menu (4.4, 6.18): "Open transcript" when the engine told of it,
/// "Show report" once it ended, "Show in Agents", "Stop this sub-agent" while it is live,
/// "Open log" when its log is known, "Copy report" once it wrote one.
fn agent_items(state: &AppState, i: usize) -> Vec<AgentItem> {
    let live =
        state.cells[i].streaming || entry_of(state, i).is_some_and(|e| e.node.status.is_live());
    let mut items = Vec::new();
    // Its transcript, when the engine told of it.
    if entry_of(state, i).is_some() {
        items.push(AgentItem::OpenTranscript);
    }
    if !live {
        items.push(AgentItem::ShowReport);
    }
    items.push(AgentItem::ShowInAgents);
    if live {
        items.push(AgentItem::Stop);
    }
    if log_of(state, i).is_some() {
        items.push(AgentItem::OpenLog);
    }
    if group::task_report(&state.cells[i]).is_some() {
        items.push(AgentItem::CopyReport);
    }
    items
}

fn agent_action(ui: &Ui, state: &AppState, i: usize, item: AgentItem, out: &mut Vec<Action>) {
    let call = state.cells[i].call.clone();
    match item {
        AgentItem::OpenTranscript => out.extend(call.map(Action::OpenAgent)),
        // Its row's own: `paint_row` opens the report where the line is.
        AgentItem::ShowReport => {}
        AgentItem::ShowInAgents => out.extend(call.map(Action::ShowAgent)),
        AgentItem::Stop => out.extend(call.map(|call| Action::Op(Op::StopAgent { call }))),
        AgentItem::OpenLog => out.extend(log_of(state, i).map(Action::OpenLog)),
        AgentItem::CopyReport => {
            if let Some(r) = group::task_report(&state.cells[i]) {
                ui.ctx().copy_text(r.to_string());
            }
        }
    }
    ui.ctx().request_repaint();
}

/// The rows of the cells before `split`, a message of the user's: what grouping all the
/// cells gives them. They are grouped with that message, which ends whatever was open
/// before it as it does in the whole, and the message's own row is left out.
fn prefix_rows(state: &AppState, steps: ToolSteps, split: usize) -> Vec<RowInfo> {
    if split == 0 {
        return Vec::new();
    }
    // Not busy: what is live is the running turn's, after the message.
    let mut rows = rows_between(state, steps, 0, split + 1, false);
    let last = rows.pop();
    debug_assert!(last.is_some_and(|r| r.first == split && r.user));
    finish_rows(&mut rows, state, true);
    rows
}

/// The rows of `cells[from..to]`, grouped into steps as Settings › Tool steps asks, with
/// their cells' indices in the whole transcript; the first retries of a request are the
/// status line's, not the transcript's.
fn rows_between(
    state: &AppState,
    steps: ToolSteps,
    from: usize,
    to: usize,
    busy: bool,
) -> Vec<RowInfo> {
    let cells = &state.cells;
    let grouped: Vec<RowKind> = match steps {
        // A sub-agent's work is a step: "Sub-agent · task", or "3 sub-agents" for the
        // `task` calls of one answer, with a line each (the plan for parallel sub-agents,
        // 4.4).
        ToolSteps::Grouped => group::steps(&cells[from..to], &state.agents, &state.pending, busy)
            .into_iter()
            .map(|r| match r {
                StepRow::Cell(i) => RowKind::Cell(from + i),
                StepRow::Step(mut s) => {
                    offset_step(&mut s, from);
                    RowKind::Step(s)
                }
            })
            .collect(),
        _ => (from..to).map(RowKind::Cell).collect(),
    };
    grouped
        .into_iter()
        .filter(|row| !matches!(row, RowKind::Cell(i) if silent_retry(&cells[*i])))
        .map(|row| {
            let (first, end) = match &row {
                RowKind::Cell(i) => (*i, *i + 1),
                RowKind::Step(s) => step_span(s),
            };
            RowInfo {
                user: cells[first].kind == CellKind::User,
                row,
                first,
                end,
                foot: None,
                user_after: false,
                rail_above: false,
                rail_below: false,
            }
        })
        .collect()
}

/// A step of a part of the cells, with its indices moved on by `by`: the whole's.
fn offset_step(st: &mut Step, by: usize) {
    for i in &mut st.cells {
        *i += by;
    }
    st.narration = st.narration.map(|n| match n {
        group::Narration::Note(i) => group::Narration::Note(i + by),
        group::Narration::Text(i) => group::Narration::Text(i + by),
    });
}

/// The rails, whether a message of the user's comes after each row, and the line after
/// each finished turn. `user_follows`: a message of the user's comes after the last row
/// (these are the prefix's rows), so its turn is finished and not the latest.
fn finish_rows(rows: &mut [RowInfo], state: &AppState, user_follows: bool) {
    let cells = &state.cells;
    // The rail joins steps that follow one another.
    for k in 1..rows.len() {
        if matches!(rows[k - 1].row, RowKind::Step(_)) && matches!(rows[k].row, RowKind::Step(_)) {
            rows[k - 1].rail_below = true;
            rows[k].rail_above = true;
        }
    }
    // Which rows a user message follows.
    let mut seen_user = user_follows;
    for r in rows.iter_mut().rev() {
        r.user_after = seen_user;
        seen_user |= r.user;
    }
    // The line after each finished turn.
    let latest_done = !state.busy && state.pending.is_empty();
    let users: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r.user)
        .map(|(k, _)| k)
        .collect();
    for (n, &u) in users.iter().enumerate() {
        let next = users.get(n + 1).copied();
        let last = next.unwrap_or(rows.len()) - 1;
        let latest = next.is_none() && !user_follows;
        if last <= u || (latest && !latest_done) {
            continue;
        }
        let span = (rows[u].end, rows[last].end);
        let replied = cells[span.0..span.1]
            .iter()
            .any(|c| c.kind == CellKind::Assistant);
        if replied || (latest && state.last_turn.is_some()) {
            rows[last].foot = Some(Foot {
                cells: span,
                latest,
            });
        }
    }
}

fn step_span(st: &Step) -> (usize, usize) {
    let after = match st.narration {
        Some(group::Narration::Text(n)) => st.cells.iter().copied().filter(|&i| i > n).min(),
        Some(group::Narration::Note(n)) => st.cells.iter().copied().chain([n]).min(),
        None => st.cells.iter().copied().min(),
    };
    let first = after.or(st.cells.first().copied()).unwrap_or(0);
    let last = st
        .cells
        .iter()
        .copied()
        .chain(st.narration.map(group::Narration::cell))
        .max()
        .unwrap_or(first);
    (first, last.max(first) + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up(by: f32, from_end: f32) -> FollowEvent {
        FollowEvent::Scrolled { by, from_end }
    }

    /// The rows of all the cells, made at once.
    fn whole(state: &AppState, steps: ToolSteps) -> Vec<RowInfo> {
        let mut rows = rows_between(state, steps, 0, state.cells.len(), state.busy);
        finish_rows(&mut rows, state, false);
        rows
    }

    /// The rows as [`Transcript::sync_rows`] makes them: the prefix, then the turn.
    fn in_two(state: &AppState, steps: ToolSteps) -> Vec<RowInfo> {
        let split = state
            .cells
            .iter()
            .rposition(|c| c.kind == CellKind::User)
            .unwrap_or(0);
        let mut rows = prefix_rows(state, steps, split);
        let mut turn = rows_between(state, steps, split, state.cells.len(), state.busy);
        finish_rows(&mut turn, state, false);
        rows.extend(turn);
        rows
    }

    fn message(id: u64, turn: u32, text: &str) -> low_types::Event {
        low_types::Event::ItemCommitted(low_types::TranscriptItem {
            id: ItemId(id),
            epoch: 0,
            turn,
            origin: low_types::Origin::User,
            message: low_types::Message::user_text(text),
            tokens: Default::default(),
            shown: Default::default(),
        })
    }

    /// While a turn runs the rows before the last message of the user's are kept and the
    /// rest made again: together they are the rows all the cells make at once, whatever
    /// the turn holds (live steps, reasoning cut off by a message sent during the turn, a
    /// note that got no call, the first retries left out).
    #[test]
    fn rows_made_in_two_parts_are_the_rows_of_the_whole() {
        use low_types::{BlockKind, Event};
        let mut states = Vec::new();
        let base = AppState::new(&low_view::fixtures::long_session(4), false);
        states.push(base.clone());
        // A turn that runs: reasoning, prose, a call that runs.
        let mut s = base.clone();
        s.apply(&message(900, 5, "And the lexer?"));
        s.apply(&Event::TurnStarted { turn: 5 });
        s.apply(&Event::BlockStart {
            index: 0,
            kind: BlockKind::Thinking,
            note: false,
        });
        s.apply(&Event::ThinkingDelta {
            index: 0,
            text: "Read it first.".into(),
        });
        states.push(s.clone());
        s.apply(&Event::BlockStart {
            index: 1,
            kind: BlockKind::Text,
            note: false,
        });
        s.apply(&Event::TextDelta {
            index: 1,
            text: "I'll read the lexer.".into(),
        });
        s.apply(&Event::ToolStarted {
            call: "c1".into(),
            name: "read".into(),
            title: "read src/lexer.rs".into(),
            label: None,
        });
        states.push(s.clone());
        // A message sent while the reasoning after a call streamed: that reasoning has no
        // call after it in its answer.
        let mut cut = s.clone();
        cut.apply(&Event::BlockStart {
            index: 2,
            kind: BlockKind::Thinking,
            note: false,
        });
        cut.apply(&Event::ThinkingDelta {
            index: 2,
            text: "Perhaps the parser.".into(),
        });
        cut.apply(&message(901, 5, "Look at the lexer instead."));
        states.push(cut.clone());
        // A progress note that got no call, then a retry the status line shows.
        let mut noted = base.clone();
        noted.apply(&Event::TurnStarted { turn: 5 });
        noted.apply(&Event::BlockStart {
            index: 0,
            kind: BlockKind::Thinking,
            note: true,
        });
        noted.apply(&Event::ThinkingDelta {
            index: 0,
            text: "Checking the lexer next.".into(),
        });
        noted.apply(&Event::Notice {
            level: Level::Warn,
            text: "overloaded; retrying in 2s (1/3)".into(),
        });
        states.push(noted.clone());
        noted.apply(&message(902, 6, "Go on."));
        states.push(noted);
        for (n, state) in states.iter().enumerate() {
            for steps in [ToolSteps::Grouped, ToolSteps::Each] {
                assert_eq!(
                    in_two(state, steps),
                    whole(state, steps),
                    "state {n}, {steps:?}"
                );
            }
        }
    }

    #[test]
    fn the_first_retries_are_silent() {
        let snap = super::tool::tests::snapshot();
        let notice = |level: Level, text: &str| {
            let mut s = AppState::new(&snap, false);
            s.apply(&low_types::Event::Notice {
                level,
                text: text.into(),
            });
            s.cells.pop().unwrap()
        };
        let warn = |text: &str| notice(Level::Warn, text);
        assert!(silent_retry(&warn("overloaded; retrying in 2s (1/3)")));
        assert!(silent_retry(&warn("overloaded; retrying in 4s (2/3)")));
        assert!(!silent_retry(&warn("overloaded; retrying in 8s (3/3)")));
        assert!(!silent_retry(&warn("a warning (1/3)")));
        assert!(!silent_retry(&notice(
            Level::Info,
            "x; retrying in 2s (1/3)"
        )));
    }

    #[test]
    fn following_follows_section_7_6() {
        let view = 600.0;
        let mut f = Follow::new();
        assert!(f.following(), "a session opened afresh follows");
        assert_eq!(f.pill(None), None);
        f.apply(FollowEvent::Grew { by: 40.0 });
        f.place(0.0, view);
        assert!(f.following() && !f.unseen());
        // Any upward scroll stops following at once, even a small one; near the end there
        // is no pill.
        f.apply(up(-3.0, 3.0));
        f.place(3.0, view);
        assert!(!f.following());
        assert_eq!(f.pill(None), None);
        // Far from the end: the pill; new content arrives out of sight, and it says so.
        f.apply(up(-400.0, 403.0));
        f.place(403.0, view);
        assert_eq!(f.pill(None), Some(Pill::Latest));
        f.apply(FollowEvent::Grew { by: 10.0 });
        f.place(413.0, view);
        assert_eq!(f.pill(None), Some(Pill::NewContent));
        // Scrolling down, still far from the end, does not follow; the pill stays.
        f.apply(up(300.0, 113.0));
        f.place(113.0, view);
        assert!(!f.following() && f.shows_pill());
        // Within 24 of the end, it follows again.
        f.apply(up(89.0, 24.0));
        f.place(24.0, view);
        assert!(f.following() && !f.unseen() && !f.shows_pill());
        // An approval waiting below, not wholly in view: the pill says so.
        f.apply(up(-100.0, 100.0));
        f.apply(FollowEvent::Waiting(true));
        f.place(100.0, view);
        let approval = Pending::Approval(low_types::ApprovalRequest {
            id: low_types::RequestId(1),
            call: low_types::ToolCall {
                id: "c".into(),
                name: "edit".into(),
                input: serde_json::json!({}),
            },
            kind: low_types::ToolKind::Edit,
            title: "edit a.rs".into(),
            label: None,
            preview: None,
            preview_kind: low_types::PreviewKind::Diff,
            risk: Vec::new(),
            suggested_rule: None,
            scopes: Vec::new(),
            rules: Vec::new(),
            why: None,
            agent: None,
        });
        assert_eq!(f.pill(Some(&approval)), Some(Pill::Approval));
        let ask = Pending::Ask(low_types::AskRequest {
            id: low_types::RequestId(2),
            question: "?".into(),
            options: Vec::new(),
        });
        assert_eq!(f.pill(Some(&ask)), Some(Pill::Question));
        // The pill, End, or sending a message follows again, and no pill shows during
        // the glide that starts.
        f.apply(FollowEvent::Jump);
        f.place(100.0, view);
        assert!(f.following() && f.gliding());
        assert_eq!(f.pill(Some(&approval)), None);
        f.apply(FollowEvent::Glide(false));
        f.apply(FollowEvent::Waiting(false));
        f.place(0.0, view);
        assert!(!f.gliding() && !f.shows_pill());
        // Content that fits the view follows.
        f.apply(up(-1.0, 1.0));
        f.apply(FollowEvent::Fits);
        assert!(f.following());
    }

    /// `tests/fixtures/ui/follow.json` (plan-frontier 4.2), replayed against [`Follow`] with
    /// the transcript's part played by a small geometry model: following keeps the end in
    /// view unless a glide runs, a bounce moves the offset past the end and back (which
    /// [`scrolled_by`] sees as no scroll), and a glide is the app's own offset change.
    #[test]
    fn the_follow_vectors_hold() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/ui/follow.json"
        );
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let limits = &Tokens::get().limits;
        assert_eq!(
            v["follow_threshold"].as_f64(),
            Some(f64::from(limits.follow_threshold))
        );
        assert_eq!(
            v["pill_distance"].as_f64(),
            Some(f64::from(limits.pill_distance))
        );
        let cases = v["cases"].as_array().unwrap();
        assert!(cases.len() >= 10);
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let view = case["view"].as_f64().unwrap() as f32;
            let mut content = case["content"].as_f64().unwrap() as f32;
            let max = |content: f32| (content - view).max(0.0);
            let mut offset = case["offset"].as_f64().map_or(max(content), |o| o as f32);
            let mut f = Follow::at(content - offset - view, view);
            let check =
                |f: &Follow, offset: f32, content: f32, want: &serde_json::Value, at: &str| {
                    assert_eq!(
                        want["following"].as_bool(),
                        Some(f.following()),
                        "{at}: following"
                    );
                    assert_eq!(want["pill"].as_bool(), Some(f.shows_pill()), "{at}: pill");
                    let from_end = content - offset - view;
                    assert_eq!(
                        want["from_end"].as_f64(),
                        Some(f64::from(from_end)),
                        "{at}: from_end"
                    );
                };
            check(
                &f,
                offset,
                content,
                &case["start"],
                &format!("{name} start"),
            );
            for (i, step) in case["steps"].as_array().unwrap().iter().enumerate() {
                let (kind, arg) = step["event"].as_object().unwrap().iter().next().unwrap();
                let n = arg.as_f64().unwrap_or(0.0) as f32;
                match kind.as_str() {
                    "grow" => {
                        content += n;
                        f.apply(FollowEvent::Grew { by: n });
                        if f.following() && !f.gliding() {
                            offset = max(content);
                        }
                    }
                    "scroll" => {
                        let base = offset;
                        offset = (offset + n).clamp(0.0, max(content));
                        let by = scrolled_by(base, offset, max(content));
                        let from_end = max(content) - offset;
                        f.apply(FollowEvent::Scrolled { by, from_end });
                    }
                    "bounce" => {
                        // Past the end and back: two offset changes egui clamps.
                        let m = max(content);
                        for (base, now) in [(offset, offset + n), (offset + n, offset)] {
                            let by = scrolled_by(base, now, m);
                            if by.abs() > 0.5 {
                                f.apply(FollowEvent::Scrolled {
                                    by,
                                    from_end: m - now,
                                });
                            }
                        }
                    }
                    "pending" => f.apply(FollowEvent::Waiting(
                        arg["below"].as_bool().unwrap() && !arg["in_view"].as_bool().unwrap(),
                    )),
                    "jump" => f.apply(FollowEvent::Jump),
                    "glide" => offset = (offset + n).clamp(0.0, max(content)),
                    "glide_end" => {
                        offset = max(content);
                        f.apply(FollowEvent::Glide(false));
                    }
                    other => panic!("unknown event `{other}`"),
                }
                f.place(content - offset - view, view);
                check(&f, offset, content, step, &format!("{name} step {i}"));
            }
        }
    }
}
