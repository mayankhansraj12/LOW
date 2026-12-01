//! The model manager (plan-tui-settings 3.15): Library, Discover and Activity, and a model's
//! details with its memory-fit bar and its context control. The state and the words are
//! the apps' own ([`ModelsState`]); what only the terminal keeps (the details open, the
//! size being tried, Discover's search and filters) is in [`TerminalState::open`] as
//! `models.<name>=<value>` entries.
//!
//! The screen in `low-tui` draws these items with the bars and sparklines of the model; the
//! arrows reach [`input`] as `Input::Act('←')` and `Input::Act('→')`.

use super::{Act, Ask, Detail, Does, Editor, Input, Item, Kind, Page, Step, TerminalState};
use crate::app::action::{Effect, LocalModelChange, UiAction};
use crate::app::model::{AppModel, ModelsView};
use crate::app::models::{
    BenchState, FileList, LOOK_UP_HF, LOOKUP, ModelDownload, ModelState, ModelsAction, ModelsState,
    PullButton, PullState, READS_IMAGES, ctx_k, file_fit, recommended_because, would_use,
};
use crate::format;
use crate::words;
use low_types::overview::{CatalogEntry, Fit, InstalledModel, MemoryPlan};

// ---------------------------------------------------------------------------------------
// The words only the terminal's model manager has (plan-tui-settings 3.15)
// ---------------------------------------------------------------------------------------

pub(crate) const ADD_A_MODEL: &str = "Add a model…";
pub(crate) const EMPTY_NOTE: &str =
    "Pick one from the catalog. LOW chooses the file that fits this computer.";
pub(crate) const LLAMA_MISSING: &str = "llama.cpp was not found. Local models need it.";
pub(crate) const INSTALL_COMMAND: &str = "brew install llama.cpp";
pub(crate) const COPIED_INSTALL: &str = "Copied the install command";
pub(crate) const LOCATE: &str = "Locate…";
pub(crate) const COULD_NOT_LOOK: &str = "Could not look at this computer: {error}";
pub(crate) const SEARCH_PLACEHOLDER: &str = "Search, or paste a Hugging Face address";
pub(crate) const SEARCH_LABEL: &str = "Search the catalog";
pub(crate) const FILTERS: &str = "Filters";
pub(crate) const TOO_BIG_NOTE: &str = "It needs more memory than this computer has.";
pub(crate) const HIDDEN: &str =
    "{n} larger models are hidden: they need more memory than this computer has.";
pub(crate) const HIDDEN_ONE: &str =
    "1 larger model is hidden: it needs more memory than this computer has.";
pub(crate) const NO_MATCH_NOTE: &str = "Try other words, or fewer filters.";
pub(crate) const CLEAR_FILTERS: &str = "Clear the filters";
pub(crate) const NO_ACTIVITY_NOTE: &str = "Downloads, model loads and benchmarks appear here.";
pub(crate) const BENCH_OF: &str = "Benchmark of {model}";
pub(crate) const MEASURING: &str = "Measuring how fast it reads and writes";
pub(crate) const MEASURING_SHORT: &str = "Measuring";
pub(crate) const BENCH_HELP: &str = "Measure how fast this model reads and writes on this computer";
pub(crate) const UNMEASURED: &str = "Benchmark measures them.";
pub(crate) const SPEEDS: &str = "Speeds";
pub(crate) const MEMORY: &str = "Memory";
pub(crate) const KV_CACHE: &str = "KV cache";
pub(crate) const LOG_EMPTY: &str = "Nothing in the log yet.";
pub(crate) const HAS_MODEL: &str = "Has the model";
pub(crate) const WAITING: &str = "Waiting";
pub(crate) const USES_IT: &str = "Uses it";
pub(crate) const WORKING: &str = "working it out";
pub(crate) const AT_SIZE: &str = "At {ctx}: {verdict}";
pub(crate) const AUTOMATIC_NOT_SAVED: &str =
    "Automatic is the size LOW picks. Choose a size to use it.";
/// The KV cache types the control offers (the Mac's control).
pub const KV_TYPES: [&str; 3] = ["f16", "q8_0", "q4_0"];

/// A key of [`TerminalState::open`]'s `models.` entries.
pub(crate) mod key {
    /// The local model whose details are shown.
    pub const DETAILS: &str = "models.details";
    /// The context size tried (`0`: Automatic).
    pub const CTX: &str = "models.ctx";
    /// The KV cache type tried.
    pub const KV: &str = "models.kv";
    /// Discover's search words.
    pub const QUERY: &str = "models.query";
    /// Discover's filters that are on, by key, joined with `,`; missing: "fits" alone.
    pub const FILTERS: &str = "models.filters";
}

/// The value of a `models.` entry.
pub fn get<'a>(t: &'a TerminalState, name: &str) -> Option<&'a str> {
    let lead = format!("{name}=");
    t.open.iter().find_map(|e| e.strip_prefix(&lead))
}

/// Set (or with `None`, remove) a `models.` entry.
pub fn set(t: &mut TerminalState, name: &str, value: Option<&str>) {
    let lead = format!("{name}=");
    t.open.retain(|e| !e.starts_with(&lead));
    if let Some(v) = value {
        t.open.insert(format!("{lead}{v}"));
    }
}

/// Discover's filters that are on.
pub fn filters(t: &TerminalState) -> Vec<&str> {
    match get(t, key::FILTERS) {
        None => vec!["fits"],
        Some("") => Vec::new(),
        Some(s) => s.split(',').collect(),
    }
}

fn view(t: &TerminalState) -> ModelsView {
    match t.page {
        Page::Models(v) => v,
        _ => ModelsView::Library,
    }
}

/// The installed model whose details are open.
pub fn details<'a>(m: &'a AppModel, t: &TerminalState) -> Option<&'a InstalledModel> {
    let id = get(t, key::DETAILS)?;
    installed(m, id)
}

fn installed<'a>(m: &'a AppModel, id: &str) -> Option<&'a InstalledModel> {
    m.models
        .overview
        .as_ref()?
        .installed
        .iter()
        .find(|i| i.id == id)
}

/// The context size tried in the details (`None`: the model's own), and the KV cache type.
pub fn tried(t: &TerminalState) -> (Option<Option<u32>>, Option<String>) {
    let ctx = get(t, key::CTX).map(|c| c.parse::<u32>().ok().filter(|n| *n > 0));
    (ctx, get(t, key::KV).map(str::to_string))
}

/// The plan the details show: the host's answer to the size and cache tried, once it
/// came, else the model's own (the running server's, the overview's).
pub fn shown_plan<'a>(
    m: &'a AppModel,
    t: &TerminalState,
    i: &'a InstalledModel,
) -> Option<&'a MemoryPlan> {
    let (ctx, kv) = tried(t);
    let own = m
        .models
        .running_server(&i.id)
        .and_then(|r| r.memory.as_ref())
        .or(i.plan.as_ref());
    if ctx.is_none() && kv.is_none() {
        return own;
    }
    let asked = m
        .model_plan
        .as_ref()
        .filter(|p| ModelsState::local_id(&p.model) == i.id && Some(p.ctx) == ctx.or(Some(None)))?;
    let plan = asked.plan.as_ref().ok()?;
    kv.is_none_or(|k| plan.kv == k).then_some(plan)
}

/// The words of a plan's verdict: "✓ Fits", "! Tight", "✗ Too big", "? Unknown".
pub fn fit_words(fit: Fit) -> &'static str {
    match fit {
        Fit::Fits => "✓ Fits",
        Fit::Tight => "! Tight",
        Fit::NoFit => "✗ Too big",
        Fit::Unknown => "? Unknown",
    }
}

/// "✓ Fits · at 64K context · KV cache q8_0".
pub fn verdict_line(p: &MemoryPlan) -> String {
    format!(
        "{} · at {} context · KV cache {}",
        fit_words(ModelsState::plan_fit(p)),
        ctx_k(p.ctx),
        p.kv
    )
}

/// The fit bar's legend: "█ Weights 6.1   ▓ KV cache 1.4   ▒ Compute 0.4   ░ Free 2.7", each
/// in GB, so no part is told by a fill alone.
pub fn legend(p: &MemoryPlan) -> String {
    let gb = |mib: u64| format!("{:.1}", mib as f64 / 1024.0);
    let free = p.budget_mib.saturating_sub(p.used_mib());
    format!(
        "█ Weights {}   ▓ KV cache {}   ▒ Compute {}   ░ Free {}",
        gb(p.weights_mib),
        gb(p.kv_mib),
        gb(p.compute_mib),
        gb(free)
    )
}

/// A state as the Library says it: "● Running", "○ Stopped", "◌ Loading", "✗ Could not load".
pub fn state_words(s: &ModelState) -> &'static str {
    match s {
        ModelState::Running => "● Running",
        ModelState::Stopped => "○ Stopped",
        ModelState::Loading => "◌ Loading",
        ModelState::Failed(_) => "✗ Could not load",
    }
}

/// "[Library 3]   Discover    Activity 1".
pub fn tabs(m: &AppModel, on: ModelsView) -> String {
    let counts = m.models.counts();
    ModelsView::ALL
        .iter()
        .map(|v| {
            let mut w = v.label().to_string();
            if let Some(n) = counts[v.index()].filter(|n| *n > 0) {
                w = format!("{w} {n}");
            }
            if *v == on {
                format!("[{w}]")
            } else {
                format!(" {w} ")
            }
        })
        .collect::<Vec<_>>()
        .join("  ")
}

fn text(id: &str, label: impl Into<String>) -> Item {
    Item {
        id: id.into(),
        kind: Kind::Text,
        label: label.into(),
        ..Item::default()
    }
}

/// The head every view has: its name and the views, this computer, the memory rail.
fn head(m: &AppModel, t: &TerminalState, out: &mut Vec<Item>) {
    let s = &m.models;
    out.push(Item {
        value: tabs(m, view(t)),
        ..text("head.title", words::MODEL_MANAGER)
    });
    if let Some(o) = &s.overview {
        let (line, version) = ModelsState::machine_words(o);
        let mut label = format!("{} · {line}", words::THIS_COMPUTER);
        if let Some(v) = version {
            label = format!("{label} · {v}");
        }
        out.push(Item {
            value: words::CHECK_AGAIN.into(),
            ..text("head.machine", label)
        });
        if let Some((budget, parts)) = s.rail() {
            let used: u64 = parts.iter().map(|(_, n)| n).sum();
            let mut value = format::memory_of(used, budget);
            for (id, mib) in &parts {
                value = format!("{value} · {id} {}", format::memory(*mib));
            }
            out.push(Item {
                value,
                ..text("head.rail", MEMORY)
            });
        }
        if o.machine.server_binary.is_none() {
            out.push(Item {
                id: "+llama".into(),
                kind: Kind::Banner(low_types::Level::Warn),
                label: LLAMA_MISSING.into(),
                acts: vec![
                    Act::new('h', words::HOW_TO_INSTALL, Does::Copy),
                    Act::new('l', LOCATE, Does::Run),
                ],
                ..Item::default()
            });
        }
    }
    if s.loading && s.overview.is_none() {
        out.push(text("head.looking", format!("◌ {}", words::LOOKING)));
    }
    if let Some(e) = &s.error {
        out.push(text(
            "head.error",
            words::fill(COULD_NOT_LOOK, &[("error", e)]),
        ));
    }
}

/// The foot every view has: where model files are kept.
fn foot(m: &AppModel, out: &mut Vec<Item>) {
    if let Some(dir) = &m.models.models_dir {
        out.push(text(
            "foot",
            words::fill(words::FILES_KEPT_IN, &[("dir", &super::local::tilde(dir))]),
        ));
    }
}

pub(crate) fn items(m: &AppModel, t: &TerminalState) -> Vec<Item> {
    let mut out = Vec::new();
    if let Some(i) = details(m, t) {
        details_items(m, t, i, &mut out);
        return out;
    }
    head(m, t, &mut out);
    match view(t) {
        ModelsView::Library => library(m, t, &mut out),
        ModelsView::Discover => discover(m, t, &mut out),
        ModelsView::Activity => activity(m, t, &mut out),
    }
    out
}

// ---------------------------------------------------------------------------------------
// Library
// ---------------------------------------------------------------------------------------

/// The letters of a local model, by its state.
fn model_acts(m: &AppModel, i: &InstalledModel) -> Vec<Act> {
    let s = &m.models;
    let state = s.state_of(&i.id);
    let bench = if s.benching(&i.id) {
        MEASURING_SHORT
    } else {
        words::BENCHMARK
    };
    let default = (!s.is_default(i)).then(|| Act::new('d', words::MAKE_DEFAULT, Does::Run));
    let remove = format!("{}…", words::REMOVE.trim_end_matches('…'));
    let mut acts = match state {
        ModelState::Stopped => vec![
            Some(Act::new('r', words::RUN, Does::Run)),
            Some(Act::new('b', bench, Does::Run)),
            default,
            Some(Act::new('x', remove, Does::Remove)),
        ],
        ModelState::Running => vec![
            Some(Act::new('s', words::STOP, Does::Run)),
            Some(Act::new('b', bench, Does::Run)),
            default,
        ],
        ModelState::Loading => vec![Some(Act::new('x', words::CANCEL, Does::Remove))],
        ModelState::Failed(_) => vec![
            Some(Act::new('r', words::TRY_AGAIN, Does::Run)),
            Some(Act::new('x', remove, Does::Remove)),
        ],
    };
    acts.retain(Option::is_some);
    acts.into_iter().flatten().collect()
}

fn library(m: &AppModel, _t: &TerminalState, out: &mut Vec<Item>) {
    let s = &m.models;
    let Some(o) = &s.overview else {
        return;
    };
    if o.installed.is_empty() {
        out.push(text("empty", words::NO_LOCAL_MODELS));
        out.push(text("empty.note", EMPTY_NOTE));
        out.push(Item {
            id: "+browse".into(),
            kind: Kind::Button,
            value: words::BROWSE_CATALOG.into(),
            acts: vec![Act::new('g', words::ADD_GGUF, Does::Run)],
            ..Item::default()
        });
    }
    for i in &o.installed {
        let state = s.state_of(&i.id);
        let mut label = i.id.clone();
        if s.is_default(i) {
            label = format!("{label} · {}", words::DEFAULT.to_lowercase());
        }
        let mut value = vec![state_words(&state).to_string()];
        if i.bytes > 0 && !matches!(state, ModelState::Failed(_)) {
            value.push(format::bytes(i.bytes));
        }
        let server = s.running_server(&i.id);
        let mut lines = Vec::new();
        match &state {
            ModelState::Running => {
                if let Some(c) = server.and_then(|r| r.ctx).or(i.ctx) {
                    value.push(ctx_k(c));
                }
                let sessions = server.map_or(0, |r| r.sessions.len());
                let facts = s.card_facts(&i.id, sessions);
                if !facts.is_empty() {
                    lines.push(facts.join(" · "));
                }
            }
            ModelState::Stopped => {
                value.push(fit_name(i.fit).into());
                lines.extend(would_use(i));
            }
            ModelState::Loading => {
                if let Some(l) = s.load_view_of(&i.id, m.now) {
                    let seg = l.live().map_or("Start", |(seg, _)| seg.label());
                    value.push(format!("{seg} · {}", l.short()));
                }
            }
            ModelState::Failed(e) => lines.push(e.clone()),
        }
        if reads_images(m, &i.id) {
            value.push(READS_IMAGES.into());
        }
        out.push(Item {
            id: format!("model:{}", i.id),
            kind: Kind::Block,
            label,
            value: value.join(" · "),
            lines,
            acts: model_acts(m, i),
            ..Item::default()
        });
    }
    if !o.installed.is_empty() {
        out.push(Item {
            id: "+add".into(),
            kind: Kind::AddEntry,
            label: ADD_A_MODEL.trim_start_matches("+ ").into(),
            ..Item::default()
        });
    }
    let cloud = s.cloud_lines();
    if !cloud.is_empty() {
        out.push(Item {
            id: "cloud".into(),
            kind: Kind::Heading,
            label: words::CLOUD.into(),
            ..Item::default()
        });
        for c in cloud {
            out.push(Item {
                id: format!("cloud:{}", c.group),
                kind: Kind::Fact,
                depth: 1,
                label: c.words(),
                value: c
                    .default
                    .map(|d| format!("{}: {d}", words::DEFAULT.to_lowercase()))
                    .unwrap_or_default(),
                ..Item::default()
            });
        }
    }
    foot(m, out);
}

fn fit_name(fit: Fit) -> &'static str {
    match fit {
        Fit::Fits => "Fits",
        Fit::Tight => "Tight",
        Fit::NoFit => "Too big",
        Fit::Unknown => "Unknown",
    }
}

fn reads_images(m: &AppModel, id: &str) -> bool {
    m.models
        .row(&format!("local/{id}"))
        .and_then(|r| r.hint.as_deref())
        .is_some_and(|h| h.contains(READS_IMAGES))
}

// ---------------------------------------------------------------------------------------
// A model's details
// ---------------------------------------------------------------------------------------

/// "4K 8K 16K 32K [64K] 128K", Automatic first.
pub fn ctx_line(own: Option<u32>, on: Option<u32>) -> String {
    let mut parts = vec![if on.is_none() {
        format!("[{}]", words::AUTOMATIC)
    } else {
        words::AUTOMATIC.to_string()
    }];
    for c in ModelsState::ctx_steps(own) {
        let w = ctx_k(c);
        parts.push(if on == Some(c) { format!("[{w}]") } else { w });
    }
    parts.join("  ")
}

/// "f16 [q8_0] q4_0".
pub fn kv_line(on: &str) -> String {
    KV_TYPES
        .iter()
        .map(|k| {
            if *k == on {
                format!("[{k}]")
            } else {
                k.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("  ")
}

/// The context size and cache the details show: what is tried, else what the model runs or
/// would run with.
pub fn current(m: &AppModel, t: &TerminalState, i: &InstalledModel) -> (Option<u32>, String) {
    let (ctx, kv) = tried(t);
    let plan = i.plan.as_ref();
    let own_ctx = m
        .models
        .running_server(&i.id)
        .and_then(|r| r.ctx)
        .or(i.ctx)
        .or(plan.map(|p| p.ctx));
    let own_kv = m
        .models
        .running_server(&i.id)
        .and_then(|r| r.memory.as_ref())
        .or(plan)
        .map_or("f16".to_string(), |p| p.kv.clone());
    (ctx.unwrap_or(own_ctx), kv.unwrap_or(own_kv))
}

fn details_items(m: &AppModel, t: &TerminalState, i: &InstalledModel, out: &mut Vec<Item>) {
    let s = &m.models;
    let state = s.state_of(&i.id);
    let server = s.running_server(&i.id);
    let acts = {
        let mut a = model_acts(m, i);
        a.push(Act::new('l', words::SERVER_LOG, Does::Run));
        a
    };
    out.push(Item {
        value: state_words(&state).into(),
        ..text(
            "head.back",
            format!("‹ {}   {}", words::MODEL_MANAGER, i.id),
        )
    });
    let file = std::path::Path::new(&i.path)
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut meta = vec![file, ModelsState::card_meta(i, server)];
    if let Some(r) = server {
        meta.push(format!("port {}", r.port));
    }
    out.push(text("head.meta", meta.join(" · ")));
    // Memory: the bar is drawn from the plan; these are its words.
    let plan = shown_plan(m, t, i);
    let (ctx_on, kv_on) = current(m, t, i);
    let mut lines = Vec::new();
    let mut value = String::new();
    match plan {
        Some(p) => {
            value = format::memory_of(p.used_mib(), p.budget_mib);
            lines.push(legend(p));
            lines.push(verdict_line(p));
            if state == ModelState::Stopped
                && let Some(w) = would_use(i)
            {
                lines.push(w);
            }
            if let Some(o) = &s.overview
                && let Some(w) = crate::app::models::leaves_little(o, i)
            {
                lines.push(w);
            }
        }
        None => lines.push(format!("◌ {WORKING}")),
    }
    out.push(Item {
        id: "memory".into(),
        kind: Kind::Text,
        label: MEMORY.into(),
        value,
        lines,
        acts,
        ..Item::default()
    });
    let own = s
        .running_server(&i.id)
        .and_then(|r| r.ctx)
        .or(i.ctx)
        .or(i.plan.as_ref().map(|p| p.ctx));
    out.push(Item {
        id: "ctx".into(),
        kind: Kind::Choice,
        label: words::CONTEXT_SIZE.into(),
        value: ctx_line(own, ctx_on),
        ..Item::default()
    });
    out.push(Item {
        id: "kv".into(),
        kind: Kind::Choice,
        label: KV_CACHE.into(),
        value: kv_line(&kv_on),
        ..Item::default()
    });
    let (reads, writes) = s.speeds(&i.id);
    let facts = format::speed_facts(reads, writes);
    let speeds = if facts.is_empty() {
        "—".to_string()
    } else {
        facts
            .iter()
            .map(|(w, v)| {
                let w = if *w == "Input" { "Reading" } else { "Writing" };
                format!("{w} {v}")
            })
            .collect::<Vec<_>>()
            .join(" · ")
    };
    out.push(Item {
        id: "speeds".into(),
        kind: Kind::Fact,
        label: SPEEDS.into(),
        value: speeds,
        lines: if facts.is_empty() {
            vec![UNMEASURED.into()]
        } else {
            Vec::new()
        },
        ..Item::default()
    });
    let mut sessions = Vec::new();
    if let Some(r) = server {
        for id in &r.sessions {
            let title = t
                .session
                .as_ref()
                .filter(|f| f.id.as_ref() == Some(id))
                .map(|f| f.title.clone())
                .unwrap_or_else(|| m.title(id));
            let line = if r.holder.as_ref() == Some(id) {
                format!("● {title} · {HAS_MODEL}")
            } else if r.queued.contains(id) {
                format!("◷ {title} · {WAITING}")
            } else {
                format!("· {title} · {USES_IT}")
            };
            sessions.push(line);
        }
    }
    if !sessions.is_empty() {
        out.push(Item {
            id: "sessions".into(),
            kind: Kind::Fact,
            label: words::SESSIONS_USING.into(),
            lines: sessions,
            ..Item::default()
        });
    }
    let log: Vec<String> = server
        .map(|r| r.log_tail.iter().rev().take(2).rev().cloned().collect())
        .unwrap_or_default();
    out.push(Item {
        id: "log".into(),
        kind: Kind::Fact,
        label: words::SERVER_LOG.into(),
        lines: if log.is_empty() {
            vec![LOG_EMPTY.into()]
        } else {
            log
        },
        acts: vec![Act::new('l', words::SERVER_LOG, Does::Run)],
        ..Item::default()
    });
}

/// The size or cache tried next: one step left or right of what is shown. Returns the
/// plan to ask the host for (the screen asks it after a pause of 150 ms), or `None` at
/// either end.
fn try_step(
    m: &AppModel,
    t: &mut TerminalState,
    i: &InstalledModel,
    what: &str,
    by: isize,
) -> Option<Effect> {
    let (ctx_on, kv_on) = current(m, t, i);
    match what {
        "ctx" => {
            let own = m
                .models
                .running_server(&i.id)
                .and_then(|r| r.ctx)
                .or(i.ctx)
                .or(i.plan.as_ref().map(|p| p.ctx));
            let mut steps: Vec<Option<u32>> = vec![None];
            steps.extend(ModelsState::ctx_steps(own).into_iter().map(Some));
            let at = steps.iter().position(|s| *s == ctx_on).unwrap_or(0) as isize;
            let next = (at + by).clamp(0, steps.len() as isize - 1) as usize;
            if next as isize == at {
                return None;
            }
            set(t, key::CTX, Some(&steps[next].unwrap_or(0).to_string()));
        }
        _ => {
            let at = KV_TYPES.iter().position(|k| *k == kv_on).unwrap_or(0) as isize;
            let next = (at + by).clamp(0, KV_TYPES.len() as isize - 1) as usize;
            if next as isize == at {
                return None;
            }
            set(t, key::KV, Some(KV_TYPES[next]));
        }
    }
    let (ctx, _) = tried(t);
    let (_, kv) = current(m, t, i);
    Some(Effect::PlanModel {
        model: i.id.clone(),
        ctx: ctx.flatten(),
        kv: Some(kv),
    })
}

/// The status line while a size is tried: "At 32K: ✓ Fits · would use 6.9 of 10.6 GB ·
/// working it out".
pub fn trying_words(m: &AppModel, t: &TerminalState) -> Option<String> {
    let i = details(m, t)?;
    let (ctx, kv) = tried(t);
    if ctx.is_none() && kv.is_none() {
        return None;
    }
    let (on, kv_on) = current(m, t, i);
    let size = on.map_or(words::AUTOMATIC.to_string(), ctx_k);
    let size = if kv.is_some() {
        format!("{size}, {kv_on}")
    } else {
        size
    };
    let mut parts = Vec::new();
    if let Some(p) = shown_plan(m, t, i) {
        parts.push(fit_words(ModelsState::plan_fit(p)).to_string());
        parts.push(format!(
            "would use {}",
            format::memory_of(p.used_mib(), p.budget_mib)
        ));
    }
    if shown_plan(m, t, i).is_none() {
        parts.push(WORKING.into());
    }
    Some(words::fill(
        AT_SIZE,
        &[("ctx", &size), ("verdict", &parts.join(" · "))],
    ))
}

// ---------------------------------------------------------------------------------------
// Discover
// ---------------------------------------------------------------------------------------

/// A catalog row's state at its right: "Download", "Run", "✓ Installed", "◌ 42 %",
/// "Loading", "Running".
fn catalog_state(m: &AppModel, c: &CatalogEntry) -> String {
    let s = &m.models;
    if let Some(p) = s.catalog_progress(c) {
        return format!("◌ {} %", (p * 100.0).round() as u32);
    }
    match s.installed_of(c) {
        Some(i) => match s.state_of(&i.id) {
            ModelState::Running => "Running".into(),
            ModelState::Loading => "Loading".into(),
            _ if c.installed => format!("✓ {}", words::INSTALLED),
            _ => words::RUN.into(),
        },
        None => words::DOWNLOAD.into(),
    }
}

fn catalog_item(m: &AppModel, c: &CatalogEntry, too_big: bool) -> Item {
    let s = &m.models;
    let open = s.open.contains(&c.id);
    let glyph = if open { "▾" } else { "▸" };
    let verdict = format!(
        "{} {}",
        match c.fit {
            Fit::Fits => "✓",
            Fit::Tight => "!",
            Fit::NoFit => "✗",
            Fit::Unknown => "?",
        },
        ModelsState::verdict(c)
    );
    let mut acts = Vec::new();
    let installed = s.installed_of(c);
    if !too_big {
        if installed.is_some() {
            acts.push(Act::new('r', words::RUN, Does::Run));
        } else if s.catalog_progress(c).is_none() {
            acts.push(Act::new('d', words::DOWNLOAD, Does::Run));
        }
    }
    Item {
        id: format!("cat:{}", c.id),
        kind: Kind::Block,
        label: format!("{glyph} {}", c.name),
        value: if too_big {
            verdict.clone()
        } else {
            catalog_state(m, c)
        },
        lines: vec![
            format!("{} · from {:.1} GB · {verdict}", c.license, c.smallest_gb),
            c.about.clone(),
        ],
        disabled: too_big.then(|| TOO_BIG_NOTE.into()),
        acts,
        ..Item::default()
    }
}

/// The file table of an open row (or of a Hugging Face address looked up).
fn file_items(m: &AppModel, key: &str, spec: &str, out: &mut Vec<Item>) {
    let s = &m.models;
    match s.files.get(key) {
        Some(FileList::Reading) | None => {
            out.push(Item {
                depth: 1,
                ..text(
                    &format!("files:{key}"),
                    format!("◌ {}", words::READING_FILES),
                )
            });
        }
        Some(FileList::Failed(e)) => {
            out.push(Item {
                depth: 1,
                ..text(&format!("files:{key}"), e.clone())
            });
        }
        Some(FileList::Ready(f)) => {
            let picked = s.picked(key);
            for (n, file) in f.files.iter().enumerate() {
                let mut value = vec![format::bytes(file.size), file_fit(file)];
                if f.recommended == Some(n) {
                    value.push(words::RECOMMENDED.into());
                }
                out.push(Item {
                    id: format!("file:{key}:{n}"),
                    kind: Kind::Radio(picked == Some(n)),
                    depth: 1,
                    label: file.label.clone(),
                    value: value.join(" · "),
                    ..Item::default()
                });
            }
            if let Some(p) = picked.and_then(|n| f.files.get(n)) {
                out.push(Item {
                    id: format!("dl:{key}"),
                    kind: Kind::Button,
                    depth: 1,
                    value: words::fill(words::DOWNLOAD_SIZE, &[("size", &format::bytes(p.size))]),
                    lines: recommended_because(f).into_iter().collect(),
                    acts: vec![Act::new('d', words::DOWNLOAD, Does::Run)],
                    tag: Some(spec.to_string()),
                    ..Item::default()
                });
            }
        }
    }
}

fn discover(m: &AppModel, t: &TerminalState, out: &mut Vec<Item>) {
    let s = &m.models;
    let query = get(t, key::QUERY).unwrap_or_default();
    out.push(Item {
        id: "search".into(),
        kind: Kind::TextValue,
        label: SEARCH_LABEL.into(),
        value: if query.is_empty() {
            SEARCH_PLACEHOLDER.into()
        } else {
            query.to_string()
        },
        ..Item::default()
    });
    if let Some(addr) = ModelsState::hf_address(query) {
        out.push(Item {
            id: "lookup".into(),
            kind: Kind::Button,
            depth: 1,
            value: LOOK_UP_HF.into(),
            tag: Some(addr.clone()),
            ..Item::default()
        });
        if s.lookup == addr && s.files.contains_key(LOOKUP) {
            file_items(m, LOOKUP, &addr, out);
        }
    }
    let on = filters(t);
    let chips: Vec<String> = filter_names()
        .iter()
        .map(|(k, label)| {
            let mark = if on.contains(k) { "[x]" } else { "[ ]" };
            format!("{mark} {label}")
        })
        .collect();
    out.push(Item {
        id: "filters".into(),
        kind: Kind::Choice,
        label: FILTERS.into(),
        value: chips.join("  "),
        acts: vec![Act::new('f', FILTERS, Does::Run)],
        ..Item::default()
    });
    if s.overview.is_none() {
        foot(m, out);
        return;
    }
    // The models too big for this computer are folded into one line, whatever "Fits
    // this computer" says.
    let (fitting, _) = s.discover(&on, query);
    let others: Vec<&str> = on.iter().copied().filter(|f| *f != "fits").collect();
    let (_, too_big) = s.discover(&others, query);
    if fitting.is_empty() && too_big.is_empty() {
        out.push(text("nomatch", words::NO_MODEL_MATCHES));
        out.push(text("nomatch.note", NO_MATCH_NOTE));
        out.push(Item {
            id: "+clear".into(),
            kind: Kind::Button,
            value: CLEAR_FILTERS.into(),
            ..Item::default()
        });
    }
    for c in &fitting {
        out.push(catalog_item(m, c, false));
        if s.open.contains(&c.id) {
            file_items(m, &c.id, &c.id, out);
        }
    }
    if !too_big.is_empty() {
        if s.show_too_big {
            for c in &too_big {
                out.push(catalog_item(m, c, true));
            }
        } else {
            let label = match too_big.len() {
                1 => HIDDEN_ONE.to_string(),
                n => words::fill(HIDDEN, &[("n", &n.to_string())]),
            };
            out.push(Item {
                id: "+too-big".into(),
                kind: Kind::Block,
                label,
                value: "✗ Too big".into(),
                acts: vec![Act::new('\n', words::SHOW, Does::Run)],
                ..Item::default()
            });
        }
    }
    out.push(Item {
        id: "+add-gguf".into(),
        kind: Kind::Button,
        value: words::ADD_GGUF.into(),
        ..Item::default()
    });
    foot(m, out);
}

/// Discover's filters by key and label, with the terminal's "Fits this computer".
pub fn filter_names() -> [(&'static str, &'static str); 4] {
    let mut f = ModelsState::FILTERS;
    f[0].1 = ModelsState::fits_label(true);
    f
}

// ---------------------------------------------------------------------------------------
// Activity
// ---------------------------------------------------------------------------------------

/// A download's word at its right: "42 %", "Paused", "◌", "✗", "✓".
fn download_state(d: &ModelDownload) -> String {
    match &d.state {
        PullState::Downloading => format!("{} %", d.percent()),
        PullState::Paused => "Paused".into(),
        PullState::Verifying => "◌".into(),
        PullState::Failed(_) => "✗".into(),
        PullState::Finished { .. } => "✓".into(),
    }
}

fn activity(m: &AppModel, t: &TerminalState, out: &mut Vec<Item>) {
    let s = &m.models;
    let list = s.activity();
    if list.is_empty() {
        out.push(text("empty", words::NO_ACTIVITY));
        out.push(text("empty.note", NO_ACTIVITY_NOTE));
        return;
    }
    for a in &list {
        let id = format!("act:{}", a.seq);
        if let Some(d) = a.download {
            let mut lines = vec![d.facts()];
            if let Some(more) = d.detail() {
                lines[0] = format!("{} {more}", lines[0]);
            }
            let mut acts: Vec<Act> = d
                .buttons()
                .iter()
                .filter_map(|b| match b {
                    PullButton::Pause => Some(Act::new('p', b.label(), Does::Run)),
                    PullButton::Resume => Some(Act::new('p', b.label(), Does::Run)),
                    PullButton::Cancel => Some(Act::new('x', b.label(), Does::Remove)),
                    PullButton::Retry => Some(Act::new('r', b.label(), Does::Run)),
                    PullButton::Remove => Some(Act::new('x', b.label(), Does::Remove)),
                    PullButton::StartSession => t
                        .session
                        .is_some()
                        .then(|| Act::new('n', words::USE_IN_THIS_SESSION, Does::Run)),
                })
                .collect();
            if let PullState::Finished { model: Some(model) } = &d.state
                && t.session.is_none()
            {
                lines.push(words::fill(words::START_IT_WITH, &[("model", model)]));
                acts.push(Act::new('c', words::COPY, Does::Copy));
            }
            out.push(Item {
                id,
                kind: Kind::Block,
                label: d.title().to_string(),
                value: download_state(d),
                lines,
                acts,
                ..Item::default()
            });
        } else if let Some(l) = a.load {
            let (lines, acts) = match l.words() {
                Some(w) => (vec![w], Vec::new()),
                None => (
                    vec![
                        s.load_view_of(&l.model, m.now)
                            .map(|v| v.words)
                            .unwrap_or_else(|| format!("Loading {}", l.model)),
                    ],
                    vec![Act::new('x', words::CANCEL, Does::Remove)],
                ),
            };
            out.push(Item {
                id,
                kind: Kind::Block,
                label: format!("local/{}", l.model),
                lines,
                acts,
                ..Item::default()
            });
        } else if let Some((model, b)) = a.bench {
            let line = match b {
                BenchState::Running { .. } => MEASURING.to_string(),
                BenchState::Done { read_tps, gen_tps } => format!(
                    "Input {} · Output {}",
                    format::speed(*read_tps),
                    format::speed(*gen_tps)
                ),
                BenchState::Failed(e) => e.clone(),
            };
            out.push(Item {
                id,
                kind: Kind::Block,
                label: words::fill(BENCH_OF, &[("model", model)]),
                lines: vec![line],
                ..Item::default()
            });
        }
    }
    if s.downloads.iter().any(ModelDownload::is_finished) {
        out.push(Item {
            id: "+clear".into(),
            kind: Kind::Button,
            value: words::CLEAR_FINISHED.into(),
            ..Item::default()
        });
    }
}

/// The activity row of an item id (`act:<seq>`).
fn activity_of<'a>(m: &'a AppModel, id: &str) -> Option<crate::app::models::ActivityItem<'a>> {
    let seq: u64 = id.strip_prefix("act:")?.parse().ok()?;
    m.models.activity().into_iter().find(|a| a.seq == seq)
}

// ---------------------------------------------------------------------------------------
// Detail and input
// ---------------------------------------------------------------------------------------

pub(crate) fn detail(m: &AppModel, t: &TerminalState, item: &Item) -> Detail {
    let mut d = Detail {
        title: item.label.clone(),
        acts: item.acts.clone(),
        ..Detail::default()
    };
    if !item.value.is_empty() {
        d.facts.push(("Value".into(), item.value.clone()));
    }
    for l in &item.lines {
        d.notes.push(l.clone());
    }
    if let Some(r) = &item.disabled {
        d.help = r.clone();
    }
    match item.id.as_str() {
        "ctx" | "kv" => {
            d.help = trying_words(m, t)
                .unwrap_or_else(|| format!("← → try another · Enter {}", words::USE_IT));
            d.facts.push((
                words::APPLIES.into(),
                crate::app::settings::Applies::NextLoad.words().into(),
            ));
        }
        id if id.starts_with("model:") => d.help = words::DETAILS.into(),
        _ => {}
    }
    if item.acts.iter().any(|a| a.key == 'b') && d.help.is_empty() {
        d.help = BENCH_HELP.into();
    }
    d
}

/// Go to a view of the model manager.
fn go(v: ModelsView) -> Step {
    Step::Ask(Ask::Go(Page::Models(v)))
}

fn models(a: ModelsAction) -> Step {
    Step::Do(vec![UiAction::Models(a)])
}

/// What a local model's letter does.
fn model_input(m: &AppModel, i: &InstalledModel, c: char) -> Step {
    let s = &m.models;
    let state = s.state_of(&i.id);
    let id = i.id.clone();
    match (c, &state) {
        ('r', ModelState::Stopped | ModelState::Failed(_)) => models(ModelsAction::Run(id)),
        ('s', ModelState::Running) => {
            let sessions = s.running_server(&id).map_or(0, |r| r.sessions.len());
            let stop = models(ModelsAction::Stop(id));
            match ModelsState::stop_question(sessions) {
                Some(q) => {
                    super::rows::confirm(format!("{} {}?", words::STOP, i.id), Some(&q), stop)
                }
                None => stop,
            }
        }
        ('x', ModelState::Loading) => models(ModelsAction::Stop(id)),
        ('x', ModelState::Stopped | ModelState::Failed(_)) => {
            let size = format::bytes(i.bytes);
            super::rows::confirm(
                words::fill(words::REMOVE_MODEL, &[("id", &i.id)]),
                Some(&words::fill(words::REMOVE_MODEL_DETAIL, &[("size", &size)])),
                models(ModelsAction::RemoveModel(id)),
            )
        }
        ('b', ModelState::Stopped | ModelState::Running) if !s.benching(&id) => {
            models(ModelsAction::bench(&id))
        }
        ('d', _) if !s.is_default(i) => models(ModelsAction::MakeDefault(i.model.clone())),
        ('l', _) => {
            let log = s
                .running_server(&id)
                .map(|r| r.log_tail.join("\n"))
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| LOG_EMPTY.into());
            Step::Show {
                title: words::SERVER_LOG.into(),
                text: log,
            }
        }
        _ => Step::Nothing,
    }
}

/// Letters every view has: the views, "Add a .gguf file…", "Add a model…".
fn page_input(t: &mut TerminalState, input: &Input) -> Option<Step> {
    match input {
        Input::Act('1') => Some(go(ModelsView::Library)),
        Input::Act('2') => Some(go(ModelsView::Discover)),
        Input::Act('3') => Some(go(ModelsView::Activity)),
        Input::Act('a') if view(t) == ModelsView::Library => Some(go(ModelsView::Discover)),
        Input::Act('g') => Some(Step::Edit(Editor::Path {
            folder: false,
            text: String::new(),
        })),
        _ => None,
    }
}

pub(crate) fn input(m: &AppModel, t: &mut TerminalState, item: &Item, input: Input) -> Step {
    // A path for "Add a .gguf file…" comes back on whatever item asked for it.
    if let Input::Text(path) = &input
        && item.id != "search"
    {
        let path = super::expand_home(path.trim());
        if item.id == "+llama" {
            return Step::Ask(Ask::Run(Effect::SetServerBinary(path)));
        }
        return Step::Ask(Ask::Run(Effect::AddLocalModel(path)));
    }
    // A model's details.
    if let Some(i) = details(m, t) {
        let i = i.clone();
        return match (&input, item.id.as_str()) {
            (Input::Act(c @ ('←' | '→')), w @ ("ctx" | "kv")) => {
                let by = if *c == '←' { -1 } else { 1 };
                match try_step(m, t, &i, w, by) {
                    Some(e) => Step::Ask(Ask::Run(e)),
                    None => Step::Nothing,
                }
            }
            (Input::Enter, "ctx") => match current(m, t, &i).0 {
                Some(n) => Step::Do(vec![UiAction::ChangeLocalModel {
                    model: i.id.clone(),
                    change: LocalModelChange::Context(n),
                }]),
                None => Step::Say(AUTOMATIC_NOT_SAVED.into()),
            },
            (Input::Enter, "kv") => Step::Do(vec![UiAction::ChangeLocalModel {
                model: i.id.clone(),
                change: LocalModelChange::KvCache(current(m, t, &i).1),
            }]),
            (Input::Enter, "log") => model_input(m, &i, 'l'),
            (Input::Act('\u{1b}'), _) | (Input::Cancel, _) => {
                close_details(t);
                Step::Nothing
            }
            (Input::Act(c), _) => model_input(m, &i, *c),
            _ => Step::Nothing,
        };
    }
    if let Some(step) = page_input(t, &input) {
        return step;
    }
    let id = item.id.as_str();
    if let Some(mid) = id.strip_prefix("model:") {
        let Some(i) = installed(m, mid).cloned() else {
            return Step::Nothing;
        };
        return match input {
            Input::Enter => {
                set(t, key::DETAILS, Some(mid));
                set(t, key::CTX, None);
                set(t, key::KV, None);
                Step::Nothing
            }
            Input::Act(c) => model_input(m, &i, c),
            _ => Step::Nothing,
        };
    }
    if let Some(cid) = id.strip_prefix("cat:") {
        let Some(c) = m
            .models
            .overview
            .as_ref()
            .and_then(|o| o.catalog.iter().find(|c| c.id == cid))
        else {
            return Step::Nothing;
        };
        if c.fit == Fit::NoFit {
            return Step::Say(TOO_BIG_NOTE.into());
        }
        return match input {
            Input::Enter | Input::Space => models(ModelsAction::ToggleRow(cid.into())),
            Input::Act('d') if m.models.installed_of(c).is_none() => {
                models(ModelsAction::Download {
                    spec: cid.into(),
                    file: None,
                })
            }
            Input::Act('r') => match m.models.installed_of(c) {
                Some(i) => models(ModelsAction::Run(i.id.clone())),
                None => Step::Nothing,
            },
            _ => Step::Nothing,
        };
    }
    if let Some(rest) = id.strip_prefix("file:") {
        let Some((key, n)) = rest.rsplit_once(':') else {
            return Step::Nothing;
        };
        let n: usize = n.parse().unwrap_or(0);
        return match input {
            Input::Enter | Input::Space => models(ModelsAction::PickFile {
                row: key.into(),
                file: n,
            }),
            _ => Step::Nothing,
        };
    }
    if let Some(key) = id.strip_prefix("dl:") {
        if !matches!(input, Input::Enter | Input::Act('d')) {
            return Step::Nothing;
        }
        let spec = item.tag.clone().unwrap_or_else(|| key.to_string());
        let file = match m.models.files.get(key) {
            Some(FileList::Ready(f)) => m
                .models
                .picked(key)
                .and_then(|n| f.files.get(n))
                .map(|f| f.label.clone()),
            _ => None,
        };
        return models(ModelsAction::Download { spec, file });
    }
    if id.starts_with("act:") {
        return activity_input(m, t, id, input);
    }
    match (id, input) {
        ("+llama", Input::Act('h') | Input::Enter) => Step::Do(vec![UiAction::Copy {
            text: INSTALL_COMMAND.into(),
            said: COPIED_INSTALL.into(),
        }]),
        ("+llama", Input::Act('l')) => Step::Edit(Editor::Path {
            folder: false,
            text: String::new(),
        }),
        ("+add", Input::Enter) | ("+browse", Input::Enter) => go(ModelsView::Discover),
        ("+browse", Input::Act('g')) | ("+add-gguf", Input::Enter) => Step::Edit(Editor::Path {
            folder: false,
            text: String::new(),
        }),
        ("search", Input::Enter) | (_, Input::Act('/')) if view(t) == ModelsView::Discover => {
            Step::Edit(Editor::Text {
                placeholder: SEARCH_PLACEHOLDER.into(),
                text: get(t, key::QUERY).unwrap_or_default().to_string(),
            })
        }
        ("search", Input::Text(q)) => {
            let q = q.trim();
            set(t, key::QUERY, (!q.is_empty()).then_some(q));
            Step::Nothing
        }
        ("lookup", Input::Enter) => match &item.tag {
            Some(addr) => models(ModelsAction::LookUp(addr.clone())),
            None => Step::Nothing,
        },
        ("filters", Input::Enter | Input::Act('f')) | (_, Input::Act('f'))
            if view(t) == ModelsView::Discover =>
        {
            let on = filters(t);
            Step::Edit(Editor::Choice {
                title: FILTERS.into(),
                choices: filter_names()
                    .iter()
                    .map(|(k, l)| {
                        let mark = if on.contains(k) { "[x]" } else { "[ ]" };
                        (format!("{mark} {l}"), None)
                    })
                    .collect(),
                at: 0,
                filter: false,
            })
        }
        ("filters", Input::Pick(n)) => {
            let mut on: Vec<String> = filters(t).iter().map(|s| s.to_string()).collect();
            if let Some((k, _)) = filter_names().get(n) {
                if let Some(at) = on.iter().position(|x| x == k) {
                    on.remove(at);
                } else {
                    on.push(k.to_string());
                }
            }
            set(t, key::FILTERS, Some(&on.join(",")));
            Step::Nothing
        }
        ("+clear", Input::Enter) if view(t) == ModelsView::Discover => {
            set(t, key::FILTERS, Some(""));
            set(t, key::QUERY, None);
            Step::Nothing
        }
        ("+too-big", Input::Enter) => models(ModelsAction::ShowTooBig(true)),
        ("+clear", Input::Enter) | (_, Input::Act('c')) if view(t) == ModelsView::Activity => {
            models(ModelsAction::ClearFinished)
        }
        _ => Step::Nothing,
    }
}

/// Leave a model's details for the list.
fn close_details(t: &mut TerminalState) {
    for k in [key::DETAILS, key::CTX, key::KV] {
        set(t, k, None);
    }
}

fn activity_input(m: &AppModel, t: &mut TerminalState, id: &str, input: Input) -> Step {
    let Some(a) = activity_of(m, id) else {
        return Step::Nothing;
    };
    if let Some(d) = a.download {
        let spec = d.spec.clone();
        return match (input, &d.state) {
            (Input::Act('p'), PullState::Downloading) => models(ModelsAction::Pause(spec)),
            (Input::Act('p'), PullState::Paused) => models(ModelsAction::Resume(spec)),
            (Input::Act('x'), PullState::Downloading | PullState::Paused) => {
                models(ModelsAction::Cancel(spec))
            }
            (Input::Act('r'), PullState::Failed(_)) => models(ModelsAction::Retry(spec)),
            (Input::Act('x'), PullState::Failed(_)) => models(ModelsAction::Remove(spec)),
            (Input::Act('n') | Input::Enter, PullState::Finished { model: Some(model) })
                if t.session.is_some() =>
            {
                match model.parse() {
                    Ok(model) => Step::Ask(Ask::Op(low_types::Op::SetModel { model })),
                    Err(_) => Step::Nothing,
                }
            }
            (Input::Act('c'), PullState::Finished { model: Some(model) }) => {
                Step::Ask(Ask::Copy(format!("low -m {model}")))
            }
            (Input::Act('c'), _) => models(ModelsAction::ClearFinished),
            _ => Step::Nothing,
        };
    }
    if let Some(l) = a.load
        && l.is_open()
        && input == Input::Act('x')
    {
        return models(ModelsAction::Stop(l.model.clone()));
    }
    if input == Input::Act('c') {
        return models(ModelsAction::ClearFinished);
    }
    Step::Nothing
}

#[cfg(test)]
#[path = "models_tests.rs"]
mod tests;
