//! Usage in the terminal (plan-tui-settings 3.16): its frames at 120 × 40 and 80 × 24 for
//! the page, a session and Prices (`tests/fixtures/ui/tui/frames/usage-*.txt`,
//! `LOW_BLESS=1` writes them), and its keys against a host that answers from the apps'
//! fixture (`usage-summary.json`).

mod support;

use low_tui::settings::{AppHost, Reply, Screen, Target};
use low_types::{ProjectId, UsageRange};
use low_view::app::terminal::{Page, SessionFacts};
use low_view::app::usage::{UsageEffect, UsageOutcome};
use low_view::app::{Effect, Outcome};
use low_view::keymap::{Keymap, Platform};
use serde_json::Value;
use std::sync::Mutex;
use support::{check, fixtures, frame, key};

fn summary_json() -> Value {
    let path = fixtures().join("../usage-summary.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// A host that answers Usage's effects from the apps' fixture and records them.
#[derive(Default)]
struct UsageHost {
    effects: Mutex<Vec<Effect>>,
}

impl AppHost for UsageHost {
    fn run(&self, effect: Effect) -> Option<Outcome> {
        self.effects.lock().unwrap().push(effect.clone());
        let doc = summary_json();
        let o = match effect {
            Effect::Usage(UsageEffect::Summary(q)) => {
                let mut s: low_types::UsageSummary =
                    serde_json::from_value(doc["by_model"].clone()).unwrap();
                if let (Some(from), Some(to)) = (q.from, q.to) {
                    s.from = from.clone();
                    s.to = to.clone();
                    s.series.retain(|p| p.key >= from && p.key <= to);
                }
                UsageOutcome::Summary(Ok(Box::new(s)))
            }
            Effect::Usage(UsageEffect::Records(_)) => UsageOutcome::Records(Ok(Box::new(
                serde_json::from_value(doc["records"].clone()).unwrap(),
            ))),
            Effect::Usage(UsageEffect::Prices) => UsageOutcome::Prices(Ok(Box::new(
                serde_json::from_value(doc["prices"].clone()).unwrap(),
            ))),
            Effect::Usage(UsageEffect::Export { path, .. }) => {
                UsageOutcome::Exported(Ok(low_types::UsageExported {
                    path,
                    rows: 4,
                    bytes: 400,
                }))
            }
            _ => return None,
        };
        Some(Outcome::Usage(o))
    }

    fn project(&self) -> Option<ProjectId> {
        None
    }
}

fn screen(host: &UsageHost) -> Screen {
    let session = SessionFacts {
        title: "Fix flaky parser test".into(),
        model: "anthropic/claude-opus-5-5".into(),
        ..SessionFacts::default()
    };
    let mut s = Screen::new(Keymap::new(Platform::current()), Some(session));
    s.set_env(Default::default());
    s.set_cwd(None);
    s.open(Target::Page(Page::Usage), host);
    s
}

fn blessed(s: &mut Screen, name: &str, w: u16, h: u16) -> String {
    let text = frame(s, w, h);
    check(
        &fixtures()
            .join("frames")
            .join(format!("{name}-{w}x{h}.txt")),
        &text,
    );
    text
}

fn effects(host: &UsageHost) -> Vec<Effect> {
    std::mem::take(&mut *host.effects.lock().unwrap())
}

#[test]
fn the_page_at_both_sizes_in_usage_format_s_words() {
    let host = UsageHost::default();
    let mut s = screen(&host);
    let wide = blessed(&mut s, "usage", 120, 40);
    for want in [
        "Today  [7 days]  30 days  Year  All",
        "$2.45",
        "62 % cached",
        "Cost by day",
        "Wed 25 Nov: $0.534",
        "Where it went",
        "62 % of input cached · 6 avoidable misses · $1.08 re-read",
        "12 requests have no price",
        "Included in your ChatGPT plan",
        "[Model]  Project  Provider  Day  Session",
        "Plan · ~$0.548",
    ] {
        assert!(wide.contains(want), "{want}\n{wide}");
    }
    let narrow = blessed(&mut s, "usage", 80, 24);
    assert!(
        narrow.contains("Today [7 days] 30 days Year All"),
        "{narrow}"
    );
    // Asked once on open, never for new prices.
    let e = effects(&host);
    assert_eq!(
        e.iter()
            .filter(|x| matches!(x, Effect::Usage(UsageEffect::Summary(_))))
            .count(),
        1,
        "{e:?}"
    );
    assert!(
        !e.iter()
            .any(|x| matches!(x, Effect::Usage(UsageEffect::UpdatePrices)))
    );
}

#[test]
fn narrowing_to_a_bar_then_esc_restores_the_range() {
    let host = UsageHost::default();
    let mut s = screen(&host);
    // Tab to the chart: the range, the tiles, Not in the total, the chart.
    for _ in 0..3 {
        s.on_key(key("tab"), &host);
    }
    s.on_key(key("left"), &host);
    let text = frame(&mut s, 120, 40);
    assert!(text.contains("Tue 24 Nov"), "{text}");
    s.on_key(key("enter"), &host);
    assert_eq!(s.model().usage.query.from.as_deref(), Some("2026-11-24"));
    assert_eq!(s.model().usage.range(), None);
    assert_eq!(s.on_key(key("esc"), &host), Reply::Stay);
    assert_eq!(s.model().usage.range(), Some(UsageRange::Week));
    // Nothing more to undo: Esc leaves.
    assert_eq!(s.on_key(key("esc"), &host), Reply::Close);
}

#[test]
fn an_export_writes_the_file_the_host_is_asked_for() {
    let host = UsageHost::default();
    let mut s = screen(&host);
    effects(&host);
    s.on_key(key("x"), &host);
    s.on_key(key("enter"), &host);
    for _ in 0..60 {
        s.on_key(key("backspace"), &host);
    }
    for c in "/tmp/u.csv".chars() {
        s.on_key(key(&c.to_string()), &host);
    }
    s.on_key(key("enter"), &host);
    let e = effects(&host);
    let export = e
        .iter()
        .find_map(|x| match x {
            Effect::Usage(UsageEffect::Export {
                path, what, format, ..
            }) => Some((path.clone(), *what, *format)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{e:?}"));
    assert_eq!(
        export,
        (
            "/tmp/u.csv".to_string(),
            low_types::ExportWhat::Rows,
            low_types::ExportFormat::Csv
        )
    );
    let text = frame(&mut s, 80, 24);
    assert!(text.contains("Exported 4 rows to /tmp/u.csv"), "{text}");
}

#[test]
fn a_session_s_requests_at_both_sizes() {
    let host = UsageHost::default();
    let mut s = screen(&host);
    // `/usage session`, or Enter on a row grouped by session: its requests.
    let doc = summary_json();
    let page: low_types::UsagePage = serde_json::from_value(doc["records"].clone()).unwrap();
    let id = page.records[0].root_session().unwrap().clone();
    s.on_app(
        low_view::app::AppAction::Ui(low_view::app::UiAction::Usage(
            low_view::app::usage::UsageAction::Open {
                range: None,
                session: Some(id.clone()),
            },
        )),
        &host,
    );
    let wide = blessed(&mut s, "usage-session", 120, 40);
    assert!(wide.contains("‹ Usage"), "{wide}");
    assert!(wide.contains("Copy resume command"), "{wide}");
    blessed(&mut s, "usage-session", 80, 24);
    assert_eq!(
        s.on_key(key("c"), &host),
        Reply::Ask(low_tui::settings::Request::Copy(format!(
            "low --resume {id}"
        )))
    );
    assert_eq!(s.on_key(key("esc"), &host), Reply::Stay);
    assert!(s.model().usage.session.is_none());
}

#[test]
fn prices_at_both_sizes_and_never_checked_by_itself() {
    let host = UsageHost::default();
    let mut s = screen(&host);
    s.on_key(key("p"), &host);
    let wide = blessed(&mut s, "usage-prices", 120, 40);
    assert!(wide.contains("Prices as of"), "{wide}");
    assert!(wide.contains("Check for latest prices"), "{wide}");
    blessed(&mut s, "usage-prices", 80, 24);
    s.on_key(key("u"), &host);
    assert!(
        !effects(&host)
            .iter()
            .any(|x| matches!(x, Effect::Usage(UsageEffect::UpdatePrices)))
    );
    assert_eq!(s.on_key(key("esc"), &host), Reply::Stay);
    assert!(!s.model().usage.prices_open);
}
