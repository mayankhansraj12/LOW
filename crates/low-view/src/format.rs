//! Words and numbers as the desktop apps print them (ui-spec.md, 7.9), and the texts that
//! follow from a session's state: the chat status line and the context meter (5.18), the
//! composer's placeholder and buttons (5.17), the details of a tool row (5.20) and the line
//! numbers of a diff (5.23). The egui app and the bridge both use these, so the two apps
//! say the same things.

use crate::state::{AppState, Phase};
use crate::tokens::Tokens;
use low_types::{
    ApprovalRequest, ContextMeter, Pending, PreviewKind, ReadProgressInfo, ToolKind, ToolSummary,
    TurnStats,
};

// ---------------------------------------------------------------------------------------
// Numbers

/// Tokens: as they are below 1,000; from 1,000 one decimal and K, without a decimal of 0
/// (`18.2K`, `64K`); from 100,000 no decimal (`128K`).
pub fn tokens(n: impl Into<u64>) -> String {
    let n = n.into();
    if n < 1000 {
        return n.to_string();
    }
    let tenths = (n + 50) / 100;
    if tenths < 1000 {
        return tenths_of(tenths, false) + "K";
    }
    format!("{}K", (n + 500) / 1000)
}

/// A limit of tokens, or a count said beside one: as [`tokens`] below a million, then in
/// millions with one decimal, without a decimal of 0 (`300K`, `1M`, `1.5M`).
pub fn token_limit(n: u64) -> String {
    if n < 1_000_000 {
        return tokens(n);
    }
    tenths_of((n + 50_000) / 100_000, false) + "M"
}

/// Tenths as a number with one decimal, `12.5`; a decimal of 0 is dropped (`12`) unless
/// `keep_zero`.
fn tenths_of(tenths: u64, keep_zero: bool) -> String {
    if tenths.is_multiple_of(10) && !keep_zero {
        (tenths / 10).to_string()
    } else {
        format!("{}.{}", tenths / 10, tenths % 10)
    }
}

/// Half up, to whole units.
fn round(v: f64) -> u64 {
    (v.max(0.0) + 0.5).floor() as u64
}

/// A count with its thousands marked: `1,240`.
pub fn count(n: impl Into<u64>) -> String {
    let digits = n.into().to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(d);
    }
    out
}

/// A speed in tokens a second: `118 tok/s`; one decimal below 20, `12.4 tok/s`.
pub fn speed(tok_per_s: f32) -> String {
    let tenths = round(f64::from(tok_per_s) * 10.0);
    if tenths < 200 {
        format!("{} tok/s", tenths_of(tenths, true))
    } else {
        format!("{} tok/s", round(f64::from(tok_per_s)))
    }
}

/// A size in bytes: from 1 GB in GB with one decimal (`3.4 GB`), else in whole MB
/// (`412 MB`). Units of 1,000, as files and downloads are measured.
pub fn bytes(n: u64) -> String {
    let mb = (n + 500_000) / 1_000_000;
    if mb < 1000 {
        format!("{mb} MB")
    } else {
        format!("{} GB", tenths_of((n + 50_000_000) / 100_000_000, true))
    }
}

/// An amount of memory from MiB: from 1 GB in GB with one decimal (`10.6 GB`), else in
/// whole MB. Units of 1,024, as memory is quoted (and as `low_local::human_mem` prints).
pub fn memory(mib: u64) -> String {
    if mib < 1024 {
        format!("{mib} MB")
    } else {
        format!("{} GB", tenths_of((mib * 10 + 512) / 1024, true))
    }
}

/// `a of b`, with the unit said once when both share it: `2.1 of 3.4 GB`,
/// `412 MB of 3.4 GB`.
fn part_of(part: String, whole: String) -> String {
    match (part.rsplit_once(' '), whole.rsplit_once(' ')) {
        (Some((p, pu)), Some((_, wu))) if pu == wu => format!("{p} of {whole}"),
        _ => format!("{part} of {whole}"),
    }
}

/// Bytes done of a total: `2.1 of 3.4 GB`.
pub fn bytes_of(part: u64, whole: u64) -> String {
    part_of(bytes(part), bytes(whole))
}

/// Memory used of a budget, both in MiB: `7.9 of 10.6 GB`.
pub fn memory_of(part_mib: u64, whole_mib: u64) -> String {
    part_of(memory(part_mib), memory(whole_mib))
}

/// A download's rate in bytes a second: `14 MB/s`.
pub fn bytes_per_sec(n: u64) -> String {
    format!("{}/s", bytes(n))
}

/// A whole percentage, `part` of `whole`, rounded half up; 0 when `whole` is 0.
pub fn percent_value(part: f64, whole: f64) -> u64 {
    if whole <= 0.0 {
        0
    } else {
        round(part * 100.0 / whole)
    }
}

/// `28 %`.
pub fn percent(part: f64, whole: f64) -> String {
    format!("{} %", percent_value(part, whole))
}

/// Money: `$0.042` below one dollar, `$1.37` from one.
pub fn money(usd: f64) -> String {
    let mills = round(usd * 1000.0);
    if mills < 1000 {
        format!("$0.{mills:03}")
    } else {
        // From the mills, so $2.445 (2444.999… in binary) is $2.45, as on the page.
        let cents = (mills + 5) / 10;
        format!("${}.{:02}", cents / 100, cents % 100)
    }
}

// ---------------------------------------------------------------------------------------
// Time

/// Elapsed time, from whole seconds: on a clock below an hour (`0:42`, `12:05`), then in
/// words with the minutes floored (`1 h`, `1 h 2 min`, `62 h 46 min`): a clock with hours
/// reads as a time of day.
pub fn elapsed(secs: f64) -> String {
    let s = secs.max(0.0).floor() as u64;
    if s < 3600 {
        format!("{}:{:02}", s / 60, s % 60)
    } else {
        match (s / 3600, s / 60 % 60) {
            (h, 0) => format!("{h} h"),
            (h, m) => format!("{h} h {m} min"),
        }
    }
}

/// How long something has waited for the user, from the phase's start, in calm words that
/// change once a minute: "just now" under a minute, then "4 min", then as [`elapsed`] from
/// an hour ("1 h 2 min"). A clock that ticks seconds at the user is a nag (bug 5 of the
/// design pass); the Mac's `StatusFormat.waited` is the same.
pub fn waited(secs: f64) -> String {
    let s = if secs.is_finite() {
        secs.clamp(0.0, 1e12).floor() as u64
    } else {
        0
    };
    match s {
        0..60 => "just now".into(),
        60..3600 => format!("{} min", s / 60),
        _ => elapsed(s as f64),
    }
}

/// How long something took, from milliseconds: `3.2 s` below a minute, then `1:05`.
pub fn took(ms: u64) -> String {
    let tenths = (ms + 50) / 100;
    if tenths < 600 {
        format!("{} s", tenths_of(tenths, true))
    } else {
        elapsed(((ms + 500) / 1000) as f64)
    }
}

/// An estimate, rounded so it claims no false precision.
enum Estimate {
    Seconds(u64),
    /// Tenths of a minute, from 1 to 10 minutes.
    TenthsOfMinute(u64),
    Minutes(u64),
    /// Hours and minutes, the minutes to five.
    Hours(u64, u64),
}

fn estimate_of(secs: f64) -> Estimate {
    let s = secs.max(0.0);
    let whole = round(s);
    if whole < 60 {
        return Estimate::Seconds(whole.max(1));
    }
    if whole < 600 {
        return Estimate::TenthsOfMinute(round(s / 6.0));
    }
    let minutes = round(s / 60.0);
    if minutes < 60 {
        return Estimate::Minutes(minutes);
    }
    let fives = round(s / 300.0) * 5;
    Estimate::Hours(fives / 60, fives % 60)
}

/// An estimate of time: `31 s`, `2.5 min`, `14 min`, `1 h 10 min`. Callers put "about"
/// or "~" before it.
pub fn estimate(secs: f64) -> String {
    match estimate_of(secs) {
        Estimate::Seconds(s) => format!("{s} s"),
        Estimate::TenthsOfMinute(t) => format!("{} min", tenths_of(t, false)),
        Estimate::Minutes(m) => format!("{m} min"),
        Estimate::Hours(h, 0) => format!("{h} h"),
        Estimate::Hours(h, m) => format!("{h} h {m} min"),
    }
}

/// The same estimate in words, for screen readers: `31 seconds`, `2.5 minutes`,
/// `1 hour 10 minutes`.
pub fn estimate_spoken(secs: f64) -> String {
    let unit = |n: u64, one: &str| {
        if n == 1 {
            format!("1 {one}")
        } else {
            format!("{n} {one}s")
        }
    };
    match estimate_of(secs) {
        Estimate::Seconds(s) => unit(s, "second"),
        Estimate::TenthsOfMinute(t) if t.is_multiple_of(10) => unit(t / 10, "minute"),
        Estimate::TenthsOfMinute(t) => format!("{} minutes", tenths_of(t, true)),
        Estimate::Minutes(m) => unit(m, "minute"),
        Estimate::Hours(h, 0) => unit(h, "hour"),
        Estimate::Hours(h, m) => format!("{} {}", unit(h, "hour"), unit(m, "minute")),
    }
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The calendar date of a Unix time: (year, month 1-12, day 1-31).
fn civil(unix: i64) -> (i64, usize, u32) {
    let z = unix.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as usize;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// When something last happened, as the sidebar says it (5.13): `now`, `2m`, `18m`,
/// `2h`, `1d`, `3d`, then from a week the date, `12 Nov`, with the year when it is not
/// this year's. Times are Unix seconds; `utc_offset` (seconds east of UTC) puts the date
/// in the user's own day.
pub fn relative(now: i64, then: i64, utc_offset: i32) -> String {
    let ago = now - then;
    match ago {
        ..60 => "now".into(),
        60..3600 => format!("{}m", ago / 60),
        3600..86_400 => format!("{}h", ago / 3600),
        86_400..604_800 => format!("{}d", ago / 86_400),
        _ => {
            let (year, month, day) = civil(then + i64::from(utc_offset));
            let (this_year, _, _) = civil(now + i64::from(utc_offset));
            let date = format!("{day} {}", MONTHS[month - 1]);
            if year == this_year {
                date
            } else {
                format!("{date} {year}")
            }
        }
    }
}

/// What switching a session to a local model costs (ui-spec.md 11.4 D12): it reads the
/// conversation again, `tokens` of it, at `read_tps` when known. "Re-reads 18K tokens ·
/// about 2.5 min"; `None` when there is nothing to read again.
pub fn switch_price(tokens: u32, read_tps: Option<f32>) -> Option<String> {
    if tokens == 0 {
        return None;
    }
    let mut s = format!("Re-reads {} tokens", self::tokens(tokens));
    if let Some(tps) = read_tps.filter(|t| *t > 0.0) {
        s += &format!(" · about {}", estimate(f64::from(tokens) / f64::from(tps)));
    }
    Some(s)
}

// ---------------------------------------------------------------------------------------
// The chat status line (5.18)

/// What a session is doing, as the left side of the chat status line tells it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Activity<'a> {
    /// Idle, and nothing was sent yet (or the last turn's totals are not known).
    Fresh,
    /// Idle after a turn.
    Done(&'a TurnStats),
    /// A local model loads; what it needs of this machine's budget in MiB, when known.
    Loading {
        model: &'a str,
        needs: Option<(u64, u64)>,
    },
    /// A local model reads the prompt.
    Reading(&'a ReadProgressInfo),
    /// A cloud model has the request and has not answered yet.
    Waiting,
    Thinking,
    /// Writing the reply, at this speed when known.
    Writing(Option<f32>),
    /// Running a tool, by the title of its cell (`bash cargo test parser`).
    Tool(&'a str),
    /// A tool waits for the user's decision.
    Approval,
    /// The model asked the user something.
    Question,
    /// The turn waits for a local model another session's turn has (`AppEvent::Queue`):
    /// behind that session's title, and what reading this session's prompt again costs
    /// (tokens, seconds) when the server's cache holds another session's.
    Queued {
        model: &'a str,
        behind: Option<&'a str>,
        reread: Option<(u32, f64)>,
    },
    /// A tool waits for the user's decision, and meanwhile the model serves the session
    /// it was lent to (ui-spec.md 6.8).
    ApprovalLent,
    /// The model sums up the conversation for a new epoch, whatever phase that is in.
    Compacting,
    /// The turn's sub-agents are live (the plan for parallel sub-agents, 4.5): how many
    /// are in each state, and the newest step of the one working when one is.
    Agents {
        counts: low_types::AgentCounts,
        step: Option<&'a str>,
    },
}

impl<'a> Activity<'a> {
    /// What a session's state says it is doing: a local model that loads first, then a
    /// compaction over whatever phase it is in. It cannot know how fast a reply is
    /// written; callers that know use that variant.
    pub fn of(state: &'a AppState) -> Activity<'a> {
        if let Some(l) = &state.loading {
            return Self::Loading {
                model: &l.model,
                needs: l.needed_mib.zip(l.budget_mib),
            };
        }
        if state.compaction.is_some() {
            return Self::Compacting;
        }
        if let Some(agents) = Self::agents(state) {
            return agents;
        }
        match &state.phase {
            Phase::Idle => state.last_turn.as_ref().map_or(Self::Fresh, Self::Done),
            Phase::Reading => state.reading.as_ref().map_or(Self::Waiting, Self::Reading),
            Phase::Thinking => Self::Thinking,
            Phase::Writing => Self::Writing(None),
            Phase::Tool(title) => Self::Tool(title),
            Phase::Waiting => match state.pending.front() {
                Some(Pending::Ask(_)) => Self::Question,
                _ => Self::Approval,
            },
        }
    }

    /// The turn's sub-agents, while one is live and the turn runs its calls or waits only
    /// for their requests (the plan for parallel sub-agents, 4.5): their counts, and the
    /// newest step of the one working when only one works.
    fn agents(state: &'a AppState) -> Option<Activity<'a>> {
        if !state.busy {
            return None;
        }
        let counts = state.agents.counts(state.turn());
        if counts.live() == 0 {
            return None;
        }
        let theirs = state.pending.iter().all(|p| match p {
            Pending::Approval(a) => a.agent.is_some(),
            Pending::Ask(_) => false,
        });
        match state.phase {
            Phase::Tool(_) => {}
            Phase::Waiting if theirs => {}
            _ => return None,
        }
        let step = (counts.working == 1)
            .then(|| {
                state.agents.of_turn(state.turn()).find_map(|e| {
                    let n = &e.node;
                    (n.status == low_types::AgentStatus::Running
                        && n.phase == Some(low_types::AgentPhase::Tool))
                    .then_some(n.step.as_deref())
                    .flatten()
                })
            })
            .flatten();
        Some(Self::Agents { counts, step })
    }
}

/// The glyph before the status line's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineGlyph {
    /// The spinner, 14, in `accent`, stepped `motion.spinner_fps` times a second.
    Spinner,
    /// The spinner stepped `motion.spinner_fps_reading` times a second.
    SpinnerReading,
    /// `diamond_filled` in `warning`.
    Approval,
    /// `diamond_dot` in `warning`.
    Question,
    /// `clock` in `text_muted`: queued for a local model.
    Clock,
}

/// The left side of the chat status line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusLine {
    pub glyph: Option<LineGlyph>,
    /// Drawn in `text`.
    pub text: String,
    /// Drawn after it in `text_muted`; it starts with " · " when there is text before it.
    pub detail: String,
    /// The turn can be stopped: the line ends with the keycap Esc and "stops".
    pub stops: bool,
}

impl StatusLine {
    /// The line as one string: the status element's accessible name.
    pub fn spoken(&self) -> String {
        format!("{}{}", self.text, self.detail)
    }
}

/// The totals of a turn: `0:42 · input 8.1K · output 412 · 97 % cached`.
pub fn turn_summary(stats: &TurnStats) -> String {
    format!(
        "{} · {}",
        elapsed(stats.wall_ms as f64 / 1000.0),
        turn_tokens(stats)
    )
}

/// A turn's tokens: `input 8.1K · output 412 · 97 % cached`. The cached share is the
/// turn's `cached_pct` (worked out from its usage for an older engine), left out when
/// nothing was cached and the engine did not say.
pub fn turn_tokens(stats: &TurnStats) -> String {
    let mut s = format!(
        "input {} · output {}",
        tokens(stats.usage.prompt_total()),
        tokens(stats.usage.output)
    );
    let pct = stats.cached_pct.or_else(|| {
        (stats.usage.cache_read > 0)
            .then(|| stats.usage.cached_pct())
            .flatten()
    });
    if let Some(pct) = pct {
        s += &format!(" · {pct} % cached");
    }
    s
}

/// The foot under a turn's last reply: its totals, then its cost when it had one,
/// `0:42 · input 8.1K · output 412 · 97 % cached · $0.042`.
pub fn turn_foot(stats: &TurnStats) -> String {
    let mut s = turn_summary(stats);
    if let Some(cost) = stats.cost_usd.filter(|c| *c > 0.0) {
        s += &format!(" · {}", money(cost));
    }
    s
}

/// A local model's last speeds as the status line says them: `input 118 tok/s · output
/// 12.4 tok/s`; `None` when neither is known.
pub fn speeds(input_tps: Option<f32>, output_tps: Option<f32>) -> Option<String> {
    let parts: Vec<String> = [("input", input_tps), ("output", output_tps)]
        .into_iter()
        .filter_map(|(w, t)| t.filter(|t| *t > 0.0).map(|t| format!("{w} {}", speed(t))))
        .collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// A local model's last speeds as the Model tab and the model cards list them: `("Input",
/// "118 tok/s")`, `("Output", "12.4 tok/s")`.
pub fn speed_facts(input_tps: Option<f32>, output_tps: Option<f32>) -> Vec<(&'static str, String)> {
    [("Input", input_tps), ("Output", output_tps)]
        .into_iter()
        .filter_map(|(w, t)| t.filter(|t| *t > 0.0).map(|t| (w, speed(t))))
        .collect()
}

/// A session's tokens as the Model tab lists them: "Input tokens" with the part the cache
/// served (`49.8K · 48K cached`), "Output tokens", then "Cache writes" and "Reasoning
/// tokens" when there are some.
pub fn token_facts(u: &low_types::Usage) -> Vec<(&'static str, String)> {
    let mut rows = vec![
        (
            "Input tokens",
            format!(
                "{} · {} cached",
                tokens(u.prompt_total()),
                tokens(u.cache_read)
            ),
        ),
        ("Output tokens", tokens(u.output)),
    ];
    if u.cache_write > 0 {
        rows.push(("Cache writes", tokens(u.cache_write)));
    } else if u.cache_write_reported == Some(false) {
        rows.push(("Cache writes", UNKNOWN.into()));
    }
    if let Some(r) = u.reasoning.filter(|r| *r > 0) {
        rows.push(("Reasoning tokens", tokens(r)));
    }
    rows
}

/// What a figure reads when nobody knows it: a model's state the host does not report, a
/// cache write the route does not count. Never 0, never "Stopped".
pub const UNKNOWN: &str = "—";

/// A count of cache writes: "—" when the route does not report them (`Some(false)`), so
/// a 0 is not read as none.
pub fn cache_writes(u: &low_types::Usage) -> String {
    if u.cache_write == 0 && u.cache_write_reported == Some(false) {
        UNKNOWN.into()
    } else {
        tokens(u.cache_write)
    }
}

/// The words of a queued message's button that steers the running turn with it.
pub const SEND_NOW: &str = "Send now";

/// The words after a figure divided by turns ("4.2K per turn").
pub const PER_TURN: &str = "per turn";

/// `tokens` over `turns` turns, "4.2K per turn"; `None` without turns.
pub fn per_turn(total: u64, turns: Option<u64>) -> Option<String> {
    let turns = turns.filter(|t| *t > 0)?;
    Some(format!("{} {PER_TURN}", tokens(total / turns)))
}

/// What a load stage is doing, in the words after the model's name.
pub fn load_stage_words(stage: low_types::LoadStage) -> &'static str {
    use low_types::LoadStage as S;
    match stage {
        S::Start => "starting the server",
        S::Read => "reading the model",
        S::Weights => "loading the weights",
        S::Setup => "setting up the model",
        S::Warm => "warming up",
    }
}

/// An idle session's local model that has no server yet: it loads when a message needs
/// it, never before (the Mac app's new session says "The model loads when you send your
/// first message.").
pub const NOT_LOADED: &str = "Not loaded · the model loads when you send a message";

/// The load sequence's words (ui-spec.md 5.10): "Loading bonsai-2.5-27b · about 9 s left"
/// when the host knows the time left, else the stage and the time so far ("Loading
/// bonsai-2.5-27b · reading the model · 3 s"), else only the time so far. `elapsed_secs`
/// counts from the load's start. `tests/fixtures/ui/load-format.json` has the cases.
pub fn load_line(
    model: &str,
    stage: Option<low_types::LoadStage>,
    eta_ms: Option<u64>,
    elapsed_secs: f64,
) -> String {
    if let Some(ms) = eta_ms {
        return format!(
            "Loading {model} · about {} left",
            estimate(ms as f64 / 1000.0)
        );
    }
    let so_far = estimate(elapsed_secs.max(0.0));
    match stage {
        Some(st) => format!("Loading {model} · {} · {so_far}", load_stage_words(st)),
        None => format!("Loading {model} · {so_far}"),
    }
}

/// The status line for an activity, `elapsed` seconds after it began (`phase_since`).
pub fn status_line(activity: Activity<'_>, elapsed_secs: f64) -> StatusLine {
    let clock = format!(" · {}", elapsed(elapsed_secs));
    let line = |glyph, text: String, detail: String, stops| StatusLine {
        glyph,
        text,
        detail,
        stops,
    };
    let spin = Some(LineGlyph::Spinner);
    match activity {
        Activity::Fresh => line(
            None,
            String::new(),
            "Enter to send · Shift+Enter for a new line · / for commands · @ for files".into(),
            false,
        ),
        Activity::Done(stats) => line(
            None,
            String::new(),
            format!("Last turn {}", turn_summary(stats)),
            false,
        ),
        Activity::Loading { model, needs } => line(
            spin,
            format!("Loading {model}"),
            needs.map_or(String::new(), |(need, budget)| {
                format!(" · needs {}", memory_of(need, budget))
            }),
            true,
        ),
        Activity::Reading(r) => {
            let mut detail = String::new();
            if r.tok_per_s > 0.0 {
                detail += &format!(" · {}", speed(r.tok_per_s));
                if r.total > r.processed {
                    let left = f64::from(r.total - r.processed) / f64::from(r.tok_per_s);
                    detail += &format!(" · about {} left", estimate(left));
                }
            }
            line(
                Some(LineGlyph::SpinnerReading),
                format!("Reading {} of {} tok", tokens(r.processed), tokens(r.total)),
                detail,
                true,
            )
        }
        Activity::Waiting => line(spin, "Waiting for the model".into(), clock, true),
        Activity::Thinking => line(spin, "Thinking".into(), clock, true),
        Activity::Writing(tps) => {
            let rate = tps.map_or(String::new(), |t| format!(" · {}", speed(t)));
            line(spin, "Writing".into(), clock + &rate, true)
        }
        // A web search the provider runs: its row says what it searches.
        Activity::Tool(title)
            if title.trim() == crate::search::VERB
                || title
                    .trim()
                    .starts_with(&format!("{} ", crate::search::VERB)) =>
        {
            line(spin, crate::search::SEARCHING.into(), clock, true)
        }
        Activity::Tool(title) => {
            // A command is named by itself; other tools by their whole title.
            let what = match title.trim().split_once(' ') {
                Some(("bash", command)) => command.trim(),
                _ => title.trim(),
            };
            line(spin, format!("Running {what}"), clock, true)
        }
        Activity::Approval => line(
            Some(LineGlyph::Approval),
            "Waiting for your approval".into(),
            format!(" · {}", waited(elapsed_secs)),
            false,
        ),
        Activity::Question => line(
            Some(LineGlyph::Question),
            "Waiting for your answer".into(),
            String::new(),
            false,
        ),
        Activity::Queued {
            model,
            behind,
            reread,
        } => {
            let mut detail = String::new();
            if let Some(t) = behind {
                detail += &format!(" · behind \"{t}\"");
            }
            if let Some((n, secs)) = reread {
                detail += &format!(" · will re-read {} tok", tokens(n));
                if secs > 0.0 {
                    detail += &format!(", about {}", estimate(secs));
                }
            }
            line(
                Some(LineGlyph::Clock),
                format!("Queued for {model}"),
                detail,
                true,
            )
        }
        Activity::ApprovalLent => line(
            Some(LineGlyph::Approval),
            "Waiting for your approval".into(),
            " · the model is serving another session".into(),
            false,
        ),
        Activity::Compacting => line(spin, "Compacting".into(), clock, true),
        Activity::Agents { counts, step } => {
            let waits = counts.waiting > 0;
            let glyph = if waits {
                Some(LineGlyph::Approval)
            } else {
                spin
            };
            let (text, then) = crate::agents::status_words(&counts, step).unwrap_or_else(|| {
                (
                    counts.working_words().unwrap_or_else(|| "Waiting".into()),
                    String::new(),
                )
            });
            let mut detail = if then.is_empty() {
                String::new()
            } else {
                format!(" · {then}")
            };
            if waits {
                // No clock while someone waits; a wait for the only one says how long.
                if counts.live() == counts.waiting {
                    detail += &format!(" · {}", waited(elapsed_secs));
                }
            } else {
                detail += &clock;
            }
            line(glyph, text, detail, !waits)
        }
    }
}

// ---------------------------------------------------------------------------------------
// The context meter (5.18)

/// How full the context is: the meter's colour and cue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeterState {
    /// Below `warn_at`: `meter_ok`.
    Ok,
    /// From `warn_at`: `meter_warn`, an `alert` glyph in `warning`, the label in `text`.
    Warning,
    /// From `compact_at`: `meter_crit`, an `alert` glyph in `error`, the label in `text`.
    Critical,
}

/// The state of a meter. A mark of 0 is not known and never reached.
pub fn meter_state(m: &ContextMeter) -> MeterState {
    if m.compact_at > 0 && m.used >= m.compact_at {
        MeterState::Critical
    } else if m.warn_at > 0 && m.used >= m.warn_at {
        MeterState::Warning
    } else {
        MeterState::Ok
    }
}

/// What the context meter shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Meter {
    pub state: MeterState,
    /// The bar's fill: `used / window`, 0 to 1.
    pub fill: f32,
    /// Where the 1 pt marks go, as fractions of the bar, when known.
    pub warn_mark: Option<f32>,
    pub compact_mark: Option<f32>,
    /// `18.2K / 64K · re-read ~2.5 min`.
    pub label: String,
    /// The accessible value: `28 percent used, 18.2K of 64K tokens, re-reading takes about
    /// 2.5 minutes`.
    pub spoken: String,
}

/// The meter of a context. `local`: the model runs on this computer, so re-reading the
/// context is a cost worth stating. `auto_compact`: `context.auto_compact` is on.
pub fn meter(m: &ContextMeter, local: bool, auto_compact: bool) -> Meter {
    let state = meter_state(m);
    let frac = |n: u32| (m.window > 0).then(|| (n as f32 / m.window as f32).clamp(0.0, 1.0));
    let (used, window) = (tokens(m.used), tokens(m.window));
    let reread = (local && m.read_tps > 0.0 && m.full_reread_secs > 0.0)
        .then(|| f64::from(m.full_reread_secs));
    let (extra, extra_spoken) = match state {
        MeterState::Ok => match reread {
            Some(s) => (
                format!(" · re-read ~{}", estimate(s)),
                format!(", re-reading takes about {}", estimate_spoken(s)),
            ),
            None => (String::new(), String::new()),
        },
        MeterState::Warning => (
            format!(" · compacts at {}", tokens(m.compact_at)),
            format!(", compacts at {}", tokens(m.compact_at)),
        ),
        MeterState::Critical => {
            let next = if auto_compact {
                "compacting next turn"
            } else {
                "compact now"
            };
            (format!(" · {next}"), format!(", {next}"))
        }
    };
    let pct = percent_value(f64::from(m.used), f64::from(m.window));
    Meter {
        state,
        fill: frac(m.used).unwrap_or(0.0),
        warn_mark: frac(m.warn_at).filter(|_| m.warn_at > 0),
        compact_mark: frac(m.compact_at).filter(|_| m.compact_at > 0),
        label: format!("{used} / {window}{extra}"),
        spoken: format!("{pct} percent used, {used} of {window} tokens{extra_spoken}"),
    }
}

// ---------------------------------------------------------------------------------------
// The composer (5.17)

/// What the composer is for at the moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ComposerState<'a> {
    /// The session has no turns yet.
    pub new_session: bool,
    /// A turn is running.
    pub running: bool,
    /// The model asked a question that waits for an answer.
    pub question: bool,
    /// The permission mode is Plan.
    pub plan_mode: bool,
    /// Why the composer cannot be used now ("Set up a model to start"): no model, the
    /// engine is down, or the session is open elsewhere.
    pub disabled: Option<&'a str>,
    /// What is typed.
    pub text: &'a str,
}

/// The Send button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SendButton {
    pub enabled: bool,
    /// Its accessible name: "Send", or "Remember" for a `# ` note.
    pub name: &'static str,
    pub tooltip: &'static str,
}

/// The composer's placeholder and buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComposerView<'a> {
    /// In `text_muted`; it says what Enter will do.
    pub placeholder: &'a str,
    /// The box takes text.
    pub enabled: bool,
    /// The Stop button shows.
    pub stop: bool,
    pub send: Option<SendButton>,
    /// The status line shows this instead of its own text ("Enter saves this line to
    /// LOW.md").
    pub hint: Option<&'static str>,
}

/// The placeholder and buttons of 5.17 for a situation. When several hold, a disabled
/// composer wins, then a question, a running turn, Plan mode, a new session.
pub fn composer<'a>(s: &ComposerState<'a>) -> ComposerView<'a> {
    let placeholder = match s.disabled {
        Some(reason) => reason,
        None if s.question => "Type your answer",
        None if s.running => "Add a message: it is sent when this turn ends",
        None if s.plan_mode => "Describe what to plan. Nothing is changed in this mode.",
        None if s.new_session => "Ask LOW to explain, change or run something",
        None => "Reply, or type / for commands and @ for files",
    };
    let enabled = s.disabled.is_none();
    let has_text = !s.text.trim().is_empty();
    let note = s.text.starts_with("# ") && has_text;
    let name = if note { "Remember" } else { "Send" };
    let send = match (s.running, has_text) {
        (true, false) => None,
        (true, true) => Some(SendButton {
            enabled,
            name,
            tooltip: "Send when this turn ends",
        }),
        (false, _) => Some(SendButton {
            enabled: enabled && has_text,
            name,
            tooltip: name,
        }),
    };
    ComposerView {
        placeholder,
        enabled,
        stop: s.running && enabled,
        send,
        hint: (note && enabled).then_some("Enter saves this line to LOW.md"),
    }
}

// ---------------------------------------------------------------------------------------
// Tool rows (5.20)

/// The details of a finished tool: its summary's `detail`, its tokens when above 0
/// (`1.4K tok`), its time from 1 s (`3.2 s`), `capped` when its output was cut, and
/// "allowed by mode" when Allow everything let it through, joined by " · ".
pub fn tool_details(summary: &ToolSummary) -> String {
    details(summary, true)
}

/// What a tool row says, last and in its quiet details, when Allow everything let the call
/// through where the default mode would have asked ([`ToolSummary::allowed_by_mode`]).
pub const ALLOWED_BY_MODE: &str = "allowed by mode";

/// The details of a finished `task` row: what its summary says (`12 steps · 48K tokens`)
/// and how long it took, without the tokens its report added, which would read as a
/// second count.
pub fn task_details(summary: &ToolSummary) -> String {
    details(summary, false)
}

fn details(summary: &ToolSummary, with_tokens: bool) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(d) = summary.detail.as_deref().filter(|d| !d.is_empty()) {
        parts.push(d.to_string());
    }
    if with_tokens && summary.tokens > 0 {
        parts.push(format!("{} tok", tokens(summary.tokens)));
    }
    if summary.elapsed_ms >= 1000 {
        parts.push(took(summary.elapsed_ms));
    }
    if summary.spilled.is_some() {
        parts.push("capped".into());
    }
    if summary.allowed_by_mode {
        parts.push(ALLOWED_BY_MODE.into());
    }
    parts.join(" · ")
}

// ---------------------------------------------------------------------------------------
// Approvals (5.21)

/// The line above an approval's title when a sub-agent asks: "From the sub-agent: Find
/// the parser".
pub fn approval_from(r: &ApprovalRequest) -> Option<String> {
    r.agent
        .as_deref()
        .map(|a| format!("From the sub-agent: {}", a.trim()))
}

/// An approval's question in the model's words, from the call's label: "Run the parser
/// tests?". `None` without a label (the card asks from the title instead).
pub fn label_question(label: Option<&str>) -> Option<String> {
    let l = label?.trim().trim_end_matches(['.', '?', ':']).trim_end();
    (!l.is_empty()).then(|| format!("{l}?"))
}

/// The server of an MCP tool's call from its title, `mcp <server>:<tool>`.
pub fn mcp_server(title: &str) -> Option<&str> {
    let rest = title.trim().strip_prefix("mcp ")?;
    let server = rest.split_once(':').map_or(rest, |(s, _)| s).trim();
    (!server.is_empty()).then_some(server)
}

/// The heading of an approval card of an MCP tool's call: "MCP tool · github".
pub fn approval_heading(r: &ApprovalRequest) -> Option<String> {
    if r.kind != ToolKind::Mcp {
        return None;
    }
    mcp_server(&r.title).map(|s| format!("MCP tool · {s}"))
}

/// What an approval card previews: the request's preview, or for an MCP tool's call
/// without one, its arguments.
pub fn approval_preview(r: &ApprovalRequest) -> Option<(PreviewKind, String)> {
    if let Some(p) = r.preview.as_deref().filter(|p| !p.trim().is_empty()) {
        return Some((r.preview_kind, p.to_string()));
    }
    if r.kind == ToolKind::Mcp {
        let args = serde_json::to_string_pretty(&r.call.input).ok()?;
        return (args != "{}" && args != "null").then_some((PreviewKind::Text, args));
    }
    None
}

/// What an approval's "for this session" choice grants, in words, when its rules say more
/// than a pattern of the tool: commands that may run outside the sandbox
/// (`bash-outside(npm install*)`), one exact command line (`bash-exact(…)`), a folder or
/// file to read (`read(/srv/data/**)`). Split around the pattern or path, which the app
/// sets in the code font: `("Allow", "npm install", "outside the sandbox for this
/// session")`. `None` for any other rules: the caller says "Allow <pattern> for this
/// session" itself.
pub fn session_grant(rules: &[String]) -> Option<(String, String, String)> {
    use crate::words::{GRANT_EXACT, GRANT_OUTSIDE, GRANT_OUTSIDE_EXACT, GRANT_READ};
    let (mut outside, mut reads, mut exact) = (Vec::new(), Vec::new(), false);
    for rule in rules {
        let (tool, inner) = rule.split_once('(')?;
        let inner = inner.strip_suffix(')')?.trim();
        match tool.trim() {
            "bash-outside" => outside.push(inner.trim_end_matches('*').trim_end()),
            "bash-exact" => exact = true,
            "read" => reads.push(inner.strip_suffix("/**").unwrap_or(inner)),
            _ => return None,
        }
    }
    // Around `{name}` in `template`: the words before, `value`, the words after.
    let split = |template: &str, name: &str, value: String| {
        let (lead, trail) = template.split_once(name).unwrap_or((template, ""));
        (
            lead.trim_end().to_string(),
            value,
            trail.trim_start().to_string(),
        )
    };
    match (outside.is_empty(), reads.is_empty(), exact) {
        (true, false, false) => Some(split(GRANT_READ, "{path}", reads.join(", "))),
        (false, true, false) => Some(split(GRANT_OUTSIDE, "{pattern}", outside.join(", "))),
        (false, true, true) => Some(split(GRANT_OUTSIDE_EXACT, "{pattern}", outside.join(", "))),
        (true, true, true) => Some((GRANT_EXACT.to_string(), String::new(), String::new())),
        _ => None,
    }
}

/// [`session_grant`] as one line: "Allow npm install outside the sandbox for this session".
pub fn session_grant_line(rules: &[String]) -> Option<String> {
    let (lead, mono, trail) = session_grant(rules)?;
    Some(
        [lead, mono, trail]
            .into_iter()
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" "),
    )
}

// ---------------------------------------------------------------------------------------
// Diffs (5.23)

/// What a line of a diff view is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffKind {
    /// `@@ -40,8 +40,10 @@ impl Lexer {`, drawn whole on the `hover` layer.
    Hunk,
    Context,
    Added,
    Removed,
    /// "No newline at end of file", in `text_muted` italic.
    NoNewline,
}

/// One line of a diff view with its numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiffLine<'a> {
    pub kind: DiffKind,
    /// Its number before the change: context and removed lines.
    pub old: Option<u32>,
    /// Its number after the change: context and added lines.
    pub new: Option<u32>,
    /// The line without its marker; a hunk header whole; the note of `NoNewline`.
    pub text: &'a str,
}

impl DiffLine<'_> {
    /// The number of the one-column form: the new number, or the old one on removed lines.
    pub fn number(&self) -> Option<u32> {
        self.new.or(self.old)
    }
}

/// Whether a diff view this wide has one number column (`layout.diff_one_number_below`).
pub fn diff_one_column(width: f32) -> bool {
    width < Tokens::get().layout.diff_one_number_below
}

/// `-a[,b] +c[,d]` of a hunk header: starts and counts.
fn hunk_header(line: &str) -> Option<[u32; 4]> {
    let ranges = line.strip_prefix("@@ -")?.split_once(" @@")?.0;
    let (old, new) = ranges.split_once(" +")?;
    let range = |r: &str| -> Option<(u32, u32)> {
        match r.split_once(',') {
            Some((start, n)) => Some((start.parse().ok()?, n.parse().ok()?)),
            None => Some((r.parse().ok()?, 1)),
        }
    };
    let ((a, b), (c, d)) = (range(old)?, range(new)?);
    Some([a, b, c, d])
}

/// The lines of a unified diff, numbered from its hunk headers. File headers (`diff`,
/// `index`, `---`, `+++`) are left out: the path is in the view's own header.
pub fn diff_lines(unified: &str) -> Vec<DiffLine<'_>> {
    let mut out = Vec::new();
    let (mut old, mut new, mut old_left, mut new_left) = (0, 0, 0, 0);
    let mut in_hunk = false;
    for line in unified.lines() {
        if let Some([a, b, c, d]) = hunk_header(line) {
            (old, old_left, new, new_left) = (a, b, c, d);
            in_hunk = true;
            out.push(DiffLine {
                kind: DiffKind::Hunk,
                old: None,
                new: None,
                text: line,
            });
            continue;
        }
        if !in_hunk {
            continue;
        }
        if let Some(note) = line.strip_prefix('\\') {
            out.push(DiffLine {
                kind: DiffKind::NoNewline,
                old: None,
                new: None,
                text: note.trim(),
            });
            continue;
        }
        if old_left == 0 && new_left == 0 {
            // The hunk is complete: what follows is the next file's header.
            in_hunk = false;
            continue;
        }
        let body = line.get(1..).unwrap_or("");
        let (kind, o, n) = match line.as_bytes().first() {
            Some(b'+') => {
                new_left -= new_left.min(1);
                new += 1;
                (DiffKind::Added, None, Some(new - 1))
            }
            Some(b'-') => {
                old_left -= old_left.min(1);
                old += 1;
                (DiffKind::Removed, Some(old - 1), None)
            }
            Some(b' ') | None => {
                (old_left, new_left) = (old_left.saturating_sub(1), new_left.saturating_sub(1));
                (old, new) = (old + 1, new + 1);
                (DiffKind::Context, Some(old - 1), Some(new - 1))
            }
            Some(_) => {
                in_hunk = false;
                continue;
            }
        };
        out.push(DiffLine {
            kind,
            old: o,
            new: n,
            text: body,
        });
    }
    out
}

/// The diff is of a binary file: the view says "Binary file changed".
pub fn diff_is_binary(unified: &str) -> bool {
    unified
        .lines()
        .take_while(|l| !l.starts_with("@@"))
        .any(|l| l.starts_with("Binary files ") || l.starts_with("GIT binary patch"))
}

// ---------------------------------------------------------------------------------------
// Code laid out for a width (ui-spec.md 5.23)
//
// Both apps break a diff line at the same column: `tests/fixtures/ui/diff-wrap.json` and
// `diff-words.json` pin these, and `LowModels/Inspector/DiffWrap.swift` and
// `DiffWords.swift` are their ports. Offsets are UTF-8 byte offsets; widths are columns
// of the code font's advance.

/// The columns a tab takes.
pub const TAB_COLS: u16 = 4;
/// Shared indentation is trimmed only when it is at least this many columns.
pub const TRIM_MIN: u16 = 4;
/// Continuation rows start this many columns deeper than the line's own indent.
pub const HANG: u16 = 4;

/// Characters that take no column: combining marks, zero-width spaces and joiners,
/// variation selectors. Inclusive ranges of scalar values.
pub const ZERO_WIDTH: [(u32, u32); 14] = [
    (0x0300, 0x036F),
    (0x0483, 0x0489),
    (0x0591, 0x05BD),
    (0x0610, 0x061A),
    (0x064B, 0x065F),
    (0x0E31, 0x0E31),
    (0x0E34, 0x0E3A),
    (0x1AB0, 0x1AFF),
    (0x1DC0, 0x1DFF),
    (0x200B, 0x200F),
    (0x20D0, 0x20FF),
    (0xFE00, 0xFE0F),
    (0xFE20, 0xFE2F),
    (0xE0100, 0xE01EF),
];

/// Characters that take two columns: East Asian wide and fullwidth, and the emoji blocks.
pub const WIDE: [(u32, u32); 15] = [
    (0x1100, 0x115F),
    (0x2E80, 0x303E),
    (0x3041, 0x33FF),
    (0x3400, 0x4DBF),
    (0x4E00, 0x9FFF),
    (0xA000, 0xA4CF),
    (0xAC00, 0xD7A3),
    (0xF900, 0xFAFF),
    (0xFE30, 0xFE4F),
    (0xFF00, 0xFF60),
    (0xFFE0, 0xFFE6),
    (0x1F300, 0x1F64F),
    (0x1F900, 0x1F9FF),
    (0x20000, 0x2FFFD),
    (0x30000, 0x3FFFD),
];

/// The columns a character takes, as on the terminal grid: a tab [`TAB_COLS`], a
/// [`ZERO_WIDTH`] character 0, a [`WIDE`] one 2, anything else 1.
pub fn cell_width(c: char) -> u16 {
    if c == '\t' {
        return TAB_COLS;
    }
    let u = u32::from(c);
    let within = |table: &[(u32, u32)]| table.iter().any(|&(a, b)| (a..=b).contains(&u));
    if within(&ZERO_WIDTH) {
        0
    } else if within(&WIDE) {
        2
    } else {
        1
    }
}

/// The columns `text` takes.
pub fn text_width(text: &str) -> u16 {
    text.chars()
        .fold(0u16, |n, c| n.saturating_add(cell_width(c)))
}

/// The columns of a line's leading spaces and tabs.
fn indent_of(line: &str) -> u16 {
    text_width(&line[..line.len() - line.trim_start_matches([' ', '\t']).len()])
}

/// The shared indentation to trim from a hunk's lines at a narrow width: the smallest
/// leading white space of its lines that are not blank, in columns, when it is at least
/// [`TRIM_MIN`]; else 0. The lines are the code only, without the `+`, `-` or space of the
/// diff.
pub fn common_indent<'a>(lines: impl IntoIterator<Item = &'a str>) -> u16 {
    let least = lines
        .into_iter()
        .filter(|l| !l.trim().is_empty())
        .map(indent_of)
        .min()
        .unwrap_or(0);
    if least >= TRIM_MIN { least } else { 0 }
}

/// One visual row of a wrapped line: the bytes `start..end` of the line, drawn `indent`
/// columns into the code column. `cut`: the line goes on past this, its last row ([`wrap_code`]'s
/// `max_rows`), which ends in "…".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WrapRow {
    pub start: usize,
    pub end: usize,
    pub indent: u16,
    pub cut: bool,
}

/// A line of code as rows of at most `cols` columns (ui-spec.md 5.23), after `trim`
/// columns of its leading white space are taken off ([`common_indent`]):
///
/// - The first row starts after the trim, with the rest of the line's own indent (`lead`)
///   drawn as it is, at indent 0. Continuation rows are drawn at `hang = min(lead + 4,
///   cols / 2)`, so each holds `cols - hang` columns.
/// - A row ends at the last break point at or before its limit: after white space, after
///   one of `, ; ( [ {`, or before a `.` that a letter or `_` follows. A break point in the
///   first third of the row (its columns × 3 < its limit) is ignored. With none, the row
///   breaks hard at the limit, and always holds at least one character.
/// - White space at a break is not drawn: a row's end leaves it out and the next row
///   starts after it.
/// - At most `max_rows` rows (at least 1). When the line needs more, the last one holds
///   at most its limit less one column, for the "…", and is `cut`.
///
/// A blank line, or one that fits, is one row.
pub fn wrap_code(text: &str, cols: u16, trim: u16, max_rows: u8) -> Vec<WrapRow> {
    let cols = cols.max(1);
    let max_rows = usize::from(max_rows.max(1));
    let mut start = 0;
    let mut trimmed = 0u16;
    for (i, c) in text.char_indices() {
        if !matches!(c, ' ' | '\t') || trimmed + cell_width(c) > trim {
            break;
        }
        trimmed += cell_width(c);
        start = i + c.len_utf8();
    }
    let lead = indent_of(&text[start..]);
    let hang = (lead + HANG).min(cols / 2);
    let mut rows = Vec::new();
    let mut pos = start;
    loop {
        let indent = if rows.is_empty() { 0 } else { hang };
        let limit = cols - indent;
        let rest = &text[pos..];
        let drawn = rest.trim_end_matches([' ', '\t']);
        if text_width(drawn) <= limit {
            rows.push(WrapRow {
                start: pos,
                end: pos + drawn.len(),
                indent,
                cut: false,
            });
            return rows;
        }
        if rows.len() + 1 == max_rows {
            let end = pos + hard_fit(rest, limit.saturating_sub(1).max(1));
            let end = pos + text[pos..end].trim_end_matches([' ', '\t']).len();
            rows.push(WrapRow {
                start: pos,
                end,
                indent,
                cut: true,
            });
            return rows;
        }
        let at = pos + break_at(rest, limit);
        let end = pos + text[pos..at].trim_end_matches([' ', '\t']).len();
        rows.push(WrapRow {
            start: pos,
            end,
            indent,
            cut: false,
        });
        pos = at + (text[at..].len() - text[at..].trim_start_matches([' ', '\t']).len());
        if pos >= text.len() {
            return rows;
        }
    }
}

/// The bytes of the longest start of `text` that fits in `limit` columns; at least one
/// character.
fn hard_fit(text: &str, limit: u16) -> usize {
    let mut col = 0u16;
    for (i, c) in text.char_indices() {
        let w = cell_width(c);
        if col + w > limit {
            return if i == 0 { c.len_utf8() } else { i };
        }
        col += w;
    }
    text.len()
}

/// Where a row of `text` that does not fit in `limit` columns ends: its last break point,
/// else [`hard_fit`]. A byte offset into `text`, past any white space the row ends with.
fn break_at(text: &str, limit: u16) -> usize {
    let ok = |drawn: u16| drawn <= limit && u32::from(drawn) * 3 >= u32::from(limit);
    let mut best = None;
    let mut col = 0u16;
    // The columns up to the end of the last character that is not white space.
    let mut drawn = 0u16;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if drawn > limit {
            break;
        }
        let next = chars.peek().map(|&(_, n)| n);
        if c == '.' && i > 0 && next.is_some_and(|n| n.is_alphabetic() || n == '_') && ok(col) {
            best = Some(i);
        }
        col += cell_width(c);
        if matches!(c, ' ' | '\t') {
            if ok(drawn) {
                best = Some(i + c.len_utf8());
            }
            continue;
        }
        drawn = col;
        if matches!(c, ',' | ';' | '(' | '[' | '{') && ok(drawn) {
            best = Some(i + c.len_utf8());
        }
    }
    best.unwrap_or_else(|| hard_fit(text, limit))
}

/// The most tokens a pair of lines may have, multiplied, for [`word_marks`] to compare
/// them; longer pairs get no marks.
pub const WORD_MARKS_MAX_CELLS: usize = 65_536;

/// A line's tokens for [`word_marks`]: runs of `[A-Za-z0-9_]`, runs of white space, and
/// every other character alone. Byte ranges.
pub fn word_tokens(line: &str) -> Vec<std::ops::Range<usize>> {
    #[derive(PartialEq)]
    enum K {
        Word,
        Space,
        Other,
    }
    let kind = |c: char| {
        if c.is_ascii_alphanumeric() || c == '_' {
            K::Word
        } else if c.is_whitespace() {
            K::Space
        } else {
            K::Other
        }
    };
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    let mut last: Option<K> = None;
    for (i, c) in line.char_indices() {
        let k = kind(c);
        let joins = k != K::Other && last.as_ref() == Some(&k);
        match out.last_mut() {
            Some(r) if joins => r.end = i + c.len_utf8(),
            _ => out.push(i..i + c.len_utf8()),
        }
        last = Some(k);
    }
    out
}

/// The changed words of a removed line and the added line it pairs with (ui-spec.md 5.23):
/// byte ranges of `old`, then of `new`, drawn with `diff_del_word` and `diff_add_word`.
///
/// The lines' [`word_tokens`] are compared by longest common subsequence; a run of tokens
/// on one side that is not in it is a mark, without the white space at its ends, and a run
/// of only white space is none. Ties go the same way in both apps: from the start, equal
/// tokens match; else the old token is left out when that keeps the longest subsequence as
/// long, else the new one. No marks at all when more than 60 % of either line's
/// characters that are not white space changed (the whole line is then the change), when
/// nothing changed, or when the lines are longer than [`WORD_MARKS_MAX_CELLS`] allows.
pub fn word_marks(
    old: &str,
    new: &str,
) -> (Vec<std::ops::Range<usize>>, Vec<std::ops::Range<usize>>) {
    let (a, b) = (word_tokens(old), word_tokens(new));
    let none = (Vec::new(), Vec::new());
    if a.len().saturating_mul(b.len()) > WORD_MARKS_MAX_CELLS {
        return none;
    }
    let (n, m) = (a.len(), b.len());
    // lcs[i][j]: the longest common subsequence of a[i..] and b[j..].
    let mut lcs = vec![0u16; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[at(i, j)] = if old[a[i].clone()] == new[b[j].clone()] {
                lcs[at(i + 1, j + 1)] + 1
            } else {
                lcs[at(i + 1, j)].max(lcs[at(i, j + 1)])
            };
        }
    }
    let (mut kept_a, mut kept_b) = (vec![false; n], vec![false; m]);
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if old[a[i].clone()] == new[b[j].clone()] {
            kept_a[i] = true;
            kept_b[j] = true;
            i += 1;
            j += 1;
        } else if lcs[at(i + 1, j)] >= lcs[at(i, j + 1)] {
            i += 1;
        } else {
            j += 1;
        }
    }
    let marks = |line: &str, toks: &[std::ops::Range<usize>], kept: &[bool]| {
        let mut out: Vec<std::ops::Range<usize>> = Vec::new();
        let mut run: Option<std::ops::Range<usize>> = None;
        for (t, &k) in toks.iter().zip(kept) {
            match (&mut run, k) {
                (Some(r), false) => r.end = t.end,
                (None, false) => run = Some(t.clone()),
                (_, true) => {
                    if let Some(r) = run.take() {
                        out.extend(trimmed(line, r));
                    }
                }
            }
        }
        out.extend(run.and_then(|r| trimmed(line, r)));
        out
    };
    let (ma, mb) = (marks(old, &a, &kept_a), marks(new, &b, &kept_b));
    let heavy = |line: &str, marks: &[std::ops::Range<usize>]| {
        let solid = |s: &str| s.chars().filter(|c| !c.is_whitespace()).count();
        solid(line) > 0
            && marks.iter().map(|r| solid(&line[r.clone()])).sum::<usize>() * 10 > solid(line) * 6
    };
    if (ma.is_empty() && mb.is_empty()) || heavy(old, &ma) || heavy(new, &mb) {
        return none;
    }
    (ma, mb)
}

/// A run without the white space at its ends; none when nothing else is left.
fn trimmed(line: &str, r: std::ops::Range<usize>) -> Option<std::ops::Range<usize>> {
    let s = &line[r.clone()];
    let lead = s.len() - s.trim_start().len();
    let body = s.trim();
    (!body.is_empty()).then(|| r.start + lead..r.start + lead + body.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_is_the_approval_question() {
        assert_eq!(
            label_question(Some(" Run the parser tests. ")).as_deref(),
            Some("Run the parser tests?")
        );
        assert_eq!(label_question(Some("Run it?")).as_deref(), Some("Run it?"));
        assert_eq!(label_question(Some("  ")), None);
        assert_eq!(label_question(None), None);
    }

    #[test]
    fn a_session_grant_says_what_it_covers() {
        let line = |rules: &[&str]| {
            session_grant_line(&rules.iter().map(|r| r.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(
            line(&["bash-outside(npm install*)"]).as_deref(),
            Some("Allow npm install outside the sandbox for this session")
        );
        assert_eq!(
            line(&["bash-outside(npm install*)", "bash-outside(cargo build*)"]).as_deref(),
            Some("Allow npm install, cargo build outside the sandbox for this session")
        );
        assert_eq!(
            line(&["bash-exact(git push --force)"]).as_deref(),
            Some("Allow this command for this session")
        );
        assert_eq!(
            line(&[
                "bash-outside(npm install*)",
                "bash-exact(npm install && git push -f)"
            ])
            .as_deref(),
            Some("Allow npm install outside the sandbox, and this command, for this session")
        );
        assert_eq!(
            line(&["read(/srv/data/**)"]).as_deref(),
            Some("Allow reading /srv/data for this session")
        );
        assert_eq!(
            line(&["read(.env)"]).as_deref(),
            Some("Allow reading .env for this session")
        );
        // The pattern apart, for the code font.
        assert_eq!(
            session_grant(&["bash-outside(npm install*)".to_string()]),
            Some((
                "Allow".into(),
                "npm install".into(),
                "outside the sandbox for this session".into()
            ))
        );
        // Ordinary rules, mixed kinds and nothing: the caller's own words.
        assert_eq!(line(&["bash(cargo test*)"]), None);
        assert_eq!(line(&["read(/srv/**)", "bash-exact(ls)"]), None);
        assert_eq!(line(&["bash-outside(npm*)", "bash(ls*)"]), None);
        assert_eq!(line(&[]), None);
    }

    #[test]
    fn the_price_of_a_switch_to_a_local_model() {
        assert_eq!(
            switch_price(18_000, Some(120.0)).as_deref(),
            Some("Re-reads 18K tokens · about 2.5 min")
        );
        assert_eq!(
            switch_price(18_200, None).as_deref(),
            Some("Re-reads 18.2K tokens")
        );
        assert_eq!(switch_price(0, Some(120.0)), None);
    }
    use low_types::Usage;

    #[test]
    fn numbers_follow_section_7_9() {
        for (n, want) in [
            (0u64, "0"),
            (412, "412"),
            (999, "999"),
            (1000, "1K"),
            (1049, "1K"),
            (1432, "1.4K"),
            (8100, "8.1K"),
            (18_200, "18.2K"),
            (18_000, "18K"),
            (57_600, "57.6K"),
            (64_000, "64K"),
            (99_949, "99.9K"),
            (99_950, "100K"),
            (128_000, "128K"),
            (131_072, "131K"),
        ] {
            assert_eq!(tokens(n), want, "{n}");
        }
        assert_eq!(tokens(18_200u32), "18.2K");
        for (n, want) in [
            (0u64, "0"),
            (999, "999"),
            (1240, "1,240"),
            (1_048_576, "1,048,576"),
        ] {
            assert_eq!(count(n), want);
        }
        for (v, want) in [
            (118.0, "118 tok/s"),
            (118.4, "118 tok/s"),
            (12.4, "12.4 tok/s"),
            (12.0, "12.0 tok/s"),
            (19.96, "20 tok/s"),
            (0.0, "0.0 tok/s"),
        ] {
            assert_eq!(speed(v), want, "{v}");
        }
        for (n, want) in [
            (3_400_000_000u64, "3.4 GB"),
            (6_000_000_000, "6.0 GB"),
            (999_600_000, "1.0 GB"),
            (412_000_000, "412 MB"),
            (14_200_000, "14 MB"),
        ] {
            assert_eq!(bytes(n), want, "{n}");
        }
        assert_eq!(bytes_per_sec(14_000_000), "14 MB/s");
        for (mib, want) in [(10_854u64, "10.6 GB"), (16_384, "16.0 GB"), (512, "512 MB")] {
            assert_eq!(memory(mib), want);
        }
        assert_eq!(bytes_of(2_100_000_000, 3_400_000_000), "2.1 of 3.4 GB");
        assert_eq!(bytes_of(412_000_000, 3_400_000_000), "412 MB of 3.4 GB");
        assert_eq!(memory_of(8090, 10_854), "7.9 of 10.6 GB");
        for (usd, want) in [
            (0.042, "$0.042"),
            (0.012, "$0.012"),
            (1.37, "$1.37"),
            (0.9996, "$1.00"),
            (2.445, "$2.45"),
        ] {
            assert_eq!(money(usd), want);
        }
        assert_eq!(percent(18_200.0, 64_000.0), "28 %");
        assert_eq!(percent(1.0, 0.0), "0 %");
        assert_eq!(percent_value(62.5, 100.0), 63);
    }

    fn ui_fixture(name: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/ui")
            .join(name)
    }

    /// Fill or check `key` of a fixture case; true when it differs.
    fn bless_or_check(case: &mut serde_json::Value, key: &str, got: serde_json::Value) -> bool {
        if std::env::var_os("LOW_BLESS").is_some() {
            case[key] = got;
            false
        } else {
            case[key] != got
        }
    }

    fn write_blessed(path: &std::path::Path, doc: &serde_json::Value) {
        if std::env::var_os("LOW_BLESS").is_some() {
            let text = serde_json::to_string_pretty(doc).unwrap() + "\n";
            std::fs::write(path, text).unwrap();
        }
    }

    /// `tests/fixtures/ui/diff-wrap.json` (LOW_BLESS=1 writes the outputs).
    #[test]
    fn wrap_code_is_the_fixture_s() {
        use serde_json::json;
        let path = ui_fixture("diff-wrap.json");
        let mut doc: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let mut wrong = Vec::new();
        for case in doc["widths"].as_array_mut().unwrap() {
            let got = json!(text_width(case["text"].as_str().unwrap()));
            if bless_or_check(case, "cols", got) {
                wrong.push(format!("width of {}", case["text"]));
            }
        }
        for case in doc["indents"].as_array_mut().unwrap() {
            let lines: Vec<String> = serde_json::from_value(case["lines"].clone()).unwrap();
            let got = json!(common_indent(lines.iter().map(String::as_str)));
            if bless_or_check(case, "indent", got) {
                wrong.push(format!("indent of {}", case["lines"]));
            }
        }
        for case in doc["cases"].as_array_mut().unwrap() {
            let text = case["text"].as_str().unwrap().to_string();
            let n = |k: &str| case[k].as_u64().unwrap();
            let rows = wrap_code(
                &text,
                n("cols") as u16,
                n("trim") as u16,
                n("max_rows") as u8,
            );
            for r in &rows {
                assert!(r.start <= r.end && r.end <= text.len(), "{}", case["name"]);
                let w = text_width(&text[r.start..r.end]) + r.indent + u16::from(r.cut);
                assert!(
                    w <= n("cols") as u16
                        || r.end - r.start
                            == text[r.start..].chars().next().map_or(0, char::len_utf8),
                    "{} is wider than its columns",
                    case["name"]
                );
            }
            let shown: Vec<&str> = rows.iter().map(|r| &text[r.start..r.end]).collect();
            let got: Vec<serde_json::Value> = rows
                .iter()
                .map(|r| json!([r.start, r.end, r.indent, r.cut]))
                .collect();
            let differs = bless_or_check(case, "rows", json!(got));
            bless_or_check(case, "shown", json!(shown));
            if differs {
                wrong.push(format!("{}: got {:?}", case["name"], shown));
            }
        }
        write_blessed(&path, &doc);
        assert!(
            wrong.is_empty(),
            "diff-wrap.json differs (LOW_BLESS=1 cargo test -p low-view wrap_code):\n{}",
            wrong.join("\n")
        );
    }

    /// `tests/fixtures/ui/diff-words.json` (LOW_BLESS=1 writes the outputs).
    #[test]
    fn word_marks_are_the_fixture_s() {
        use serde_json::json;
        let path = ui_fixture("diff-words.json");
        let mut doc: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let mut wrong = Vec::new();
        for case in doc["cases"].as_array_mut().unwrap() {
            let (old, new) = (
                case["old"].as_str().unwrap().to_string(),
                case["new"].as_str().unwrap().to_string(),
            );
            let (a, b) = word_marks(&old, &new);
            let ranges = |v: &[std::ops::Range<usize>]| -> serde_json::Value {
                json!(v.iter().map(|r| [r.start, r.end]).collect::<Vec<_>>())
            };
            let words = |line: &str, v: &[std::ops::Range<usize>]| -> serde_json::Value {
                json!(v.iter().map(|r| &line[r.clone()]).collect::<Vec<_>>())
            };
            let d1 = bless_or_check(case, "old_marks", ranges(&a));
            let d2 = bless_or_check(case, "new_marks", ranges(&b));
            bless_or_check(case, "old_words", words(&old, &a));
            bless_or_check(case, "new_words", words(&new, &b));
            if d1 || d2 {
                wrong.push(format!("{}: got {:?} {:?}", case["name"], a, b));
            }
        }
        write_blessed(&path, &doc);
        assert!(
            wrong.is_empty(),
            "diff-words.json differs (LOW_BLESS=1 cargo test -p low-view word_marks):\n{}",
            wrong.join("\n")
        );
    }

    #[test]
    fn cell_widths_follow_the_terminal_grid() {
        assert_eq!(cell_width('a'), 1);
        assert_eq!(cell_width('\t'), TAB_COLS);
        assert_eq!(cell_width('\u{301}'), 0);
        assert_eq!(cell_width('世'), 2);
        assert_eq!(cell_width('😀'), 2);
        assert_eq!(text_width("e\u{301}"), 1);
    }

    /// Bug 5 of the design pass: a wait ticking seconds at the user is a nag.
    #[test]
    fn a_wait_is_said_in_minutes_not_as_a_clock() {
        for (s, want) in [
            (0.0, "just now"),
            (59.9, "just now"),
            (f64::NAN, "just now"),
            (60.0, "1 min"),
            (250.0, "4 min"),
            (3599.0, "59 min"),
            (3720.0, "1 h 2 min"),
            (226_000.0, "62 h 46 min"),
        ] {
            assert_eq!(waited(s), want, "{s}");
        }
        let l = status_line(Activity::Approval, 250.0);
        assert_eq!(l.detail, " · 4 min");
    }

    /// Bug 5 of the design pass: "62:46:42 this turn" read as a time of day.
    #[test]
    fn elapsed_says_hours_in_words() {
        for (s, want) in [
            (3600.0, "1 h"),
            (3725.0, "1 h 2 min"),
            (7199.0, "1 h 59 min"),
            (226_002.0, "62 h 46 min"),
        ] {
            assert_eq!(elapsed(s), want, "{s}");
        }
    }

    #[test]
    fn times_follow_section_7_9() {
        for (s, want) in [
            (0.9, "0:00"),
            (42.0, "0:42"),
            (725.0, "12:05"),
            (3599.9, "59:59"),
        ] {
            assert_eq!(elapsed(s), want);
        }
        for (ms, want) in [
            (3200u64, "3.2 s"),
            (1000, "1.0 s"),
            (59_960, "1:00"),
            (65_000, "1:05"),
        ] {
            assert_eq!(took(ms), want);
        }
        for (s, short, spoken) in [
            (0.2, "1 s", "1 second"),
            (31.0, "31 s", "31 seconds"),
            (59.6, "1 min", "1 minute"),
            (150.0, "2.5 min", "2.5 minutes"),
            (754.0, "13 min", "13 minutes"),
            (3590.0, "1 h", "1 hour"),
            (4200.0, "1 h 10 min", "1 hour 10 minutes"),
            (7380.0, "2 h 5 min", "2 hours 5 minutes"),
        ] {
            assert_eq!(estimate(s), short, "{s}");
            assert_eq!(estimate_spoken(s), spoken, "{s}");
        }
    }

    #[test]
    fn relative_times_follow_section_5_13() {
        // 2026-11-27 12:00 UTC.
        let now = 1_795_780_800;
        assert_eq!(civil(now), (2026, 11, 27));
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(951_782_400), (2000, 2, 29));
        for (ago, want) in [
            (-5, "now"),
            (30, "now"),
            (120, "2m"),
            (18 * 60, "18m"),
            (2 * 3600 + 59, "2h"),
            (86_400, "1d"),
            (3 * 86_400, "3d"),
            (6 * 86_400 + 86_399, "6d"),
            (15 * 86_400, "12 Nov"),
            (400 * 86_400, "23 Oct 2025"),
        ] {
            assert_eq!(relative(now, now - ago, 0), want, "{ago}");
        }
        // 23:30 UTC on 12 Nov is already 13 Nov two hours east.
        let late = 1_794_526_200;
        assert_eq!(relative(now, late, 0), "12 Nov");
        assert_eq!(relative(now, late, 7200), "13 Nov");
    }

    /// The load sequence's words are `tests/fixtures/ui/load-format.json`'s (the Mac app
    /// checks the same cases; LOW_BLESS=1 writes the outputs).
    #[test]
    fn load_words_are_the_fixture_s() {
        let path = ui_fixture("load-format.json");
        let mut doc: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let mut wrong = Vec::new();
        for c in doc["stages"].as_array_mut().unwrap() {
            let stage: low_types::LoadStage = serde_json::from_value(c["stage"].clone()).unwrap();
            if bless_or_check(c, "words", load_stage_words(stage).into()) {
                wrong.push(format!("{stage:?}"));
            }
        }
        for c in doc["lines"].as_array_mut().unwrap() {
            let stage = serde_json::from_value(c["stage"].clone()).unwrap();
            let got = load_line(
                c["model"].as_str().unwrap(),
                stage,
                c["eta_ms"].as_u64(),
                c["elapsed_s"].as_f64().unwrap(),
            );
            if bless_or_check(c, "text", got.into()) {
                wrong.push(c["case"].to_string());
            }
        }
        for c in doc["per_turn"].as_array_mut().unwrap() {
            let got = per_turn(c["total"].as_u64().unwrap(), c["turns"].as_u64());
            if bless_or_check(c, "text", serde_json::json!(got)) {
                wrong.push(c["total"].to_string());
            }
        }
        write_blessed(&path, &doc);
        assert!(wrong.is_empty(), "differ from load-format.json: {wrong:?}");
        assert_eq!(SEND_NOW, doc["send_now"]);
        assert_eq!(UNKNOWN, doc["unknown"]);
    }

    #[test]
    fn an_unreported_cache_write_reads_as_unknown() {
        let mut u = low_types::Usage {
            input: 10,
            output: 2,
            ..Default::default()
        };
        assert_eq!(cache_writes(&u), "0");
        assert!(!token_facts(&u).iter().any(|(k, _)| *k == "Cache writes"));
        u.cache_write_reported = Some(false);
        assert_eq!(cache_writes(&u), "—");
        assert!(token_facts(&u).contains(&("Cache writes", "—".to_string())));
        u.cache_write = 1_200;
        assert_eq!(cache_writes(&u), "1.2K");
    }

    /// The chat's token words say input, output and cached as usage-format.json does
    /// (the Mac app checks the same cases).
    #[test]
    fn token_words_follow_usage_format_json() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/ui/usage-format.json");
        let doc: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        for c in doc["turn_words"].as_array().unwrap() {
            let stats: TurnStats = serde_json::from_value(c["stats"].clone()).unwrap();
            let case = c["case"].as_str().unwrap();
            assert_eq!(turn_summary(&stats), c["summary"], "{case}");
            assert_eq!(turn_tokens(&stats), c["tokens"], "{case}");
            assert_eq!(turn_foot(&stats), c["foot"], "{case}");
            assert_eq!(
                status_line(Activity::Done(&stats), 0.0).spoken(),
                c["status"],
                "{case}"
            );
        }
        let pairs = |v: &serde_json::Value| -> Vec<(String, String)> {
            v.as_array()
                .unwrap()
                .iter()
                .map(|p| (p[0].as_str().unwrap().into(), p[1].as_str().unwrap().into()))
                .collect()
        };
        let own = |v: Vec<(&str, String)>| -> Vec<(String, String)> {
            v.into_iter().map(|(k, v)| (k.into(), v)).collect()
        };
        for c in doc["speeds"].as_array().unwrap() {
            let tps = |k: &str| c[k].as_f64().map(|v| v as f32);
            let (i, o) = (tps("input_tps"), tps("output_tps"));
            assert_eq!(speeds(i, o).as_deref(), c["line"].as_str());
            assert_eq!(own(speed_facts(i, o)), pairs(&c["facts"]));
        }
        for c in doc["token_facts"].as_array().unwrap() {
            let u: Usage = serde_json::from_value(c["usage"].clone()).unwrap();
            assert_eq!(own(token_facts(&u)), pairs(&c["rows"]));
        }
    }

    fn stats() -> TurnStats {
        TurnStats {
            usage: Usage {
                web_searches: 0,
                cache_write_reported: None,
                input: 200,
                cache_read: 7900,
                cache_write: 0,
                output: 412,
                reasoning: None,
                cache_write_long: None,
            },
            wall_ms: 42_000,
            ..Default::default()
        }
    }

    /// The table of 5.18: glyph, text, then the muted part.
    #[test]
    fn the_status_line_follows_section_5_18() {
        let stats = stats();
        let reading = ReadProgressInfo {
            processed: 4100,
            total: 8100,
            cached: 0,
            tok_per_s: 128.0,
        };
        use LineGlyph::*;
        // Activity, seconds in it, glyph, text, the muted part, stops.
        type Row<'a> = (Activity<'a>, f64, Option<LineGlyph>, &'a str, &'a str, bool);
        let rows: [Row; 16] = [
            (
                Activity::Fresh,
                0.0,
                None,
                "",
                "Enter to send · Shift+Enter for a new line · / for commands · @ for files",
                false,
            ),
            (
                Activity::Done(&stats),
                0.0,
                None,
                "",
                "Last turn 0:42 · input 8.1K · output 412 · 97 % cached",
                false,
            ),
            (
                Activity::Loading {
                    model: "bonsai-2.5-27b",
                    needs: Some((8090, 10_854)),
                },
                1.0,
                Some(Spinner),
                "Loading bonsai-2.5-27b",
                " · needs 7.9 of 10.6 GB",
                true,
            ),
            (
                Activity::Reading(&reading),
                5.0,
                Some(SpinnerReading),
                "Reading 4.1K of 8.1K tok",
                " · 128 tok/s · about 31 s left",
                true,
            ),
            (
                Activity::Waiting,
                3.4,
                Some(Spinner),
                "Waiting for the model",
                " · 0:03",
                true,
            ),
            (
                Activity::Thinking,
                9.0,
                Some(Spinner),
                "Thinking",
                " · 0:09",
                true,
            ),
            (
                Activity::Writing(Some(12.4)),
                12.0,
                Some(Spinner),
                "Writing",
                " · 0:12 · 12.4 tok/s",
                true,
            ),
            (
                Activity::Tool("bash cargo test parser"),
                3.0,
                Some(Spinner),
                "Running cargo test parser",
                " · 0:03",
                true,
            ),
            (
                Activity::Tool("web_search rust 2027 edition"),
                2.0,
                Some(Spinner),
                "Searching the web",
                " · 0:02",
                true,
            ),
            (
                Activity::Tool("read src/lib.rs"),
                0.0,
                Some(Spinner),
                "Running read src/lib.rs",
                " · 0:00",
                true,
            ),
            (
                Activity::Approval,
                42.0,
                Some(Approval),
                "Waiting for your approval",
                " · just now",
                false,
            ),
            (
                Activity::Question,
                8.0,
                Some(Question),
                "Waiting for your answer",
                "",
                false,
            ),
            (
                Activity::Queued {
                    model: "bonsai-2.5-27b",
                    behind: Some("Fix flaky parser test"),
                    reread: Some((18_000, 150.0)),
                },
                5.0,
                Some(Clock),
                "Queued for bonsai-2.5-27b",
                " · behind \"Fix flaky parser test\" · will re-read 18K tok, about 2.5 min",
                true,
            ),
            (
                Activity::Queued {
                    model: "bonsai-2.5-27b",
                    behind: None,
                    reread: None,
                },
                5.0,
                Some(Clock),
                "Queued for bonsai-2.5-27b",
                "",
                true,
            ),
            (
                Activity::ApprovalLent,
                42.0,
                Some(Approval),
                "Waiting for your approval",
                " · the model is serving another session",
                false,
            ),
            (
                Activity::Compacting,
                5.0,
                Some(Spinner),
                "Compacting",
                " · 0:05",
                true,
            ),
        ];
        for (activity, secs, glyph, text, detail, stops) in rows {
            let line = status_line(activity, secs);
            assert_eq!(
                (
                    line.glyph,
                    line.text.as_str(),
                    line.detail.as_str(),
                    line.stops
                ),
                (glyph, text, detail, stops),
                "{activity:?}"
            );
        }
        let line = status_line(Activity::Reading(&reading), 5.0);
        assert_eq!(
            line.spoken(),
            "Reading 4.1K of 8.1K tok · 128 tok/s · about 31 s left"
        );
        let unmeasured = ReadProgressInfo {
            tok_per_s: 0.0,
            ..reading
        };
        assert_eq!(status_line(Activity::Reading(&unmeasured), 0.0).detail, "");
        assert_eq!(
            status_line(
                Activity::Loading {
                    model: "m",
                    needs: None
                },
                0.0
            )
            .detail,
            ""
        );
    }

    /// A fresh session's state on a local model.
    fn session_state() -> AppState {
        use low_types::{ModelRef, PermissionMode, SessionId, SessionInfo, SessionStats, Snapshot};
        AppState::new(
            &Snapshot {
                processes: Vec::new(),
                agents_off: None,
                agents: Vec::new(),
                inputs: None,
                profile: None,
                vision: None,
                session: SessionInfo {
                    id: SessionId("s".into()),
                    cwd: "/p".into(),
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
                reasoning_control: None,
                mode: PermissionMode::Ask,
                model: ModelRef::new("local", "m"),
                reasoning: None,
                stats: SessionStats::default(),
                server: None,
                busy: false,
                problem: None,
                place: None,
                auto_allowed: None,
                modes: Vec::new(),
                billing: None,
                price: None,
            },
            false,
        )
    }

    #[test]
    fn activity_chooses_the_sub_agents_while_one_is_live() {
        use low_types::{AgentNode, AgentPhase, AgentStatus, Event};
        let mut s = session_state();
        s.apply(&Event::TurnStarted { turn: 1 });
        let started = |s: &mut AppState, call: &str| {
            s.apply(&Event::ToolStarted {
                call: call.into(),
                name: "task".into(),
                title: format!("task {call}"),
                label: None,
            })
        };
        started(&mut s, "t1");
        // No node yet (an engine from before nodes): the tool's words.
        assert_eq!(Activity::of(&s), Activity::Tool("task t1"));
        started(&mut s, "t2");
        let node = |call: &str, status, phase, step: Option<&str>| AgentNode {
            status,
            phase,
            step: step.map(String::from),
            ..AgentNode::queued(call, 1, call)
        };
        s.apply(&Event::Agent(node(
            "t1",
            AgentStatus::Running,
            Some(AgentPhase::Tool),
            Some("grep parse src"),
        )));
        s.apply(&Event::Agent(node("t2", AgentStatus::Queued, None, None)));
        let Activity::Agents { counts, step } = Activity::of(&s) else {
            panic!("{:?}", Activity::of(&s))
        };
        assert_eq!((counts.working, counts.queued), (1, 1));
        assert_eq!(step, Some("grep parse src"));
        assert_eq!(
            status_line(Activity::of(&s), 12.0).spoken(),
            "1 sub-agent working · 1 queued · 0:12"
        );
        // Both ended, the turn goes on: the parent's own words again.
        s.apply(&Event::Agent(node("t1", AgentStatus::Done, None, None)));
        s.apply(&Event::Agent(node("t2", AgentStatus::Done, None, None)));
        assert!(matches!(Activity::of(&s), Activity::Tool(_)));
    }

    /// Plan for parallel sub-agents, 4.5: every row.
    #[test]
    fn the_status_line_says_the_sub_agents_as_section_4_5() {
        use LineGlyph::*;
        use low_types::AgentCounts;
        let c = |working, waiting, queued, retrying| AgentCounts {
            working,
            waiting,
            queued,
            retrying,
            ..Default::default()
        };
        // Counts, the step, seconds, glyph, text, the muted part, stops.
        type Row<'a> = (
            AgentCounts,
            Option<&'a str>,
            f64,
            LineGlyph,
            &'a str,
            &'a str,
            bool,
        );
        let rows: [Row; 8] = [
            (
                c(3, 0, 0, 0),
                None,
                42.0,
                Spinner,
                "3 sub-agents working",
                " · 0:42",
                true,
            ),
            (
                c(4, 0, 2, 0),
                None,
                42.0,
                Spinner,
                "4 sub-agents working",
                " · 2 queued · 0:42",
                true,
            ),
            (
                c(2, 0, 0, 2),
                None,
                65.0,
                Spinner,
                "2 sub-agents working",
                " · 2 waiting to retry · 1:05",
                true,
            ),
            (
                c(0, 0, 0, 3),
                None,
                8.0,
                Spinner,
                "3 sub-agents waiting to retry",
                " · 0:08",
                true,
            ),
            (
                c(1, 0, 0, 0),
                Some("grep parse src"),
                12.0,
                Spinner,
                "1 sub-agent working",
                " · grep parse src · 0:12",
                true,
            ),
            (
                c(3, 1, 0, 0),
                None,
                42.0,
                Approval,
                "3 sub-agents working",
                " · 1 waiting for you",
                false,
            ),
            (
                c(0, 2, 0, 0),
                None,
                240.0,
                Approval,
                "2 sub-agents waiting for you",
                " · 4 min",
                false,
            ),
            (
                c(0, 1, 0, 0),
                None,
                240.0,
                Approval,
                "Waiting for your approval",
                " · 4 min",
                false,
            ),
        ];
        for (counts, step, secs, glyph, text, detail, stops) in rows {
            let line = status_line(Activity::Agents { counts, step }, secs);
            assert_eq!(
                (
                    line.glyph,
                    line.text.as_str(),
                    line.detail.as_str(),
                    line.stops
                ),
                (Some(glyph), text, detail, stops),
                "{counts:?}"
            );
        }
    }

    #[test]
    fn a_limit_of_tokens_says_millions() {
        assert_eq!(token_limit(300_000), "300K");
        assert_eq!(token_limit(18_200), "18.2K");
        assert_eq!(token_limit(1_000_000), "1M");
        assert_eq!(token_limit(1_500_000), "1.5M");
        assert_eq!(token_limit(12_000_000), "12M");
    }

    #[test]
    fn a_compaction_shows_over_the_phase_and_under_a_loading_model() {
        use low_types::{Compaction, Event, ServerEvent};
        let mut s = session_state();
        s.apply(&Event::TurnStarted { turn: 1 });
        s.apply(&Event::CompactionStarted(Compaction {
            tokens: 40_000,
            in_turn: true,
        }));
        assert_eq!(Activity::of(&s), Activity::Compacting);
        // The summary is read and written under it: still Compacting.
        s.apply(&Event::ReadProgress(ReadProgressInfo {
            processed: 10,
            total: 20,
            cached: 0,
            tok_per_s: 5.0,
        }));
        assert!(s.reading.is_some());
        assert_eq!(Activity::of(&s), Activity::Compacting);
        let line = status_line(Activity::of(&s), 5.0);
        assert_eq!(line.spoken(), "Compacting · 0:05");
        assert!(line.stops);
        // A local model that loads comes before it.
        s.apply(&Event::Server(ServerEvent::Loading { model: "m".into() }));
        assert_eq!(
            Activity::of(&s),
            Activity::Loading {
                model: "m",
                needs: None
            }
        );
        s.apply(&Event::Server(ServerEvent::Ready { ctx: 8192, port: 1 }));
        assert_eq!(Activity::of(&s), Activity::Compacting);
        s.apply(&Event::CompactionFinished {
            ok: true,
            stats: None,
        });
        assert_eq!(Activity::of(&s), Activity::Waiting);
    }

    #[test]
    fn the_activity_follows_the_session_state() {
        use low_types::{AskRequest, BlockKind, Event, RequestId, StopReason};
        let mut s = session_state();
        assert_eq!(Activity::of(&s), Activity::Fresh);
        s.apply(&Event::TurnStarted { turn: 1 });
        assert_eq!(Activity::of(&s), Activity::Waiting);
        // The local model loads first: the line says so, with its memory once known.
        use low_types::ServerEvent;
        s.apply(&Event::Server(ServerEvent::Loading { model: "m".into() }));
        assert_eq!(
            Activity::of(&s),
            Activity::Loading {
                model: "m",
                needs: None
            }
        );
        s.apply(&Event::Server(ServerEvent::Projection {
            needed_mib: 8090,
            free_mib: 10_854,
        }));
        let line = status_line(Activity::of(&s), 0.0);
        assert_eq!(
            (line.text.as_str(), line.detail.as_str()),
            ("Loading m", " · needs 7.9 of 10.6 GB")
        );
        s.apply(&Event::Server(ServerEvent::Ready { ctx: 8192, port: 1 }));
        assert_eq!(Activity::of(&s), Activity::Waiting);
        let progress = ReadProgressInfo {
            processed: 10,
            total: 20,
            cached: 0,
            tok_per_s: 5.0,
        };
        s.apply(&Event::ReadProgress(progress.clone()));
        assert_eq!(Activity::of(&s), Activity::Reading(&progress));
        s.apply(&Event::BlockStart {
            index: 0,
            kind: BlockKind::Thinking,
            note: false,
        });
        assert_eq!(Activity::of(&s), Activity::Thinking);
        s.apply(&Event::BlockStart {
            index: 1,
            kind: BlockKind::Text,
            note: false,
        });
        assert_eq!(Activity::of(&s), Activity::Writing(None));
        s.apply(&Event::ToolStarted {
            call: "c1".into(),
            name: "bash".into(),
            title: "bash ls".into(),
            label: None,
        });
        assert_eq!(Activity::of(&s), Activity::Tool("bash ls"));
        s.apply(&Event::AskRequested(AskRequest {
            id: RequestId(1),
            question: "Which?".into(),
            options: Vec::new(),
        }));
        assert_eq!(Activity::of(&s), Activity::Question);
        s.apply(&Event::TurnFinished {
            reason: StopReason::EndTurn,
            stats: stats(),
        });
        assert_eq!(Activity::of(&s), Activity::Done(&stats()));
    }

    fn context(used: u32) -> ContextMeter {
        ContextMeter {
            window: 64_000,
            used,
            reserved_output: 8000,
            free: 64_000 - used,
            read_tps: 118.0,
            full_reread_secs: 150.0,
            warn_at: 44_800,
            compact_at: 57_600,
            ..Default::default()
        }
    }

    /// The meter table of 5.18, its accessible value of 8.3, and the change of state at
    /// `warn_at` and `compact_at`.
    #[test]
    fn the_meter_follows_section_5_18() {
        for (used, auto, state, label) in [
            (
                18_200,
                true,
                MeterState::Ok,
                "18.2K / 64K · re-read ~2.5 min",
            ),
            (
                44_799,
                true,
                MeterState::Ok,
                "44.8K / 64K · re-read ~2.5 min",
            ),
            (
                44_800,
                true,
                MeterState::Warning,
                "44.8K / 64K · compacts at 57.6K",
            ),
            (
                46_100,
                true,
                MeterState::Warning,
                "46.1K / 64K · compacts at 57.6K",
            ),
            (
                57_599,
                true,
                MeterState::Warning,
                "57.6K / 64K · compacts at 57.6K",
            ),
            (
                57_600,
                true,
                MeterState::Critical,
                "57.6K / 64K · compacting next turn",
            ),
            (
                58_200,
                true,
                MeterState::Critical,
                "58.2K / 64K · compacting next turn",
            ),
            (
                58_200,
                false,
                MeterState::Critical,
                "58.2K / 64K · compact now",
            ),
        ] {
            let m = meter(&context(used), true, auto);
            assert_eq!((m.state, m.label.as_str()), (state, label), "{used}");
        }
        let m = meter(&context(18_200), true, true);
        assert_eq!(
            m.spoken,
            "28 percent used, 18.2K of 64K tokens, re-reading takes about 2.5 minutes"
        );
        assert!((m.fill - 18_200.0 / 64_000.0).abs() < 1e-6);
        assert_eq!(m.warn_mark, Some(0.7));
        assert_eq!(m.compact_mark, Some(0.9));
        // A cloud model, or a local one of unknown speed, does not state the re-read.
        assert_eq!(meter(&context(18_200), false, true).label, "18.2K / 64K");
        let unknown = ContextMeter {
            read_tps: 0.0,
            ..context(18_200)
        };
        assert_eq!(meter(&unknown, true, true).label, "18.2K / 64K");
        let empty = meter(&ContextMeter::default(), true, true);
        assert_eq!(
            (empty.state, empty.fill, empty.warn_mark),
            (MeterState::Ok, 0.0, None)
        );
        assert_eq!(empty.label, "0 / 0");
    }

    /// The placeholder table and the button table of 5.17.
    #[test]
    fn the_composer_follows_section_5_17() {
        let base = ComposerState::default();
        for (state, placeholder) in [
            (
                ComposerState {
                    new_session: true,
                    ..base
                },
                "Ask LOW to explain, change or run something",
            ),
            (base, "Reply, or type / for commands and @ for files"),
            (
                ComposerState {
                    running: true,
                    ..base
                },
                "Add a message: it is sent when this turn ends",
            ),
            (
                ComposerState {
                    running: true,
                    question: true,
                    ..base
                },
                "Type your answer",
            ),
            (
                ComposerState {
                    plan_mode: true,
                    new_session: true,
                    ..base
                },
                "Describe what to plan. Nothing is changed in this mode.",
            ),
            (
                ComposerState {
                    disabled: Some("Set up a model to start"),
                    running: true,
                    ..base
                },
                "Set up a model to start",
            ),
        ] {
            assert_eq!(composer(&state).placeholder, placeholder, "{state:?}");
        }
        let send = |enabled, tooltip| {
            Some(SendButton {
                enabled,
                name: "Send",
                tooltip,
            })
        };
        for (running, text, stop, want) in [
            (false, "", false, send(false, "Send")),
            (false, "  \n", false, send(false, "Send")),
            (false, "fix it", false, send(true, "Send")),
            (true, "", true, None),
            (
                true,
                "and then",
                true,
                send(true, "Send when this turn ends"),
            ),
        ] {
            let v = composer(&ComposerState {
                running,
                text,
                ..base
            });
            assert_eq!((v.stop, v.send), (stop, want), "{running} {text:?}");
            assert!(v.enabled && v.hint.is_none());
        }
        let note = composer(&ComposerState {
            text: "# run cargo fmt first",
            ..base
        });
        assert_eq!(note.send.unwrap().name, "Remember");
        assert_eq!(note.hint, Some("Enter saves this line to LOW.md"));
        let off = composer(&ComposerState {
            disabled: Some("LOW's engine stopped"),
            text: "draft",
            ..base
        });
        assert!(!off.enabled && !off.send.unwrap().enabled && !off.stop);
    }

    #[test]
    fn approvals_say_which_sub_agent_asks_and_name_an_mcp_tools_server() {
        use low_types::{ApprovalRequest, PreviewKind, RequestId, ToolCall, ToolKind};
        let mut r = ApprovalRequest {
            id: RequestId(1),
            call: ToolCall {
                id: "t1".into(),
                name: "mcp__github__search_issues".into(),
                input: serde_json::json!({"query": "parser"}),
            },
            kind: ToolKind::Mcp,
            title: "mcp github:search_issues".into(),
            label: None,
            preview: None,
            preview_kind: PreviewKind::Text,
            risk: Vec::new(),
            suggested_rule: Some("mcp(github:search_issues)".into()),
            scopes: Vec::new(),
            rules: Vec::new(),
            why: None,
            agent: None,
        };
        assert_eq!(approval_from(&r), None);
        assert_eq!(approval_heading(&r).as_deref(), Some("MCP tool · github"));
        let (kind, text) = approval_preview(&r).unwrap();
        assert_eq!(kind, PreviewKind::Text);
        assert!(text.contains("\"query\": \"parser\""), "{text}");
        r.agent = Some("Find the parser".into());
        assert_eq!(
            approval_from(&r).as_deref(),
            Some("From the sub-agent: Find the parser")
        );
        r.kind = ToolKind::Execute;
        r.title = "bash ls".into();
        r.preview = Some("ls".into());
        r.preview_kind = PreviewKind::Command;
        assert_eq!(approval_heading(&r), None);
        assert_eq!(
            approval_preview(&r),
            Some((PreviewKind::Command, "ls".into()))
        );
        assert_eq!(mcp_server("mcp a:b:c"), Some("a"));
        assert_eq!(mcp_server("bash mcp"), None);
    }

    #[test]
    fn a_tasks_details_leave_out_its_reports_tokens() {
        let s = ToolSummary {
            ok: true,
            title: "task x".into(),
            detail: Some("3 steps · 12K tokens".into()),
            tokens: 400,
            elapsed_ms: 61_000,
            spilled: None,
            ..Default::default()
        };
        assert_eq!(task_details(&s), "3 steps · 12K tokens · 1:01");
    }

    #[test]
    fn tool_details_follow_section_5_20() {
        let s = |detail: Option<&str>, tokens, ms, spilled: Option<&str>| ToolSummary {
            ok: true,
            title: String::new(),
            detail: detail.map(String::from),
            tokens,
            elapsed_ms: ms,
            spilled: spilled.map(String::from),
            ..Default::default()
        };
        for (summary, want) in [
            (
                s(Some("150 of 212 lines"), 1432, 40, None),
                "150 of 212 lines · 1.4K tok",
            ),
            (s(Some("exit 101"), 0, 3200, None), "exit 101 · 3.2 s"),
            (
                s(Some("exit 0"), 2100, 3000, Some("spill/0003-bash.txt")),
                "exit 0 · 2.1K tok · 3.0 s · capped",
            ),
            (s(None, 0, 999, None), ""),
        ] {
            assert_eq!(tool_details(&summary), want);
        }
        // Allow everything let it through: said last, in the same quiet details.
        let mut by_mode = s(Some("exit 0"), 0, 0, None);
        by_mode.allowed_by_mode = true;
        assert_eq!(tool_details(&by_mode), "exit 0 · allowed by mode");
        by_mode.detail = None;
        assert_eq!(tool_details(&by_mode), ALLOWED_BY_MODE);
        assert_eq!(task_details(&by_mode), ALLOWED_BY_MODE);
    }

    const DIFF: &str = "diff --git a/src/lexer.rs b/src/lexer.rs
index 1c2d3e4..5f6a7b8 100644
--- a/src/lexer.rs
+++ b/src/lexer.rs
@@ -40,4 +40,4 @@ impl Lexer {
     pub fn peek(&mut self) -> Option<&Token> {
-        let tok = self.next()?;
+        let tok = self.scan()?;
+        self.peeked = Some(tok);
         Some(tok)
--- removed line that starts like a header
@@ -118 +119 @@ fn tokens_after_comment() {
-a
+b
\\ No newline at end of file
diff --git a/new.rs b/new.rs
new file mode 100644
--- /dev/null
+++ b/new.rs
@@ -0,0 +1,2 @@
+fn main() {}
+
";

    /// Numbers from the hunk headers, and the one-column form of 5.23.
    #[test]
    fn diff_lines_are_numbered_from_their_hunks() {
        use DiffKind::*;
        type Numbered<'a> = (DiffKind, Option<u32>, Option<u32>, &'a str);
        let lines = diff_lines(DIFF);
        let got: Vec<Numbered> = lines
            .iter()
            .map(|l| (l.kind, l.old, l.new, l.text))
            .collect();
        let want: Vec<Numbered> = vec![
            (Hunk, None, None, "@@ -40,4 +40,4 @@ impl Lexer {"),
            (
                Context,
                Some(40),
                Some(40),
                "    pub fn peek(&mut self) -> Option<&Token> {",
            ),
            (Removed, Some(41), None, "        let tok = self.next()?;"),
            (Added, None, Some(41), "        let tok = self.scan()?;"),
            (Added, None, Some(42), "        self.peeked = Some(tok);"),
            (Context, Some(42), Some(43), "        Some(tok)"),
            (
                Removed,
                Some(43),
                None,
                "-- removed line that starts like a header",
            ),
            (
                Hunk,
                None,
                None,
                "@@ -118 +119 @@ fn tokens_after_comment() {",
            ),
            (Removed, Some(118), None, "a"),
            (Added, None, Some(119), "b"),
            (NoNewline, None, None, "No newline at end of file"),
            (Hunk, None, None, "@@ -0,0 +1,2 @@"),
            (Added, None, Some(1), "fn main() {}"),
            (Added, None, Some(2), ""),
        ];
        assert_eq!(got, want);
        let one: Vec<Option<u32>> = lines.iter().map(DiffLine::number).collect();
        assert_eq!(
            one,
            [
                None,
                Some(40),
                Some(41),
                Some(41),
                Some(42),
                Some(43),
                Some(43),
                None,
                Some(118),
                Some(119),
                None,
                None,
                Some(1),
                Some(2)
            ]
        );
        assert!(diff_one_column(559.0) && !diff_one_column(560.0));
        assert!(!diff_is_binary(DIFF));
        assert!(diff_is_binary(
            "diff --git a/x.png b/x.png\nBinary files a/x.png and b/x.png differ\n"
        ));
    }
}
