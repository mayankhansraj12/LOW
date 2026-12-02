//! `low usage` as a user runs it (plan sections 4.1 and 6): the built binary on a seeded
//! ledger in a temporary `LOW_HOME`, no keychain and no network. A table, JSON and CSV;
//! the records; `prices` in its three formats and `--update` without an address;
//! `rebuild`; the first run reading older sessions in; the usage lines of `low doctor`.

use low_core::config::Paths;
use low_core::usage::{LedgerSink, UsageSink};
use low_types::{Billing, SessionId, Usage, UsageKind, UsageRecord, UsageSummary};
use std::path::PathBuf;
use std::process::{Command, Output};

struct Home {
    root: PathBuf,
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Home {
    fn new(tag: &str) -> Home {
        let root = std::env::temp_dir().join(format!("low-ucli-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("project")).unwrap();
        Home { root }
    }

    fn paths(&self) -> Paths {
        let root = self.root.clone();
        Paths::from_env(move |k| (k == "LOW_HOME").then(|| root.clone()), None)
    }

    fn low(&self, args: &[&str]) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_low"));
        cmd.args(args)
            .current_dir(self.root.join("project"))
            .env("LOW_HOME", &self.root)
            .env("LOW_KEYCHAIN", "off")
            .env("NO_COLOR", "1")
            .env("PATH", self.root.join("nothing"));
        for var in ["ANTHROPIC_API_KEY", "OPENAI_API_KEY", "OPENROUTER_API_KEY"] {
            cmd.env_remove(var);
        }
        cmd.output().unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.low(args);
        assert!(
            out.status.success(),
            "low {args:?}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }
}

fn days_ago(n: i64) -> String {
    low_core::usage::day_of(low_core::usage::now_ms() - n * 86_400_000)
}

/// The project the records were made in: a full path on this system, so `low usage
/// --project` reads it as it is. (`/work/api` alone is relative to the current drive on
/// Windows, and the test and the `low` it starts run on different drives there.)
fn api_project() -> &'static str {
    if cfg!(windows) {
        r"C:\work\api"
    } else {
        "/work/api"
    }
}

fn rec(day: &str, provider: &str, model: &str, billing: Billing, seq: u32) -> UsageRecord {
    UsageRecord {
        agent: None,
        at_ms: low_core::usage::now_ms() - 1000 + i64::from(seq),
        day: day.into(),
        session: Some(SessionId("20261129-0915-k3f9aq".into())),
        seq,
        turn: Some(1),
        parent: None,
        project: api_project().into(),
        provider: provider.into(),
        model: model.into(),
        served: None,
        kind: UsageKind::Turn,
        billing,
        usage: Usage {
            input: 1200,
            cache_read: 48_000,
            cache_write: 900,
            output: 412,
            ..Default::default()
        },
        cost_usd: (billing == Billing::Metered && provider == "anthropic").then_some(0.25),
        api_equiv_usd: (billing == Billing::Plan).then_some(0.5),
        price: None,
        wall_ms: 8000,
        ttft_ms: Some(900),
        retries: 0,
        requests: 1,
        approx: false,
        partial: false,
        cache_expect: 0,
        cache_miss: None,
    }
}

/// Four models over three days, one turn a day, and the marker that older sessions were
/// read. Turns are counted per session within a month, so one turn spanning the days would
/// count twice whenever today starts a month.
fn seed(h: &Home) {
    let sink = LedgerSink::new(h.paths().usage_dir());
    let mut seq = 0;
    for (turn, d) in (1..).zip([days_ago(0), days_ago(1), days_ago(40)]) {
        for (p, m, b) in [
            ("anthropic", "claude-opus-5-5", Billing::Metered),
            ("chatgpt", "gpt-6.2-sol", Billing::Plan),
            ("local", "bonsai-2.5-27b", Billing::Local),
            ("openai", "gpt-x", Billing::Metered),
        ] {
            seq += 1;
            let mut r = rec(&d, p, m, b, seq);
            r.turn = Some(turn);
            sink.record(&r);
        }
    }
    std::fs::write(h.paths().usage_dir().join("import.json"), "{}").unwrap();
}

#[test]
fn usage_as_a_table_json_and_csv() {
    let h = Home::new("table");
    seed(&h);
    let table = h.ok(&["usage"]);
    let lines: Vec<&str> = table.lines().collect();
    assert!(lines[0].starts_with("Usage, "), "{table}");
    assert!(
        lines[0].contains("· all projects · prices as of"),
        "{table}"
    );
    assert!(
        lines[1].starts_with("Model ") && lines[1].contains("Requests"),
        "{table}"
    );
    assert!(
        lines[2].starts_with("anthropic/claude-opus-5-5 "),
        "{table}"
    );
    assert!(lines[2].ends_with("$0.500"), "{table}");
    assert!(table.contains("Plan · ~$1.00"), "{table}");
    assert!(table.contains("  Local\n"), "{table}");
    assert!(table.contains("no price\n"), "{table}");
    assert!(
        table.contains("\nTotal ") && table.contains("$0.500 · 2 requests have no price"),
        "{table}"
    );
    assert!(
        table.contains(
            "Included in your ChatGPT plan: 100K input, 824 output · about $1.00 at API prices"
        ),
        "{table}"
    );
    assert!(
        table.contains("2 requests have no price: add a [[prices]] row"),
        "{table}"
    );
    // A turn today and one yesterday, in the week: what a turn cost on average.
    let turns = table
        .lines()
        .find(|l| l.starts_with("2 turns · "))
        .unwrap_or_else(|| panic!("{table}"));
    assert!(turns.ends_with(" per turn · $0.250 per turn"), "{turns}");

    let json = h.ok(&["usage", "--month", "--by", "day", "--format", "json"]);
    let s: UsageSummary = serde_json::from_str(&json).unwrap();
    assert_eq!(s.series.len(), 30);
    assert_eq!(s.rows.len(), 2);
    assert_eq!(s.total.requests, 8);
    let all: UsageSummary =
        serde_json::from_str(&h.ok(&["usage", "--all", "--format", "json"])).unwrap();
    assert_eq!((all.total.requests, all.from), (12, days_ago(40)));

    let csv = h.ok(&["usage", "--format", "csv"]);
    let mut rows = csv.lines();
    assert_eq!(
        rows.next().unwrap(),
        "key,label,billing,requests,retries,input,cache_read,cache_write,output,reasoning,wall_ms,cost_usd,api_equiv_usd,unpriced,approx,partial"
    );
    assert_eq!(
        rows.next().unwrap(),
        "anthropic/claude-opus-5-5,claude-opus-5-5,metered,2,0,2400,96000,1800,824,0,16000,0.5,,0,0,0"
    );
    assert_eq!(rows.count(), 3);

    // Filters: a provider, a model (LOW's -m/--model), a kind, a project, a session.
    let only = |args: &[&str]| -> u64 {
        let mut a = vec!["usage", "--all", "--format", "json"];
        a.extend_from_slice(args);
        serde_json::from_str::<UsageSummary>(&h.ok(&a))
            .unwrap()
            .total
            .requests
    };
    assert_eq!(only(&["--provider", "chatgpt"]), 3);
    assert_eq!(only(&["--model", "openai/gpt-x"]), 3);
    assert_eq!(only(&["--kind", "sub-agent"]), 0);
    assert_eq!(only(&["--project", api_project()]), 12);
    assert_eq!(only(&["--project", "."]), 0);
    assert_eq!(only(&["--session", "20261129-0915-k3f9aq"]), 12);
    let by_kind = h.ok(&["usage", "--by", "kind"]);
    assert!(
        by_kind.lines().nth(2).unwrap().starts_with("Turn "),
        "{by_kind}"
    );
    // Current prices: the opus requests at today's price.
    let now = h.ok(&["usage", "--reprice"]);
    assert!(now.contains("Cost now"), "{now}");
    assert!(now.contains("(recorded $0.500)"), "{now}");

    let bad = h.low(&["usage", "--from", "2026-13-40"]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("is not a date"));
    let bad = h.low(&["usage", "--day", "--week"]);
    assert!(!bad.status.success(), "one range at a time");
}

#[test]
fn usage_records_newest_first() {
    let h = Home::new("records");
    seed(&h);
    let text = h.ok(&["usage", "--records", "--week"]);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 1 + 8, "{text}");
    assert!(lines[1].contains("openai/gpt-x"), "{text}");
    assert!(lines[1].contains("no price"), "{text}");
    let json = h.ok(&["usage", "--records", "--all", "--format", "json"]);
    let recs: Vec<UsageRecord> = serde_json::from_str(&json).unwrap();
    assert_eq!(recs.len(), 12);
    let csv = h.ok(&[
        "usage",
        "--records",
        "--format",
        "csv",
        "--provider",
        "local",
    ]);
    assert_eq!(csv.lines().count(), 1 + 2, "{csv}");
    assert!(
        csv.lines()
            .nth(1)
            .unwrap()
            .contains(",local/bonsai-2.5-27b,local,1,")
    );
}

#[test]
fn usage_prices_in_three_formats_and_no_update_without_an_address() {
    let h = Home::new("prices");
    std::fs::create_dir_all(h.paths().config.clone()).unwrap();
    std::fs::write(
        h.paths().config_file(),
        "[[prices]]\nprovider = \"work\"\nmodel = \"gpt-x\"\ninput = 1.5\noutput = 6.0\n\n\
         [[prices]]\nprovider = \"openai\"\nmodel = \"gpt-y\"\ninput = -1.0\noutput = 1.0\n",
    )
    .unwrap();
    let table = h.ok(&["usage", "prices"]);
    assert!(table.starts_with("Prices as of "), "{table}");
    assert!(table.contains("work/gpt-x"), "{table}");
    assert!(table.contains("anthropic/claude-opus-5-5"), "{table}");
    assert!(
        table.contains("Problem: [[prices]] row 2 (openai/gpt-y): `input` is negative"),
        "{table}"
    );
    let json: serde_json::Value =
        serde_json::from_str(&h.ok(&["usage", "prices", "--format", "json"])).unwrap();
    assert_eq!(json["prices"][0]["origin"], "user");
    assert_eq!(json["can_update"], false);
    assert_eq!(json["problems"].as_array().unwrap().len(), 1);
    let toml_text = h.ok(&["usage", "prices", "--format", "toml"]);
    assert!(
        toml_text.contains("# Yours, from config.toml"),
        "{toml_text}"
    );
    assert!(toml_text.contains("[[prices]]"), "{toml_text}");
    let out = h.low(&["usage", "prices", "--update"]);
    assert!(!out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stderr).trim(),
        "Price updates are not set up in this build."
    );
    assert!(!h.paths().usage_dir().join("prices-fetched.toml").exists());
}

#[test]
fn rebuild_and_the_first_run_reads_older_sessions() {
    let h = Home::new("rebuild");
    let paths = h.paths();
    // An older session, saved before LOW kept each request.
    let log = paths
        .sessions_dir()
        .join("-work-api")
        .join("20261005-0915-legacy.jsonl");
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    std::fs::write(
        &log,
        concat!(
            r#"{"t":"session","v":1,"id":"20261005-0915-legacy","cwd":"/work/api","created":"2026-10-05 09:15","model":"anthropic/claude-opus-5-5","low":"0.1.0"}"#,
            "\n",
            r#"{"t":"turn","stats":{"usage":{"input":900,"cache_read":0,"cache_write":0,"output":10},"read_ms":0.0,"gen_ms":0.0,"wall_ms":1500,"tool_ms":0,"requests":3,"cost_usd":0.04}}"#,
            "\n"
        ),
    )
    .unwrap();
    let out = h.low(&["usage", "--all", "--format", "json"]);
    assert!(out.status.success());
    let s: UsageSummary = serde_json::from_slice(&out.stdout).unwrap();
    assert!(s.imported);
    assert_eq!((s.total.requests, s.total.approx), (3, Some(3)));
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("Read 1 older session: 1 request added (1 rebuilt from turn totals)."),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // Once only.
    let again = h.low(&["usage"]);
    assert!(String::from_utf8_lossy(&again.stderr).is_empty());
    let table = String::from_utf8(again.stdout).unwrap();
    assert!(
        table.contains("(approximate)") || table.contains("No usage yet"),
        "{table}"
    );

    let rebuilt = h.ok(&["usage", "rebuild"]);
    assert!(
        rebuilt.starts_with("Rebuilt the usage history in "),
        "{rebuilt}"
    );
    assert!(rebuilt.trim_end().ends_with(": 3 requests."), "{rebuilt}");
    // From the logs: nothing is added twice.
    let from_logs = h.ok(&["usage", "rebuild", "--from-logs"]);
    assert!(
        from_logs.trim_end().ends_with(": 3 requests."),
        "{from_logs}"
    );

    let doctor = h.ok(&["doctor"]);
    let line = doctor.lines().find(|l| l.starts_with("usage: ")).unwrap();
    assert!(line.contains("in 1 month · 3 requests"), "{line}");
    assert!(doctor.contains("Prices as of "), "{doctor}");
}
