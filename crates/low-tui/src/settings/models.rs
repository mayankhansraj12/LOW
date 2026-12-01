//! The model manager (plan-tui-settings 3.15): lane TUI-MODELS.
//!
//! The page's items, words and keys are `low_view::app::terminal`'s (its `models` page);
//! this draws them: the head with the views and the memory rail, the list, the download
//! bars and load stages, a model's details with its memory-fit bar, and the details beside
//! the Library at 110 columns and more. The context control's what-if is asked 150 ms
//! after the last ← or → ([`tick`]).

use super::chart;
use super::shell::{cut, g};
use super::{AppHost, Chrome, Focus, Reply, Screen, list};
use crate::style::Palette;
use crate::{KeyCode, KeyEvent};
use low_types::overview::{InstalledModel, MemoryPlan};
use low_view::app::terminal::{self, Ask, Input, Item, Kind, Page, Step, TerminalState};
use low_view::app::{AppModel, Effect, ModelsView, UiAction};
use low_view::app::{LoadSegment, ModelsAction, ModelsState, SegmentFill};
use low_view::{format, words};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthStr;

/// How long the what-if waits after the last move before it asks the host.
pub(crate) const PAUSE: Duration = Duration::from_millis(150);
/// From this width the Library shows the selected model's details beside the list.
pub(crate) const BESIDE: u16 = 110;
/// The details' column beside the Library.
const BESIDE_W: u16 = 46;

/// The `TerminalState::open` entries the page keeps (as `low_view`'s model manager page).
const DETAILS: &str = "models.details";
const CTX: &str = "models.ctx";
const KV: &str = "models.kv";
/// A what-if waiting for its pause: `<ms>|<model>|<ctx>|<kv>`.
const PENDING: &str = "models.pending";

fn get<'a>(t: &'a TerminalState, name: &str) -> Option<&'a str> {
    let lead = format!("{name}=");
    t.open.iter().find_map(|e| e.strip_prefix(&lead))
}

fn set(t: &mut TerminalState, name: &str, value: Option<String>) {
    let lead = format!("{name}=");
    t.open.retain(|e| !e.starts_with(&lead));
    if let Some(v) = value {
        t.open.insert(format!("{lead}{v}"));
    }
}

/// Milliseconds on this process's clock.
fn ms(at: Instant) -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    let start = *START.get_or_init(Instant::now);
    at.saturating_duration_since(start).as_millis() as u64
}

fn view(s: &Screen) -> ModelsView {
    match s.term.page {
        Page::Models(v) => v,
        _ => ModelsView::Library,
    }
}

/// The screen is shown: read the overview and the downloads once, and the models to
/// choose (for the cloud lines).
pub(crate) fn open(s: &mut Screen, host: &dyn AppHost) {
    s.focus = Focus::Rows;
    let v = view(s);
    s.dispatch(UiAction::Models(ModelsAction::Open(v)), host);
    s.dispatch(UiAction::Models(ModelsAction::Tab(v)), host);
    if !s.model.models.rows_read {
        s.run_effect(Effect::LoadModelRows, host);
    }
}

/// A key the screen takes before the rows do; `None`: the usual handling.
pub(crate) fn key(s: &mut Screen, key: KeyEvent, host: &dyn AppHost) -> Option<Reply> {
    key_at(s, key, host, Instant::now())
}

pub(crate) fn key_at(
    s: &mut Screen,
    key: KeyEvent,
    host: &dyn AppHost,
    now: Instant,
) -> Option<Reply> {
    let details = get(&s.term, DETAILS).is_some();
    match key.code {
        // Esc closes a model's details first.
        KeyCode::Esc if details => {
            for k in [DETAILS, CTX, KV, PENDING] {
                set(&mut s.term, k, None);
            }
            s.selected = None;
            Some(Reply::Stay)
        }
        // With nothing open, Esc leaves: the screen has no sections' column to go back to.
        KeyCode::Esc => Some(Reply::Close),
        // F5 is "Check again": the overview is read again.
        KeyCode::F(5) => {
            s.dispatch(UiAction::Models(ModelsAction::Load), host);
            Some(Reply::Stay)
        }
        KeyCode::Left | KeyCode::Right => {
            let items = s.items();
            s.settle(&items);
            let item = s.current(&items)?;
            if !details || !matches!(item.id.as_str(), "ctx" | "kv") {
                return Some(Reply::Stay);
            }
            let arrow = if key.code == KeyCode::Left {
                '←'
            } else {
                '→'
            };
            let step = terminal::input(&s.model, &mut s.term, &item, Input::Act(arrow));
            if let Step::Ask(Ask::Run(Effect::PlanModel { model, ctx, kv })) = step {
                let ctx = ctx.map(|c| c.to_string()).unwrap_or_default();
                let kv = kv.unwrap_or_default();
                set(
                    &mut s.term,
                    PENDING,
                    Some(format!("{}|{model}|{ctx}|{kv}", ms(now))),
                );
            }
            Some(Reply::Stay)
        }
        // `/` is Discover's search field.
        KeyCode::Char('/') if view(s) == ModelsView::Discover && !details => {
            let items = s.items();
            let search = items.iter().find(|i| i.id == "search")?.clone();
            s.selected = Some(search.id.clone());
            let step = terminal::input(&s.model, &mut s.term, &search, Input::Enter);
            Some(s.step_of(search, step, host))
        }
        _ => None,
    }
}

/// The key hints on the last line.
pub(crate) fn hints(s: &Screen, ascii: bool) -> Vec<String> {
    let arrows = g(ascii, "↑↓", "up/down");
    let items = s.items();
    let acts: Vec<String> = s
        .current(&items)
        .map(|i| {
            i.acts
                .iter()
                .filter(|a| a.key != '\n')
                .map(|a| format!("{} {}", a.key, a.label))
                .collect()
        })
        .unwrap_or_default();
    let mut v = vec![format!("{arrows} move")];
    if get(&s.term, DETAILS).is_some() {
        v.push(format!("{} try a size", g(ascii, "←→", "left/right")));
        v.push(format!("Enter {}", words::USE_IT));
        // The model's letters work wherever the cursor is.
        if let Some(mem) = items.iter().find(|i| i.id == "memory") {
            v.extend(mem.acts.iter().map(|a| format!("{} {}", a.key, a.label)));
        }
        v.push("? keys".into());
        v.push("Esc back".into());
        return v;
    }
    match view(s) {
        ModelsView::Library => {
            v.push(format!("Enter {}", words::DETAILS.to_lowercase()));
            v.extend(acts);
            v.push("1 2 3 view".into());
            v.push(format!("a {}", words::ADD_FROM_HF));
        }
        ModelsView::Discover => {
            v.push("Enter open or download".into());
            v.push("Space pick a file".into());
            v.extend(
                acts.into_iter()
                    .filter(|a| !a.starts_with("f ") && !a.starts_with("a ")),
            );
            v.push("f filters".into());
            v.push("/ search".into());
            v.push(format!("a {}", words::ADD_FROM_HF));
            v.push(format!("g {}", words::ADD_GGUF));
        }
        ModelsView::Activity => {
            v.extend(acts);
            v.push(format!("c {}", words::CLEAR_FINISHED));
            v.push("1 2 3 view".into());
        }
    }
    v.push("? keys".into());
    v.push("Esc back".into());
    v
}

/// Something runs that the screen shows moving.
pub(crate) fn busy(s: &Screen) -> bool {
    let m = &s.model.models;
    m.loading
        || m.active().next().is_some()
        || m.loads.iter().any(|l| l.is_open())
        || m.benches.values().any(|b| b.is_running())
        || get(&s.term, PENDING).is_some()
}

/// A tick of the run loop: the what-if is asked once its pause is over. Returns whether
/// there is something new to draw.
pub(crate) fn tick(s: &mut Screen, host: &dyn AppHost) -> bool {
    tick_at(s, host, Instant::now())
}

pub(crate) fn tick_at(s: &mut Screen, host: &dyn AppHost, now: Instant) -> bool {
    let moving = busy(s);
    let Some(p) = get(&s.term, PENDING).map(str::to_string) else {
        return moving;
    };
    let mut parts = p.splitn(4, '|');
    let at: u64 = parts.next().and_then(|t| t.parse().ok()).unwrap_or(0);
    if ms(now) < at + PAUSE.as_millis() as u64 {
        return moving;
    }
    let model = parts.next().unwrap_or_default().to_string();
    let ctx = parts.next().and_then(|c| c.parse().ok());
    let kv = parts.next().filter(|k| !k.is_empty()).map(str::to_string);
    set(&mut s.term, PENDING, None);
    s.run_effect(Effect::PlanModel { model, ctx, kv }, host);
    true
}

// ---------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------

fn line(f: &mut Frame, area: Rect, y: &mut u16, spans: Vec<Span<'static>>) {
    if *y < area.y + area.height {
        f.render_widget(
            Paragraph::new(Line::from(spans)),
            Rect::new(area.x, *y, area.width, 1),
        );
    }
    *y += 1;
}

/// `left` and `right` on one line of `w` cells, `right` against the end.
fn ends(left: &str, right: &str, w: usize, ascii: bool) -> (String, String) {
    let right = cut(right, w.saturating_sub(2), ascii);
    let room = w.saturating_sub(right.width() + 2);
    let left = cut(left, room.max(1), ascii);
    let pad = w.saturating_sub(left.width() + right.width() + 1);
    (format!("{left}{}", " ".repeat(pad)), format!("{right} "))
}

fn txt(t: &str, ascii: bool) -> String {
    if ascii {
        chart::ascii(t)
    } else {
        t.to_string()
    }
}

/// The installed model of an id.
fn installed<'a>(m: &'a AppModel, id: &str) -> Option<&'a InstalledModel> {
    m.models
        .overview
        .as_ref()?
        .installed
        .iter()
        .find(|i| i.id == id)
}

/// The plan the details show (as `low_view`'s page works it out): the host's answer to the
/// size and cache tried, else the model's own.
fn plan_of<'a>(
    m: &'a AppModel,
    t: &TerminalState,
    i: &'a InstalledModel,
) -> Option<&'a MemoryPlan> {
    let ctx = get(t, CTX).map(|c| c.parse::<u32>().ok().filter(|n| *n > 0));
    let kv = get(t, KV);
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

/// "Memory ▕████▓▓▒░░░▏ 7.9 of 10.6 GB": the fit bar, one fill a part.
fn fit_bar(p: &MemoryPlan, w: usize, ascii: bool) -> String {
    let words = format::memory_of(p.used_mib(), p.budget_mib);
    let bar_w = w.saturating_sub(words.width() + 12).clamp(8, 60);
    let parts = [p.weights_mib, p.kv_mib, p.compute_mib];
    format!(
        "Memory {}{}{} {words}",
        g(ascii, "▕", "["),
        chart::split(&parts, p.budget_mib, bar_w, ascii),
        g(ascii, "▏", "]")
    )
}

/// The head: the name and the views, this computer, the memory rail, what is under way.
fn head(
    s: &mut Screen,
    items: &[Item],
    f: &mut Frame,
    area: Rect,
    pal: &Palette,
    chrome: &Chrome,
) -> u16 {
    let w = area.width as usize;
    let a = chrome.ascii;
    let mut y = area.y;
    let narrow = area.width < 100;
    for item in items.iter().filter(|i| i.id.starts_with("head.")) {
        match item.id.as_str() {
            "head.title" => {
                let (l, r) = ends(&format!(" {}", item.label), &item.value, w, a);
                line(
                    f,
                    area,
                    &mut y,
                    vec![
                        Span::styled(l, pal.text().add_modifier(Modifier::BOLD)),
                        Span::styled(r, pal.text()),
                    ],
                );
            }
            "head.machine" if view(s) == ModelsView::Discover && narrow => {}
            "head.machine" => {
                let button = format!("( {} )", item.value);
                let text = txt(&item.label, a);
                if text.width() + button.width() + 3 <= w {
                    let (l, r) = ends(&format!(" {text}"), &button, w, a);
                    line(
                        f,
                        area,
                        &mut y,
                        vec![Span::styled(l, pal.muted()), Span::styled(r, pal.text())],
                    );
                } else {
                    // The version goes to a second line, with the button.
                    let (first, rest) = match text.rsplit_once(" · llama.cpp ") {
                        Some((a1, v)) => (a1.to_string(), format!("llama.cpp {v}")),
                        None => (text.clone(), String::new()),
                    };
                    line(
                        f,
                        area,
                        &mut y,
                        vec![Span::styled(cut(&format!(" {first}"), w, a), pal.muted())],
                    );
                    let (l, r) = ends(&format!(" {rest}"), &button, w, a);
                    line(
                        f,
                        area,
                        &mut y,
                        vec![Span::styled(l, pal.muted()), Span::styled(r, pal.text())],
                    );
                }
            }
            "head.rail" if view(s) == ModelsView::Discover && narrow => {}
            "head.rail" => {
                let Some((budget, parts)) = s.model.models.rail() else {
                    continue;
                };
                let used: u64 = parts.iter().map(|(_, n)| n).sum();
                let words = if narrow {
                    format::memory_of(used, budget)
                } else {
                    item.value.clone()
                };
                let bar_w = w.saturating_sub(words.width() + 12).clamp(8, 60);
                let text = format!(
                    " Memory {}{}{} {words}",
                    g(a, "▕", "["),
                    chart::hbar(used as f64 / budget.max(1) as f64, bar_w, a),
                    g(a, "▏", "]")
                );
                line(
                    f,
                    area,
                    &mut y,
                    vec![Span::styled(cut(&text, w, a), pal.text())],
                );
            }
            _ => {
                line(
                    f,
                    area,
                    &mut y,
                    vec![Span::styled(
                        cut(&format!(" {}", txt(&item.label, a)), w, a),
                        pal.muted(),
                    )],
                );
            }
        }
    }
    y += 1;
    y.min(area.y + area.height) - area.y
}

/// The items as the list draws them: glyphs in ASCII, a download's bar and a load's
/// stages as lines of their own.
fn shown(s: &Screen, items: &[Item], width: usize, ascii: bool) -> Vec<Item> {
    let m = &s.model.models;
    let activity = m.activity();
    let mut out = Vec::new();
    for item in items.iter().filter(|i| !i.id.starts_with("head.")) {
        let mut item = item.clone();
        if let Some(seq) = item
            .id
            .strip_prefix("act:")
            .and_then(|n| n.parse::<u64>().ok())
            && let Some(a) = activity.iter().find(|a| a.seq == seq)
        {
            if let Some(d) = a.download
                && let Some(frac) = d.fraction()
                && !d.is_finished()
            {
                let bar_w = width.saturating_sub(12).min(100);
                let mut bar = format!(
                    "{}{}{}",
                    g(ascii, "▕", "["),
                    chart::hbar(f64::from(frac), bar_w, ascii),
                    g(ascii, "▏", "]")
                );
                // The rate of the last minute, at 100 columns and more.
                if width >= 100 && d.rates.len() > 2 {
                    let rates: Vec<f64> = d.rates.iter().map(|r| *r as f64).collect();
                    item.lines[0] = format!(
                        "{}   rate {}",
                        item.lines[0],
                        chart::spark(&rates, 20, ascii)
                    );
                    bar = bar.to_string();
                }
                item.lines.insert(0, bar);
            }
            if let Some(l) = a.load
                && l.is_open()
                && let Some(v) = m.load_view_of(&l.model, s.model.now)
            {
                item.lines[0] = format!("{}   {}", item.lines[0], stages(&v.segments, ascii));
            }
        }
        if ascii {
            item.label = chart::ascii(&item.label);
            item.value = chart::ascii(&item.value);
            item.lines = item.lines.iter().map(|l| chart::ascii(l)).collect();
        }
        // A Block's value is its state line; the list draws it at the right.
        if item.kind == Kind::Block && item.disabled.is_some() {
            item.value = txt(&item.value, ascii);
        }
        out.push(item);
    }
    out
}

/// "[ Start ████│ Read ████│ Load ██░░│ Warm ░░░░ ]".
fn stages(segments: &[(LoadSegment, SegmentFill); 4], ascii: bool) -> String {
    let parts: Vec<String> = segments
        .iter()
        .map(|(seg, fill)| {
            let share = match fill {
                SegmentFill::Passed => 1.0,
                SegmentFill::Live(Some(f)) => f64::from(*f),
                SegmentFill::Live(None) => 0.5,
                SegmentFill::Ahead => 0.0,
            };
            format!("{} {}", seg.label(), chart::hbar(share, 4, ascii))
        })
        .collect();
    format!("[ {} ]", parts.join(g(ascii, "│ ", "| ")))
}

pub(crate) fn draw(s: &mut Screen, f: &mut Frame, area: Rect, pal: &Palette, chrome: &Chrome) {
    if area.width < 4 || area.height == 0 {
        return;
    }
    let items = terminal::items(&s.model, &s.term, s.term.page);
    if get(&s.term, DETAILS).is_some() {
        details(s, &items, f, area, pal, chrome, true);
        return;
    }
    let used = head(s, &items, f, area, pal, chrome);
    let body = Rect::new(
        area.x,
        area.y + used,
        area.width,
        area.height.saturating_sub(used),
    );
    // The selected model's details beside the Library, at 110 columns and more.
    let beside = view(s) == ModelsView::Library
        && area.width >= BESIDE
        && s.selected
            .as_deref()
            .is_some_and(|id| id.starts_with("model:"));
    let (list_area, side) = if beside {
        let lw = area.width - BESIDE_W - 1;
        (
            Rect::new(body.x, body.y, lw, body.height),
            Some(Rect::new(body.x + lw + 1, body.y, BESIDE_W, body.height)),
        )
    } else {
        (body, None)
    };
    let list_items = shown(s, &items, list_area.width as usize, chrome.ascii);
    list::draw(s, &list_items, f, list_area, pal, chrome);
    if let Some(side) = side {
        let v = g(chrome.ascii, "│", "|");
        for y in side.y..side.y + side.height {
            f.render_widget(
                Paragraph::new(v).style(pal.border()),
                Rect::new(side.x - 1, y, 1, 1),
            );
        }
        let id = s
            .selected
            .as_deref()
            .and_then(|i| i.strip_prefix("model:"))
            .unwrap_or_default()
            .to_string();
        let mut t = s.term.clone();
        set(&mut t, DETAILS, Some(id));
        let side_items = terminal::items(&s.model, &t, s.term.page);
        details(s, &side_items, f, side, pal, chrome, false);
    }
}

/// A model's details: on a page of their own (`own`), or beside the Library.
fn details(
    s: &mut Screen,
    items: &[Item],
    f: &mut Frame,
    area: Rect,
    pal: &Palette,
    chrome: &Chrome,
    own: bool,
) {
    let w = area.width as usize;
    let a = chrome.ascii;
    let mut y = area.y;
    let id = items
        .iter()
        .find(|i| i.id == "head.back")
        .and_then(|i| i.label.rsplit("   ").next())
        .unwrap_or_default()
        .to_string();
    let Some(model) = installed(&s.model, &id).cloned() else {
        return;
    };
    let selected = if own { s.selected.clone() } else { None };
    for item in items {
        let style = |on: bool| if on { pal.selected() } else { pal.text() };
        let on = selected.as_deref() == Some(item.id.as_str());
        match item.id.as_str() {
            "head.back" => {
                let label = if own {
                    item.label.clone()
                } else {
                    item.label
                        .rsplit("   ")
                        .next()
                        .unwrap_or_default()
                        .to_string()
                };
                let (l, r) = ends(&format!(" {}", txt(&label, a)), &txt(&item.value, a), w, a);
                line(
                    f,
                    area,
                    &mut y,
                    vec![
                        Span::styled(l, pal.text().add_modifier(Modifier::BOLD)),
                        Span::styled(r, pal.text()),
                    ],
                );
            }
            "head.meta" => {
                line(
                    f,
                    area,
                    &mut y,
                    vec![Span::styled(
                        cut(&format!(" {}", item.label), w, a),
                        pal.muted(),
                    )],
                );
                y += 1;
            }
            "memory" => {
                if let Some(p) = plan_of(&s.model, &s.term, &model) {
                    let bar = fit_bar(p, w.saturating_sub(2), a);
                    line(
                        f,
                        area,
                        &mut y,
                        vec![Span::styled(cut(&format!(" {bar}"), w, a), style(on))],
                    );
                } else {
                    line(
                        f,
                        area,
                        &mut y,
                        vec![Span::styled(format!(" {}", item.label), style(on))],
                    );
                }
                for (n, l) in item.lines.iter().enumerate() {
                    let indent = if n == 0 { "   " } else { " " };
                    line(
                        f,
                        area,
                        &mut y,
                        vec![Span::styled(
                            cut(&format!("{indent}{}", txt(l, a)), w, a),
                            pal.muted(),
                        )],
                    );
                }
                y += 1;
            }
            "ctx" | "kv" => {
                let bar = if on { g(a, "▌", ">") } else { " " };
                let text = format!("{bar} {:<15}{}", item.label, item.value);
                if own {
                    s.hit
                        .rows
                        .push((Rect::new(area.x, y, area.width, 1), item.id.clone()));
                    if on && s.focus != Focus::Nav && s.popup.is_none() {
                        s.cursor = Some((area.x + 2, y));
                    }
                }
                line(
                    f,
                    area,
                    &mut y,
                    vec![Span::styled(cut(&text, w, a), style(on && own))],
                );
                if item.id == "kv" {
                    // At 100 columns the foot has no room for it: it goes here.
                    if own && area.width >= super::layout::THREE_PARTS {
                        let help = terminal::detail(&s.model, &s.term, item).help;
                        line(
                            f,
                            area,
                            &mut y,
                            vec![Span::styled(
                                cut(&format!("   {}", txt(&help, a)), w, a),
                                pal.muted(),
                            )],
                        );
                    }
                    y += 1;
                }
            }
            "speeds" => {
                let samples = s.model.models.speed_samples.get(&model.id);
                let spark = |v: Option<&std::collections::VecDeque<f32>>| {
                    v.filter(|v| v.len() > 1)
                        .map(|v| {
                            let v: Vec<f64> = v.iter().map(|x| f64::from(*x)).collect();
                            format!(" {}", chart::spark(&v, 10, a))
                        })
                        .unwrap_or_default()
                };
                let value = match samples {
                    Some(sm) if item.value != "—" => {
                        let parts: Vec<String> = item
                            .value
                            .split(" · ")
                            .map(|p| {
                                let spark = if p.starts_with("Reading") {
                                    spark(Some(&sm.reads))
                                } else {
                                    spark(Some(&sm.writes))
                                };
                                format!("{p}{spark}")
                            })
                            .collect();
                        parts.join("   ")
                    }
                    _ => item.value.clone(),
                };
                let mut text = format!(
                    "{} {:<11}{}",
                    if on { g(a, "▌", ">") } else { " " },
                    item.label,
                    txt(&value, a)
                );
                if let Some(l) = item.lines.first() {
                    text = format!("{text}  {l}");
                }
                if own {
                    s.hit
                        .rows
                        .push((Rect::new(area.x, y, area.width, 1), item.id.clone()));
                }
                line(
                    f,
                    area,
                    &mut y,
                    vec![Span::styled(cut(&text, w, a), style(on && own))],
                );
            }
            "sessions" | "log" => {
                let label = if item.id == "sessions" {
                    "Sessions"
                } else {
                    words::SERVER_LOG
                };
                for (n, l) in item.lines.iter().enumerate() {
                    let head = if n == 0 { label } else { "" };
                    let mark = if on && n == 0 { g(a, "▌", ">") } else { " " };
                    let text = format!("{mark} {head:<11}{}", txt(l, a));
                    if own && n == 0 {
                        s.hit
                            .rows
                            .push((Rect::new(area.x, y, area.width, 1), item.id.clone()));
                    }
                    line(
                        f,
                        area,
                        &mut y,
                        vec![Span::styled(
                            cut(&text, w, a),
                            if n == 0 {
                                style(on && own)
                            } else {
                                pal.muted()
                            },
                        )],
                    );
                }
            }
            _ => {}
        }
    }
    // The letters as buttons.
    if let Some(mem) = items.iter().find(|i| i.id == "memory") {
        y += 1;
        let buttons: Vec<String> = mem
            .acts
            .iter()
            .map(|act| {
                if own {
                    format!("( {} )", act.label)
                } else {
                    format!("{} {}", act.key, act.label)
                }
            })
            .collect();
        line(
            f,
            area,
            &mut y,
            vec![Span::styled(
                cut(&format!(" {}", buttons.join("  ")), w, a),
                pal.text(),
            )],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{KeyCode, KeyEvent, KeyModifiers};
    use low_view::app::{ModelState, Outcome, Route};
    use low_view::keymap::{Keymap, Platform};
    use std::sync::Mutex;

    /// A host that records effects and answers nothing.
    #[derive(Default)]
    struct Host(Mutex<Vec<Effect>>);

    impl AppHost for Host {
        fn run(&self, effect: Effect) -> Option<Outcome> {
            self.0.lock().unwrap().push(effect);
            None
        }
        fn project(&self) -> Option<low_types::ProjectId> {
            None
        }
    }

    fn overview() -> low_types::overview::ModelsOverview {
        serde_json::from_value(serde_json::json!({
            "machine": {"os": "macos", "os_version": "", "arch": "aarch64", "cpu": "Apple M5",
                "cpu_threads": 10, "ram_total_mb": 16384, "ram_available_mb": 4210,
                "apple_silicon": true, "gpus": [], "budget_mb": 10854,
                "server_binary": "/opt/homebrew/bin/llama-server"},
            "installed": [{"id": "granite", "model": "local/granite", "path": "/m/granite-Q4_K_M.gguf",
                "bytes": 2_000_000_000u64, "fit": "fits", "ctx": 65536,
                "plan": {"weights_mib": 1940, "kv_mib": 1150, "compute_mib": 433,
                         "budget_mib": 10854, "ctx": 65536, "kv": "f16"}}],
            "running": [], "catalog": []
        }))
        .unwrap()
    }

    fn screen(host: &Host) -> Screen {
        let mut s = Screen::new(Keymap::new(Platform::current()), None);
        s.model
            .apply(low_view::app::AppAction::Done(Outcome::Models {
                overview: Ok(Box::new(overview())),
                default_model: None,
                models_dir: "/m".into(),
            }));
        s.term.page = Page::Models(ModelsView::Library);
        s.model.route = Route::Models(ModelsView::Library);
        open(&mut s, host);
        s
    }

    fn press(s: &mut Screen, host: &Host, code: KeyCode, at: Instant) {
        let k = KeyEvent::new(code, KeyModifiers::NONE);
        if key_at(s, k, host, at).is_none() {
            s.on_key(k, host);
        }
    }

    #[test]
    fn the_what_if_asks_once_150_ms_after_the_last_move() {
        let host = Host::default();
        let mut s = screen(&host);
        let t0 = Instant::now();
        s.selected = Some("model:granite".into());
        press(&mut s, &host, KeyCode::Enter, t0);
        s.selected = Some("ctx".into());
        host.0.lock().unwrap().clear();
        press(&mut s, &host, KeyCode::Left, t0);
        press(
            &mut s,
            &host,
            KeyCode::Left,
            t0 + Duration::from_millis(100),
        );
        // 100 ms after the last move: nothing yet.
        assert!(tick_at(&mut s, &host, t0 + Duration::from_millis(200)));
        assert!(host.0.lock().unwrap().is_empty());
        tick_at(&mut s, &host, t0 + Duration::from_millis(260));
        assert_eq!(
            *host.0.lock().unwrap(),
            [Effect::PlanModel {
                model: "granite".into(),
                ctx: Some(16384),
                kv: Some("f16".into()),
            }]
        );
        // Asked once.
        tick_at(&mut s, &host, t0 + Duration::from_millis(600));
        assert_eq!(host.0.lock().unwrap().len(), 1);
        assert!(!busy(&s));
        // Esc closes the details.
        press(&mut s, &host, KeyCode::Esc, t0);
        assert!(get(&s.term, DETAILS).is_none());
        assert_eq!(s.model.models.state_of("granite"), ModelState::Stopped);
    }
}
