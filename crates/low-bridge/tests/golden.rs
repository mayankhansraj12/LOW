//! The golden test (layer 4 of the app plan's tests): a scripted mock session through the
//! real host reproduces the checked-in fixtures in `tests/fixtures/bridge/`.
//!
//! Each fixture's requests are sent as recorded, with the fixture's ids and paths turned
//! into the host's, each a moment after what came before it (as a person's would be); the
//! host's replies and notifications are turned back and compared with the fixture's, after
//! normalising what a recording cannot fix: ids the host makes up (learned from the
//! replies), the temporary home for `/Users/demo` (with `/` for a Windows path's `\`
//! under it, [`Recorded`]), times, the numbers the engine computes
//! (context meter, statistics, token counts, costs, the numbers in reports and notices,
//! and the terminal view's bottom row, which draws the meter), the machine's memory, pids,
//! and the spans of code blocks (their syntax classes are checked against the shared
//! vectors of `tests/fixtures/ui/highlight.json` in `md.rs`, not here). The tools run for real
//! in a copy of parsekit; `cargo` is a stand-in that prints what parsekit's tests and
//! benchmarks would.
//!
//! Covered whole: `hello.jsonl`, `chat_basic.jsonl`, `errors.jsonl`, `sidebar.jsonl`,
//! `chat_tools_approval.jsonl`, `composer.jsonl`, `paging.jsonl`, `term_basic.jsonl`,
//! `settings.jsonl`, `jobs_pull.jsonl` and `permissions.jsonl`.
//!
//! Jobs run against a fake Hugging Face and fake providers (`fake_hub`). How many progress
//! events a download sends depends on timing, so each job's first and last events are
//! compared, and the ones between must be `running` with `done` never going down; sizes,
//! speeds, the machine (all but the GPU budget the test fixes), the parts of a memory plan
//! (they follow the fake file's size) and pids are normalised.
//! The id config.toml gives a downloaded model is the file's (`granite-4.2-3b-q4_k_m`)
//! where the fixture has the catalog's (`granite-4.2-3b`): it is mapped like the ids the
//! host chooses. Proposed fields (protocol section 16) are not in the fixtures yet and are
//! left out of the comparison: the themes' `palette`.
//!
//! `LOW_BLESS=1` writes what the host said, in the fixture's ids, to
//! `<target>/tmp/golden/<name>.jsonl`, to review or adopt by hand.

mod common;
mod fake_hub;

use common::{Client, Home, Recorded};
use fake_hub::FakeHub;
use low_bridge::mock::{MockModel, MockReading, MockReply, MockServer};
use low_bridge::{BridgeConfig, MockScript};
use low_core::host::HostConfig;
use low_core::models::Machine;
use low_core::secrets::MemoryKeyStore;
use low_core::setup::Endpoints;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const DEMO: &str = "/Users/demo";

/// How long a request waits after what it follows has arrived: longer than the host's
/// update interval (33 ms).
const THINK: Duration = Duration::from_millis(60);

struct Line {
    dir: String,
    msg: Value,
    note: Option<String>,
}

fn fixture(name: &str) -> Vec<Line> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/bridge")
        .join(format!("{name}.jsonl"));
    std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let v: Value = serde_json::from_str(l).unwrap();
            Line {
                dir: v["dir"].as_str().unwrap().to_string(),
                msg: v["msg"].clone(),
                note: v["note"].as_str().map(str::to_string),
            }
        })
        .collect()
}

fn is_id(s: &str) -> bool {
    let session = s.len() == 20
        && s.as_bytes()[8] == b'-'
        && s.as_bytes()[13] == b'-'
        && s[..8].bytes().all(|b| b.is_ascii_digit())
        && s[9..13].bytes().all(|b| b.is_ascii_digit())
        && s[14..]
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    let project = s.len() == 12
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase());
    session || project
}

/// The fixture's values and the host's: ids, and `/Users/demo` for the temporary home.
struct Map {
    root: String,
    /// The host's paths as the recording has them ([`Recorded`]).
    recorded: Recorded,
    to_host: HashMap<String, String>,
    to_fixture: HashMap<String, String>,
}

impl Map {
    fn new(root: &Path) -> Self {
        Self {
            root: root.display().to_string(),
            recorded: Recorded::new(root, DEMO),
            to_host: HashMap::new(),
            to_fixture: HashMap::new(),
        }
    }

    fn pair(&mut self, fixture: &str, host: &str) {
        self.to_host.insert(fixture.to_string(), host.to_string());
        self.to_fixture
            .insert(host.to_string(), fixture.to_string());
    }

    /// A name the host gives what the fixture calls `fixture`, read one way only: the
    /// fixture's own name stays what the client sends. Only the unix-only local-model
    /// replay uses it.
    #[cfg(unix)]
    fn alias(&mut self, fixture: &str, host: &str) {
        self.to_fixture
            .insert(host.to_string(), fixture.to_string());
    }

    /// Learn the ids the host chose, where a reply has one and the fixture another.
    fn learn(&mut self, fixture: &Value, host: &Value) {
        match (fixture, host) {
            (Value::Object(f), Value::Object(h)) => {
                for (k, v) in f {
                    if let Some(w) = h.get(k) {
                        self.learn(v, w);
                    }
                }
            }
            (Value::Array(f), Value::Array(h)) => {
                for (v, w) in f.iter().zip(h) {
                    self.learn(v, w);
                }
            }
            (Value::String(f), Value::String(h))
                if f != h && is_id(f) && is_id(h) && !self.to_host.contains_key(f) =>
            {
                self.pair(f, h)
            }
            _ => {}
        }
    }

    /// `v` with its ids turned by `ids` and its paths by `paths`.
    fn rewrite(v: &Value, ids: &HashMap<String, String>, paths: &dyn Fn(&str) -> String) -> Value {
        match v {
            Value::String(s) => match ids.get(s) {
                Some(id) => Value::String(id.clone()),
                None => {
                    // Ids inside a message, e.g. "no open session 20261127-...".
                    let mut s = paths(s);
                    for (a, b) in ids {
                        if s.contains(a.as_str()) {
                            s = s.replace(a.as_str(), b);
                        }
                    }
                    Value::String(s)
                }
            },
            Value::Array(a) => {
                Value::Array(a.iter().map(|x| Self::rewrite(x, ids, paths)).collect())
            }
            Value::Object(o) => Value::Object(
                o.iter()
                    .map(|(k, x)| (k.clone(), Self::rewrite(x, ids, paths)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }

    fn host(&self, v: &Value) -> Value {
        Self::rewrite(v, &self.to_host, &|s| s.replace(DEMO, &self.root))
    }

    fn fixture(&self, v: &Value) -> Value {
        Self::rewrite(v, &self.to_fixture, &|s| self.recorded.text(s))
    }
}

/// What a Windows host wrote (CI's log) reads as the recording made on a Mac.
#[test]
fn a_windows_hosts_paths_read_as_the_recordings() {
    let root = r"C:\Users\runneradmin\AppData\Local\Temp\low-bridge-golden-sidebar-2128";
    let shown = r"~/AppData\Local\Temp\low-bridge-golden-sidebar-2128";
    let r = Recorded::with(vec![root.into(), shown.into()], DEMO, true);
    for (host, recorded) in [
        (format!(r"{root}\.cache/low"), "/Users/demo/.cache/low"),
        (
            format!(r"{root}\code\parsekit"),
            "/Users/demo/code/parsekit",
        ),
        (
            format!(r"{shown}\.config/low\config.toml"),
            "/Users/demo/.config/low/config.toml",
        ),
        (
            format!(
                "invalid config in {root}\\.config\\low\\config.toml: TOML parse error at line 4\n  |\n4 | theme = low-dark\n"
            ),
            "invalid config in /Users/demo/.config/low/config.toml: TOML parse error at line 4\n  |\n4 | theme = low-dark\n",
        ),
        (
            format!(r#"path = "{root}\models\a.gguf" and `{root}\b`"#),
            r#"path = "/Users/demo/models/a.gguf" and `/Users/demo/b`"#,
        ),
    ] {
        assert_eq!(r.text(&host), recorded);
    }
    // Elsewhere a backslash is part of a name, and stays.
    let unix = Recorded::with(vec!["/tmp/low-bridge-x".into()], DEMO, false);
    assert_eq!(unix.text(r"/tmp/low-bridge-x/a\b"), r"/Users/demo/a\b");
}

/// A Windows path in the config.toml a test writes reads back as it is.
#[test]
fn a_windows_path_is_a_toml_string() {
    let path = r"C:\Users\runneradmin\AppData\Local\Temp\low\models\a.gguf";
    let text = format!("path = {}\n", common::toml_str(Path::new(path)));
    let doc: toml::Table = toml::from_str(&text).unwrap();
    assert_eq!(doc["path"].as_str(), Some(path), "{text}");
}

/// `pid 4242` and `pid 1` read the same.
fn without_pids(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("pid ") {
        out.push_str(&rest[..i + 4]);
        rest = rest[i + 4..].trim_start_matches(|c: char| c.is_ascii_digit());
        out.push('N');
    }
    out.push_str(rest);
    out
}

/// `6120 of 32768 tokens (19%)` and `1879 of 32768 tokens (6%)` read the same: every
/// number is `N`, and a run of spaces (columns padded to a number's width) is one space.
fn without_numbers(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            while chars.next_if(|c| c.is_ascii_digit() || *c == '.').is_some() {}
            out.push('N');
        } else if c == ' ' {
            while chars.next_if_eq(&' ').is_some() {}
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    out
}

/// `(2.0 GB)` and `(1 MB)` read the same: the fake files are small.
fn without_sizes(s: &str) -> String {
    let size = |t: &str| {
        t.split_once(' ').is_some_and(|(n, unit)| {
            !n.is_empty()
                && n.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                && matches!(unit, "B" | "KB" | "MB" | "GB")
        })
    };
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('(') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find(')') {
            Some(j) if size(&after[..j]) => {
                out.push_str("(SIZE)");
                rest = &after[j + 1..];
            }
            _ => {
                out.push('(');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A download's note without its speed (`file.gguf, 18.4 MB/s`).
fn without_speed(s: &str) -> String {
    match s.rsplit_once(", ") {
        Some((note, speed)) if speed.ends_with("B/s") => note.to_string(),
        _ => s.to_string(),
    }
}

/// What a recording cannot fix: times, the engine's numbers, the machine, and the sizes,
/// speeds and pids of the jobs' fake files and servers.
fn normalise(v: &mut Value) {
    match v {
        Value::Object(o) => {
            // Proposed, not in the fixtures yet.
            o.remove("palette");
            // `app.diagnostics`: the report describes the machine the tests run on; its
            // section headings are what is compared (not the shell's and the readers' lines).
            if let Some(Value::String(text)) = o.get_mut("text")
                && text.starts_with("low ")
                && text.contains("\nSystem\n")
            {
                let machine = |l: &str| l.starts_with("shell: ") || l.starts_with("readers: ");
                let lines: Vec<&str> = text.lines().filter(|l| !l.starts_with("  ")).collect();
                // The shell's and the readers' lines, with the blank line before them.
                let kept: Vec<&str> = lines
                    .iter()
                    .enumerate()
                    .filter(|(i, l)| {
                        !machine(l)
                            && !(l.is_empty() && lines.get(i + 1).is_some_and(|n| machine(n)))
                    })
                    .map(|(_, l)| *l)
                    .collect();
                *text = kept.join("\n");
            }
            let job = ["id", "spec", "title", "state"]
                .iter()
                .all(|k| o.contains_key(*k));
            let sized = (o.get("kind").and_then(Value::as_str) == Some("pull")
                && o.contains_key("fetched"))
                || ["model", "path", "fit"].iter().all(|k| o.contains_key(*k));
            let server = o.contains_key("pid") && o.contains_key("owned");
            // An error's facts: `locked` names a process by its pid.
            let error = o.contains_key("code") && o.contains_key("kind");
            // A memory plan's parts follow the fake model file's size and shape.
            let plan = o.contains_key("weights_mib") && o.contains_key("budget_mib");
            for (k, x) in o.iter_mut() {
                match k.as_str() {
                    "phase_since_ms" | "last_opened" | "updated" | "started" | "elapsed_ms"
                    | "tok_per_s" | "cost_usd" | "tokens" | "total_ram_mb"
                        if x.is_number() =>
                    {
                        *x = json!(0)
                    }
                    // A download's rate follows how fast the test machine is.
                    "done" | "total" | "rate" if job && x.is_number() => *x = json!(0),
                    "bytes" | "fetched" if sized && x.is_number() => *x = json!(0),
                    "pid" if server && x.is_number() => *x = json!(0),
                    "data" if error => {
                        if let Some(pid) = x.get_mut("pid") {
                            *pid = json!(0);
                        }
                    }
                    "weights_mib" | "kv_mib" | "compute_mib" if plan && x.is_number() => {
                        *x = json!(0)
                    }
                    // The machine is the one the tests run on; the budget is fixed by them.
                    "machine" => {
                        if let Value::Object(m) = x {
                            m.retain(|k, _| k == "budget_mb");
                        }
                    }
                    "meter" | "stats" | "last_turn" => *x = json!("(engine)"),
                    "low_memory" => *x = json!(false),
                    "message" => {
                        if let Value::String(s) = x {
                            *s = without_sizes(&without_pids(s));
                        }
                    }
                    "note" if job => {
                        if let Value::String(s) = x {
                            *s = without_speed(s);
                        }
                    }
                    _ => normalise(x),
                }
            }
            // Reports and notices word the engine's numbers: token counts, speeds, seconds.
            if matches!(
                o.get("kind").and_then(Value::as_str),
                Some("report" | "notice")
            ) && let Some(Value::String(text)) = o.get_mut("text")
            {
                *text = without_numbers(text);
                o.insert("text_len".into(), json!(0));
            }
            // A terminal frame: the bottom row is the context meter, the engine's numbers.
            if let (Some(rows), Some(Value::Array(lines))) =
                (o.get("rows").and_then(Value::as_u64), o.get_mut("lines"))
            {
                for line in lines.iter_mut() {
                    if line["y"].as_u64() == rows.checked_sub(1) {
                        line["runs"] = json!("(engine)");
                    }
                }
            }
            // A diff line without its syntax classes (`c`): they are compared against
            // `review.jsonl` by `tests/changes.rs`, and the fixtures here predate them.
            if o.contains_key("k") && o.contains_key("t") {
                o.remove("c");
            }
            // A cell without its handle (`#1`, `#1.2`): handles are checked by
            // `harness.jsonl` and `low_view::state`'s tests; these fixtures predate them.
            if o.contains_key("index") && o.contains_key("kind") && o.contains_key("version") {
                o.remove("handle");
            }
            // Code: one plain span, whatever classes the host gave it. The classes are tested
            // against the shared vectors in `md.rs`; a fixture's classes show the shape.
            if o.get("kind").and_then(Value::as_str) == Some("code")
                && let Some(Value::Array(spans)) = o.get_mut("spans")
            {
                let text: String = spans
                    .iter()
                    .filter_map(|s| s["t"].as_str())
                    .collect::<Vec<_>>()
                    .concat();
                *spans = vec![json!({"t": text})];
            }
        }
        Value::Array(a) => a.iter_mut().for_each(normalise),
        _ => {}
    }
}

/// Paths where two JSON values differ.
fn differences(a: &Value, b: &Value, path: &str, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            for k in keys {
                let p = format!("{path}.{k}");
                match (x.get(k), y.get(k)) {
                    (Some(v), Some(w)) => differences(v, w, &p, out),
                    (Some(v), None) => out.push(format!("{p}: fixture has {v}, host has nothing")),
                    (None, Some(w)) => out.push(format!("{p}: host adds {w}")),
                    (None, None) => {}
                }
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (v, w)) in x.iter().zip(y).enumerate() {
                differences(v, w, &format!("{path}[{i}]"), out);
            }
        }
        _ if a != b => out.push(format!("{path}: fixture {a}, host {b}")),
        _ => {}
    }
}

fn compare(what: &str, fixture: &Value, host: &Value, map: &Map, problems: &mut Vec<String>) {
    let mut f = fixture.clone();
    let mut h = map.fixture(host);
    normalise(&mut f);
    normalise(&mut h);
    let mut out = Vec::new();
    differences(&f, &h, "", &mut out);
    for d in out {
        problems.push(format!("{what}{d}"));
    }
}

/// A change to the world made before the request with this id is sent.
type Hook = (u64, Box<dyn FnOnce() + Send>);

/// What to compare of one fixture.
struct Scope {
    /// Replay the requests up to this id (all when `None`).
    upto: Option<u64>,
    /// Replies to compare (all when `None`).
    replies: Option<Vec<u64>>,
    /// Compare `session.update`s up to this `seq` (all when `None`).
    updates: Option<u64>,
    events: bool,
    hooks: Vec<Hook>,
}

impl Scope {
    fn all() -> Self {
        Self {
            upto: None,
            replies: None,
            updates: None,
            events: true,
            hooks: Vec::new(),
        }
    }
}

/// Of each job the fixture recorded so far: the state of its last event, and whether that
/// one had bytes (a download under way).
type JobsSoFar = BTreeMap<u64, (Value, bool)>;

fn has_bytes(job: &Value) -> bool {
    job["done"].as_u64().is_some_and(|d| d > 0)
}

/// Wait (a few seconds at most) until every job the fixture recorded so far has reached
/// the same state on the host, with bytes when the fixture's had them. Job ids are the
/// host's: both count from 1 in a new home.
async fn sync_jobs(c: &mut Client, want: &JobsSoFar) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let behind = want.iter().any(|(id, (state, bytes))| {
            !c.log.iter().any(|g| {
                let job = &g.msg["params"];
                g.method() == Some("job.event")
                    && job["id"] == *id
                    && job["state"] == *state
                    && (!bytes || has_bytes(job))
            })
        });
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if !behind || left.is_zero() {
            return;
        }
        if let Some(g) = c.next(left).await {
            c.queue.push_back(g);
        }
    }
}

/// Each job's events: the first and the last compared with the fixture's (how many come
/// between depends on timing); between them only `running`, and `done` never going down.
fn compare_jobs(lines: &[Line], c: &Client, map: &Map, problems: &mut Vec<String>) {
    let by_job = |events: Vec<&Value>| {
        let mut m: BTreeMap<u64, Vec<Value>> = BTreeMap::new();
        for e in events {
            let job = &e["params"];
            m.entry(job["id"].as_u64().unwrap_or(0))
                .or_default()
                .push(json!({"method": "job.event", "params": job}));
        }
        m
    };
    let want = by_job(
        lines
            .iter()
            .filter(|l| l.dir == "h2c" && l.msg["method"] == "job.event")
            .map(|l| &l.msg)
            .collect(),
    );
    let got = by_job(
        c.log
            .iter()
            .filter(|g| g.method() == Some("job.event"))
            .map(|g| &g.msg)
            .collect(),
    );
    for (id, w) in &want {
        let Some(g) = got.get(id) else {
            problems.push(format!("job {id}: the host sent no events"));
            continue;
        };
        compare(
            &format!("job {id}, first event"),
            &w[0],
            &g[0],
            map,
            problems,
        );
        let (w_last, g_last) = (w.last().unwrap(), g.last().unwrap());
        compare(
            &format!("job {id}, last event"),
            w_last,
            g_last,
            map,
            problems,
        );
        if w.len() > 1 && g.len() < 2 {
            problems.push(format!("job {id}: the host sent {} event(s)", g.len()));
        }
        for e in g.iter().skip(1).take(g.len().saturating_sub(2)) {
            if e["params"]["state"] != "running" {
                problems.push(format!("job {id}: between its first and last: {e}"));
            }
        }
        let dones: Vec<u64> = g
            .iter()
            .filter_map(|e| e["params"]["done"].as_u64())
            .collect();
        if !dones.windows(2).all(|p| p[0] <= p[1]) {
            problems.push(format!("job {id}: done went down: {dones:?}"));
        }
    }
    for id in got.keys().filter(|id| !want.contains_key(id)) {
        problems.push(format!("job {id}: not in the fixture"));
    }
}

/// Wait (a few seconds at most) until the host has sent as many notifications of each
/// method as the fixture recorded so far.
async fn sync(c: &mut Client, want: &HashMap<String, usize>) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let behind = want.iter().any(|(m, n)| {
            c.log
                .iter()
                .filter(|g| g.method() == Some(m.as_str()))
                .count()
                < *n
        });
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if !behind || left.is_zero() {
            return;
        }
        if let Some(g) = c.next(left).await {
            c.queue.push_back(g);
        }
    }
}

/// Replay `name` against the host and compare; panics with every difference.
async fn check(name: &str, c: &mut Client, map: &mut Map, scope: Scope) {
    let problems = problems_of(name, c, map, scope).await;
    assert!(
        problems.is_empty(),
        "{name}.jsonl:\n{}",
        problems.join("\n")
    );
}

/// What differs between the replay of fixture `name` and what the host sends.
async fn problems_of(name: &str, c: &mut Client, map: &mut Map, mut scope: Scope) -> Vec<String> {
    let mut lines = fixture(name);
    // Past `upto`, nothing the fixture records is expected of the host.
    if let Some(upto) = scope.upto
        && let Some(cut) = lines
            .iter()
            .position(|l| l.dir == "c2h" && l.msg["id"].as_u64().is_some_and(|id| id > upto))
    {
        lines.truncate(cut);
    }
    let mut problems = Vec::new();
    let mut replies = Vec::new();
    let mut sent = Vec::new();
    // Notifications the fixture recorded so far, by method; jobs by the state they reached.
    let mut recorded: HashMap<String, usize> = HashMap::new();
    let mut jobs = JobsSoFar::new();
    for line in &lines {
        let id = line.msg["id"].as_u64();
        match (line.dir.as_str(), id) {
            ("h2c", None) if line.msg["method"] == "job.event" => {
                let job = &line.msg["params"];
                let id = job["id"].as_u64().unwrap();
                jobs.insert(id, (job["state"].clone(), has_bytes(job)));
            }
            ("h2c", None) => {
                let method = line.msg["method"].as_str().unwrap().to_string();
                let seq = line.msg["params"]["seq"].as_u64();
                let counted = method != "session.update"
                    || scope.updates.is_none_or(|n| seq.is_some_and(|s| s <= n));
                if counted && (method != "app.event" || scope.events) {
                    *recorded.entry(method).or_default() += 1;
                }
            }
            ("c2h", Some(id)) => {
                if scope.upto.is_some_and(|u| id > u) {
                    break;
                }
                // The conversation goes on once what came before it has arrived, a moment
                // later: an answer to an approval then reaches the host after its update
                // interval, so what the answer changes arrives the same way every time.
                sync(c, &recorded).await;
                sync_jobs(c, &jobs).await;
                tokio::time::sleep(THINK).await;
                while let Some(i) = scope.hooks.iter().position(|(at, _)| *at == id) {
                    (scope.hooks.remove(i).1)();
                }
                let method = line.msg["method"].as_str().unwrap();
                let params = map.host(&line.msg["params"]);
                sent.push(json!({"id": id, "method": method, "params": params}));
                c.send_as(id, method, params).await;
            }
            ("h2c", Some(id)) => {
                if scope.upto.is_some_and(|u| id > u) {
                    continue;
                }
                let host = match c.reply(id).await {
                    Ok(r) => json!({"id": id, "result": r}),
                    Err(e) => json!({"id": id, "error": e}),
                };
                map.learn(&line.msg, &host);
                replies.push((line, host));
            }
            _ => {}
        }
    }
    // Notifications still on their way.
    c.drain(Duration::from_millis(400)).await;

    for (line, host) in &replies {
        let id = line.msg["id"].as_u64().unwrap();
        if scope.replies.as_ref().is_none_or(|r| r.contains(&id)) {
            compare(&format!("reply {id}"), &line.msg, host, map, &mut problems);
        }
    }
    let notes = |method: &str| -> Vec<Value> {
        lines
            .iter()
            .filter(|l| l.dir == "h2c" && l.msg["method"] == method)
            .map(|l| l.msg.clone())
            .collect()
    };
    let host_notes = |method: &str| -> Vec<Value> {
        c.log
            .iter()
            .filter(|g| g.method() == Some(method))
            .map(|g| g.msg.clone())
            .collect()
    };
    let within = |u: &Value| {
        scope
            .updates
            .is_none_or(|n| u["params"]["seq"].as_u64() <= Some(n))
    };
    let want: Vec<Value> = notes("session.update").into_iter().filter(within).collect();
    let got: Vec<Value> = host_notes("session.update")
        .into_iter()
        .filter(within)
        .collect();
    for (i, (f, h)) in want.iter().zip(&got).enumerate() {
        compare(&format!("update {}", i + 1), f, h, map, &mut problems);
    }
    if want.len() != got.len() {
        problems.push(format!(
            "updates: the fixture has {}, the host sent {}",
            want.len(),
            got.len()
        ));
    }
    let want = notes("term.frame");
    let got = host_notes("term.frame");
    for (f, h) in want.iter().zip(&got) {
        let seq = &f["params"]["seq"];
        compare(&format!("frame {seq}"), f, h, map, &mut problems);
    }
    if want.len() != got.len() {
        problems.push(format!(
            "frames: the fixture has {}, the host sent {}",
            want.len(),
            got.len()
        ));
    }
    compare_jobs(&lines, c, map, &mut problems);
    if scope.events {
        let want = notes("app.event");
        let got = host_notes("app.event");
        let show = |v: &[Value], m: &Map, host: bool| -> Vec<String> {
            v.iter()
                .map(|e| {
                    let e = if host { m.fixture(e) } else { e.clone() };
                    e["params"].to_string()
                })
                .collect()
        };
        if show(&want, map, false) != show(&got, map, true) {
            problems.push(format!(
                "app.event: fixture\n    {}\nhost\n    {}",
                show(&want, map, false).join("\n    "),
                show(&got, map, true).join("\n    ")
            ));
        }
    }
    if std::env::var_os("LOW_BLESS").is_some() {
        bless(name, &sent, c, map, &lines);
    }
    problems
}

/// Write what the host said, in the fixture's ids and paths.
fn bless(name: &str, sent: &[Value], c: &Client, map: &Map, lines: &[Line]) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("golden");
    std::fs::create_dir_all(&dir).unwrap();
    let notes: HashMap<String, String> = lines
        .iter()
        .filter_map(|l| Some((l.msg.to_string(), l.note.clone()?)))
        .collect();
    let mut out = String::new();
    for s in sent {
        let fixture_form = map.fixture(s);
        let mut line = json!({"dir": "c2h", "msg": fixture_form});
        if let Some(n) = notes.get(&fixture_form.to_string()) {
            line["note"] = json!(n);
        }
        out.push_str(&line.to_string());
        out.push('\n');
    }
    for g in &c.log {
        out.push_str(&json!({"dir": "h2c", "msg": map.fixture(&g.msg)}).to_string());
        out.push('\n');
    }
    let path = dir.join(format!("{name}.jsonl"));
    std::fs::write(&path, out).unwrap();
    eprintln!("wrote {}", path.display());
}

// ---------------------------------------------------------------------------------------
// The recorded world: two projects and two saved sessions
// ---------------------------------------------------------------------------------------

const PARSEKIT: &str = "5c1e0a9f3b7d";
const NOTES: &str = "9a2f61c04e88";
const ASKED: &str = "20261127-0915-k3f9aq";
const BENCH: &str = "20261126-1702-p8w2mz";
/// The archived session in `notes` (`sidebar.jsonl`).
const READING: &str = "20261101-2210-a1b2c3";

/// The answer saved in the first session.
const ABOUT: &str = "`parsekit` is a small parser combinator library for Rust. It builds parsers out of functions:\n\n- **primitives** such as `tag`, `digit1` and `alpha1`\n- **combinators** such as `map`, `pair` and `many0`\n\nEach parser takes `&str` and returns the rest of the input with a value.";

fn granite() -> MockModel {
    MockModel {
        model: "local/granite-4.2-3b".into(),
        window: Some(32_768),
        server: Some(MockServer {
            port: 41231,
            ctx: Some(32_768),
            model: Some("granite-4.2-3b".into()),
            ready: true,
        }),
        ..Default::default()
    }
}

/// A home laid out like a Mac's, with a config naming the default model, the projects
/// `parsekit` (pinned, trusted) and `notes`, and two saved sessions in `parsekit`. The
/// sessions are made the real way, through a host with a mock model.
async fn world(tag: &str) -> (Home, Map) {
    #[cfg(unix)]
    fake_cargo();
    let home = Home::like_a_mac(tag);
    std::fs::create_dir_all(&home.paths.config).unwrap();
    std::fs::write(
        home.paths.config_file(),
        "default_model = \"local/granite-4.2-3b\"\n",
    )
    .unwrap();
    let parsekit = home.folder("code/parsekit");
    let notes = home.folder("notes");
    let mut map = Map::new(&home.root);

    let replies = ["Which inputs should it cover?", "On it.", "Done.", "Added."]
        .into_iter()
        .map(MockReply::text)
        .chain([MockReply::text(ABOUT)]);
    let script = MockScript {
        models: vec![granite()],
        replies: replies.collect(),
    };
    let mut c = Client::start(&home, script);
    let pk = c
        .ok("projects.add", json!({"path": parsekit.to_str().unwrap()}))
        .await;
    let nt = c
        .ok("projects.add", json!({"path": notes.to_str().unwrap()}))
        .await;
    map.pair(PARSEKIT, pk["id"].as_str().unwrap());
    map.pair(NOTES, nt["id"].as_str().unwrap());
    let turns = |texts: &'static [&'static str]| texts;
    for (fixture_id, model, texts) in [
        (
            BENCH,
            json!("anthropic/claude-sonnet-5"),
            turns(&[
                "Add a benchmark for many0",
                "1 KB and 1 MB of repeated `ab`.",
                "Run it.",
                "Thanks.",
            ]),
        ),
        (ASKED, Value::Null, turns(&["What does this project do?"])),
    ] {
        let s = c
            .ok(
                "session.open",
                json!({"new": {"project": pk["id"], "model": model}}),
            )
            .await;
        let id = s["id"].as_str().unwrap().to_string();
        map.pair(fixture_id, &id);
        let mut m = c.attach(&id, 1).await;
        for (n, text) in texts.iter().enumerate() {
            c.ok("session.send", json!({"id": id, "text": text})).await;
            c.follow(&mut m, |m| {
                !m.state.status.busy && m.state.total_cells as usize == 2 * (n + 1)
            })
            .await;
        }
        c.ok("session.close", json!({"id": id})).await;
        // The older session was written a while ago, so lists show the other first.
        if fixture_id == BENCH {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let log = home
                .paths
                .sessions_dir()
                .join(low_core::engine::project_key(&parsekit))
                .join(format!("{id}.jsonl"));
            let f = std::fs::File::options().append(true).open(&log).unwrap();
            f.set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
                .unwrap();
        }
    }
    c.shutdown().await;
    // `parsekit` is pinned and trusted (set as the sidebar's menu would, package R4).
    let file = home.paths.state.join("projects.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    let mut doc: toml::Table = toml::from_str(&text).unwrap();
    for p in doc["project"].as_array_mut().unwrap() {
        let t = p.as_table_mut().unwrap();
        let mine = t["id"].as_str() == pk["id"].as_str();
        t.insert("pinned".into(), mine.into());
        t.insert("trusted".into(), mine.into());
    }
    std::fs::write(&file, toml::to_string(&doc).unwrap()).unwrap();
    (home, map)
}

/// `src/parse.rs` of parsekit: `number` is lines 40 to 48, and its test fails.
#[cfg(unix)]
const PARSE_RS: &str = r#"//! Parsers for digits, letters, fixed text and numbers.

use crate::{Error, IResult};

/// One or more ASCII digits.
pub fn digit1(input: &str) -> IResult<&str, &str> {
    let end = input
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(input.len());
    if end == 0 {
        return Err(Error::Expected("a digit"));
    }
    Ok((&input[end..], &input[..end]))
}

/// One or more ASCII letters.
pub fn alpha1(input: &str) -> IResult<&str, &str> {
    let end = input
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(input.len());
    if end == 0 {
        return Err(Error::Expected("a letter"));
    }
    Ok((&input[end..], &input[..end]))
}

/// Exactly `text`.
pub fn tag(text: &'static str) -> impl Fn(&str) -> IResult<&str, &str> {
    move |input: &str| {
        if input.starts_with(text) {
            Ok((&input[text.len()..], &input[..text.len()]))
        } else {
            Err(Error::Expected(text))
        }
    }
}

// Numbers

/// A decimal number without a sign.
pub fn number(input: &str) -> IResult<&str, u64> {
    let (rest, digits) = digit1(input)?;
    if digits.len() > 1 && digits.starts_with('0') {
        return Err(Error::LeadingZero);
    }
    let n = digits.parse().map_err(|_| Error::Overflow)?;
    Ok((rest, n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_accepts_leading_zeros() {
        assert_eq!(number("007"), Ok(("", 7)));
    }
}
"#;

#[cfg(unix)]
const CARGO_TOML: &str = "[package]\nname = \"parsekit\"\nversion = \"0.3.1\"\nedition = \"2024\"\n\n[dev-dependencies]\ncriterion = \"0.5\"\n";

/// parsekit's files, for the fixtures whose tools read and change them.
#[cfg(unix)]
fn parsekit_sources(home: &Home) {
    home.write("code/parsekit/Cargo.toml", CARGO_TOML);
    home.write(
        "code/parsekit/src/lib.rs",
        "//! Small parser combinators.\n\nmod error;\npub mod parse;\n\npub use error::Error;\npub use parse::{alpha1, digit1, number, tag};\n\n/// The rest of the input and a value, or why parsing failed.\npub type IResult<I, O> = Result<(I, O), Error>;\n",
    );
    home.write(
        "code/parsekit/src/error.rs",
        "/// Why a parser failed.\n#[derive(Debug, PartialEq)]\npub enum Error {\n    Expected(&'static str),\n    LeadingZero,\n    Overflow,\n}\n",
    );
    home.write("code/parsekit/src/parse.rs", PARSE_RS);
    home.write(
        "code/parsekit/src/parser/number.rs",
        "//! Signed numbers and other bases (not written yet).\n",
    );
}

/// What `cargo test` and `cargo bench` print in parsekit; anything else fails. `test`
/// writes its two parts in one `printf` each, with pauses around them, so each streams in
/// an update of its own. `bench` names no path: its cell is replayed with a `text_len`,
/// which a path would make depend on where the test runs.
#[cfg(unix)]
const FAKE_CARGO: &str = r#"#!/bin/sh
# A stand-in for cargo, written by crates/low-bridge/tests/golden.rs.
case "$1" in
test)
    sleep 0.3
    printf '   Compiling parsekit v0.3.1 (%s)\n    Finished `test` profile [unoptimized + debuginfo] target(s) in 2.41s\n     Running unittests src/lib.rs (target/debug/deps/parsekit-3f1c2a7d9e0b4c11)\n' "$(pwd -P)"
    sleep 0.3
    printf '\nrunning 14 tests\n..............\ntest result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n\n'
    sleep 0.3
    ;;
bench)
    printf '    Finished `bench` profile [optimized] target(s) in 0.11s\n'
    printf '     Running benches/many0.rs (target/release/deps/many0-9c0d2e4f1a3b5c67)\n'
    for input in 1KB 1MB; do
        if [ "$input" = 1KB ]; then t='2.0712 µs'; else t='2.3014 ms'; fi
        printf 'Benchmarking many0/%s: collecting 50 samples\n' "$input"
        i=1
        while [ "$i" -le 50 ]; do
            printf 'many0/%s   sample %2d of 50   %s\n' "$input" "$i" "$t"
            i=$((i + 1))
        done
    done
    printf 'many0/1KB               time:   [2.0641 µs 2.0712 µs 2.0790 µs]\n'
    printf 'many0/1MB               time:   [2.2871 ms 2.3014 ms 2.3170 ms]\n'
    ;;
*)
    echo "this cargo only runs test and bench" >&2
    exit 2
    ;;
esac
"#;

/// Put [`FAKE_CARGO`] first on PATH, once: the engine's bash tool runs `cargo test` for
/// real, and its output must not depend on the machine. `world` calls it first.
#[cfg(unix)]
fn fake_cargo() {
    use std::os::unix::fs::PermissionsExt;
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("golden-bin");
        std::fs::create_dir_all(&dir).unwrap();
        let part = dir.join(format!("cargo.{}", std::process::id()));
        std::fs::write(&part, FAKE_CARGO).unwrap();
        std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&part, dir.join("cargo")).unwrap();
        let old = std::env::var_os("PATH").unwrap_or_default();
        let path =
            std::env::join_paths(std::iter::once(dir).chain(std::env::split_paths(&old))).unwrap();
        // SAFETY: every test here starts with `world`, so the first one sets PATH while the
        // others wait for it on `ONCE`, before any of them has started a host.
        unsafe { std::env::set_var("PATH", path) };
    });
}

/// `benches/many0.rs` as the benchmark session writes it.
#[cfg(unix)]
const MANY0_RS: &str = r#"//! How fast `many0` is on 1 KB and 1 MB of repeated `ab`.

use criterion::{Criterion, criterion_group, criterion_main};
use parsekit::{many0, tag};
use std::hint::black_box;

fn input(bytes: usize) -> String {
    "ab".repeat(bytes / 2)
}

fn bench(c: &mut Criterion) {
    let mut group = c.benchmark_group("many0");
    for (name, bytes) in [("1KB", 1 << 10), ("1MB", 1 << 20)] {
        let text = input(bytes);
        group.bench_function(name, |b| {
            b.iter(|| many0(tag("ab"))(black_box(&text)).unwrap())
        });
    }
    group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
"#;

/// The saved benchmark session as `paging.jsonl` shows it, made the real way like
/// `world`'s: a look at Cargo.toml and a question, then reasoning, an edit, a new file, a
/// long benchmark run (approved) and a table. It takes the fixture's id from the plain one.
#[cfg(unix)]
async fn bench_with_tools(home: &Home, map: &mut Map) {
    use low_bridge::wire::PendingView;
    let manifest = |extra: &str| format!("[dev-dependencies]\ncriterion = \"0.5\"\n{extra}");
    let replies = vec![
        MockReply::tool("read", json!({"path": "Cargo.toml"})),
        MockReply::text("Which inputs should it cover?"),
        MockReply {
            thinking: vec![
                "Criterion is already a dev-dependency, so a `[[bench]]` entry and one file are enough.".into(),
            ],
            text: vec!["I'll add a `[[bench]]` entry and a benchmark file.".into()],
            tools: vec![low_bridge::mock::MockTool {
                name: "edit".into(),
                input: json!({
                    "path": "Cargo.toml",
                    "old": manifest(""),
                    "new": manifest("\n[[bench]]\nname = \"many0\"\nharness = false\n"),
                }),
                id: None,
            }],
            ..Default::default()
        },
        MockReply::tool(
            "write",
            json!({"path": "benches/many0.rs", "content": MANY0_RS}),
        ),
        MockReply::tool("bash", json!({"command": "cargo bench --bench many0"})),
        MockReply::text(
            "Added `benches/many0.rs`. On this machine:\n\n| input | time per run |\n|---|---|\n| 1 KB | 2.07 µs |\n| 1 MB | **2.30 ms** |",
        ),
    ];
    let mut c = Client::start(
        home,
        MockScript {
            models: vec![granite()],
            replies,
        },
    );
    let s = c
        .ok(
            "session.open",
            json!({"new": {"project": map.to_host[PARSEKIT], "model": "anthropic/claude-sonnet-5"}}),
        )
        .await;
    let id = s["id"].as_str().unwrap().to_string();
    let mut m = c.attach(&id, 200).await;
    c.ok(
        "session.op",
        json!({"id": id, "op": {"type": "set_mode", "data": {"mode": "accept-edits"}}}),
    )
    .await;
    for (n, text) in [
        "Add a benchmark for many0",
        "1 KB and 1 MB of repeated `ab`.",
    ]
    .into_iter()
    .enumerate()
    {
        c.ok("session.send", json!({"id": id, "text": text})).await;
        loop {
            c.follow(&mut m, |m| {
                !m.state.pending.is_empty() || m.state.status.stats.turns as usize == n + 1
            })
            .await;
            let Some(PendingView::Approval { id: request, .. }) = m.state.pending.first() else {
                break;
            };
            let request = request.0;
            c.ok(
                "session.op",
                json!({"id": id, "op": {"type": "approval", "data": {"request": request, "decision": {"type": "allow_once"}}}}),
            )
            .await;
            c.follow(&mut m, |m| m.state.pending.is_empty()).await;
        }
    }
    c.ok("session.close", json!({"id": id})).await;
    c.shutdown().await;
    map.pair(BENCH, &id);
}

// ---------------------------------------------------------------------------------------
// The fixtures
// ---------------------------------------------------------------------------------------

#[tokio::test]
async fn hello() {
    let (home, mut map) = world("golden-hello").await;
    let mut c = Client::start(&home, MockScript::default());
    check("hello", &mut c, &mut map, Scope::all()).await;
}

#[tokio::test]
async fn sandbox() {
    let (home, mut map) = world("golden-sandbox").await;
    let mut c = Client::start(&home, MockScript::default());
    // Requests 3 on (`net`, `readers`, other systems) are written by hand.
    let scope = Scope {
        upto: Some(2),
        ..Scope::all()
    };
    check("sandbox", &mut c, &mut map, scope).await;
}

#[tokio::test]
async fn permissions() {
    let (home, mut map) = world("golden-permissions").await;
    let mut c = Client::start(&home, MockScript::default());
    check("permissions", &mut c, &mut map, Scope::all()).await;
}

#[tokio::test]
async fn updates() {
    let (home, mut map) = world("golden-updates").await;
    // A releases page on 127.0.0.1 whose latest release is this version: never GitHub's.
    let mut host = HostConfig::new(home.paths.clone());
    let tag = format!("v{}", env!("CARGO_PKG_VERSION"));
    host.update_api = Some(releases_page(format!(
        r#"{{"tag_name":"{tag}","html_url":"https://github.com/mayankhansraj12/LOW/releases/tag/{tag}"}}"#
    )));
    let mut c = Client::start_cfg(
        BridgeConfig {
            host,
            mock: Some(MockScript::default()),
        },
        1 << 20,
    );
    // Requests 4 on (a newer release, `update` jobs, `app.update_restart` with an update
    // ready) are written by hand until the host's update job lands.
    let scope = Scope {
        upto: Some(3),
        ..Scope::all()
    };
    check("updates", &mut c, &mut map, scope).await;
}

/// A releases API that answers every request with `body`; its address.
fn releases_page(body: String) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/releases", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut sock in listener.incoming().flatten() {
            let mut head = Vec::new();
            let mut buf = [0u8; 1024];
            while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                match sock.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => head.extend_from_slice(&buf[..n]),
                }
            }
            let _ = write!(
                sock,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
                 connection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    base
}

#[tokio::test]
async fn chat_basic() {
    let (home, mut map) = world("golden-chat").await;
    // The answer streams in pieces 100 ms apart, so each lands in its own update; the
    // first waits until reading progress may go out (250 ms after the last update).
    let reply = MockReply {
        reading: Some(MockReading {
            total: 152,
            cached: 5980,
            steps: vec![64],
        }),
        thinking: vec![
            "The user wants an example.".into(),
            " `digit1` matches the digits and `map` turns them into a `u64`.".into(),
        ],
        text: vec![
            "Use `digit1` and map the text to a number:".into(),
            "\n\n``` rust \nuse parsekit::{digit1, map};\n\nfn number(input: &str) -> IResult<&str, u64> {\n".into(),
            "    map(digit1, |s: &str| s.parse().unwrap())(input)\n}\n```\nIt returns the rest of the input and the number.".into(),
        ],
        wait_ms: 300,
        delay_ms: 100,
        ..Default::default()
    };
    let script = MockScript {
        models: vec![granite()],
        replies: vec![reply],
    };
    let mut c = Client::start(&home, script);
    check("chat_basic", &mut c, &mut map, Scope::all()).await;
}

#[cfg(unix)]
#[tokio::test]
async fn errors() {
    let (home, mut map) = world("golden-errors").await;
    // The saved session is open in a terminal (a live process: pid 1).
    let log = home
        .paths
        .sessions_dir()
        .join(low_core::engine::project_key(
            &home.root.join("code/parsekit"),
        ))
        .join(format!("{}.lock", map.to_host[BENCH]));
    std::fs::write(&log, r#"{"pid":1,"owner":"terminal"}"#).unwrap();
    let script = MockScript {
        models: vec![
            granite(),
            MockModel {
                model: "anthropic/claude-sonnet-5".into(),
                error: Some(
                    "no API key for anthropic: set ANTHROPIC_API_KEY or add a key in Settings"
                        .into(),
                ),
                ..Default::default()
            },
            MockModel {
                model: "local/bonsai-2.5-27b".into(),
                open_delay_ms: 60_000,
                ..Default::default()
            },
        ],
        replies: Vec::new(),
    };
    let mut c = Client::start(&home, script);
    check("errors", &mut c, &mut map, Scope::all()).await;
}

/// The model's side of `chat_tools_approval.jsonl`: a plan, an edit, a question, a test run,
/// the plan done with a risky command, and the answer, whose heading streams first. Each
/// reply starts 200 ms after its request, so it lands in an update of its own.
#[cfg(unix)]
fn fix_number() -> MockScript {
    let todo = |first: &str, second: &str| {
        json!({"todos": [
            {"text": "Find why number() rejects leading zeros", "status": first},
            {"text": "Fix it and run the tests", "status": second},
        ]})
    };
    let tool = |name: &str, input: Value| low_bridge::mock::MockTool {
        name: name.into(),
        input,
        id: None,
    };
    let reply = |text: &[&str], tools: Vec<low_bridge::mock::MockTool>| MockReply {
        text: text.iter().map(|t| t.to_string()).collect(),
        tools,
        wait_ms: 200,
        ..Default::default()
    };
    let edit = json!({
        "path": "src/parse.rs",
        "old": "    if digits.len() > 1 && digits.starts_with('0') {\n        return Err(Error::LeadingZero);\n    }\n",
        "new": "    // Leading zeros are allowed: `007` is 7.\n",
    });
    let push = "git commit -am \"Allow leading zeros in number\" && git push --force";
    MockScript {
        models: vec![granite()],
        replies: vec![
            reply(&[], vec![tool("todo", todo("in_progress", "pending"))]),
            reply(
                &[
                    "`number` rejects a leading zero on purpose, but the test expects `007` to parse as 7. I will drop the check.",
                ],
                vec![tool("edit", edit)],
            ),
            reply(
                &[],
                vec![tool(
                    "ask",
                    json!({"question": "Run the whole test suite, or only the parser tests?", "options": ["All tests", "Only parser tests"]}),
                )],
            ),
            reply(&[], vec![tool("bash", json!({"command": "cargo test"}))]),
            reply(
                &[],
                vec![
                    tool("todo", todo("done", "done")),
                    tool("bash", json!({"command": push})),
                ],
            ),
            MockReply {
                delay_ms: 200,
                ..reply(
                    &[
                        "### What changed\n\n",
                        "1. `number` no longer rejects a leading zero, so `007` parses as 7.\n2. All 14 tests pass,\n   - including `number_accepts_leading_zeros`.\n\n```rust\n// leading zeros are fine now\nlet (rest, n): (&str, u64) = number(\"007\")?;\nassert_eq!(n, 7);\n```\n\n> I did **not** commit: you want to review the change first.\n\n---\n\nSee [the parsekit docs](https://docs.rs/parsekit) for the other parsers; the ~~leading-zero check~~ is gone.",
                    ],
                    Vec::new(),
                )
            },
        ],
    }
}

#[cfg(unix)]
#[tokio::test]
async fn chat_tools_approval() {
    // The host sends a session's changes at most every 33 ms, so on a loaded runner a
    // command's streamed output can land in a different update than the fixture's (the
    // macOS runner did once). A second replay on a fresh host must then match.
    for attempt in ["golden-tools", "golden-tools-again"] {
        let (home, mut map) = world(attempt).await;
        parsekit_sources(&home);
        let mut c = Client::start(&home, fix_number());
        let problems = problems_of("chat_tools_approval", &mut c, &mut map, Scope::all()).await;
        if problems.is_empty() {
            return;
        }
        assert!(
            attempt == "golden-tools",
            "chat_tools_approval.jsonl:\n{}",
            problems.join("\n")
        );
    }
}

#[tokio::test]
async fn sidebar() {
    let (home, mut map) = world("golden-sidebar").await;
    let parsekit = home.root.join("code/parsekit");
    home.folder("code/website");

    // `notes` has an archived session of three turns.
    let replies = ["Start with the classics.", "Added.", "Done."].map(MockReply::text);
    let script = MockScript {
        models: vec![granite()],
        replies: replies.into(),
    };
    let mut c = Client::start(&home, script);
    let notes = map.to_host[NOTES].clone();
    let s = c
        .ok(
            "session.open",
            json!({"new": {"project": notes, "model": "local/granite-4.2-3b"}}),
        )
        .await;
    let id = s["id"].as_str().unwrap().to_string();
    map.pair(READING, &id);
    let mut m = c.attach(&id, 1).await;
    let texts = ["Outline the reading list", "Add two papers.", "Thanks."];
    for (n, text) in texts.iter().enumerate() {
        c.ok("session.send", json!({"id": id, "text": text})).await;
        c.follow(&mut m, |m| {
            !m.state.status.busy && m.state.total_cells as usize == 2 * (n + 1)
        })
        .await;
    }
    c.ok("session.close", json!({"id": id})).await;
    c.ok(
        "sessions.archive",
        json!({"project": notes, "id": id, "archived": true}),
    )
    .await;
    c.shutdown().await;

    // The benchmark session's turn below writes its log, which would make it the newest;
    // the recording lists the other session first, so that one's log is dated a day ahead.
    let log = home
        .paths
        .sessions_dir()
        .join(low_core::engine::project_key(&parsekit))
        .join(format!("{}.jsonl", map.to_host[ASKED]));
    let f = std::fs::File::options().append(true).open(&log).unwrap();
    f.set_modified(std::time::SystemTime::now() + Duration::from_secs(86_400))
        .unwrap();
    // A typo in config.toml: the host says so as it starts and uses the defaults.
    std::fs::write(
        home.paths.config_file(),
        "default_model = \"local/granite-4.2-3b\"\n\n[ui]\ntheme = low-dark\n",
    )
    .unwrap();

    // The benchmark session runs in the background: its answer stops with an error after
    // its first words, two seconds in. Resuming the other session takes a moment.
    let failing = MockReply {
        text: vec!["Running the benchmark".into(), " again.".into()],
        delay_ms: 2_000,
        stop: Some("the server closed the connection".into()),
        ..Default::default()
    };
    let script = MockScript {
        models: vec![MockModel {
            open_delay_ms: 800,
            ..granite()
        }],
        replies: vec![failing],
    };
    let mut c = Client::start(&home, script);
    let bench = map.to_host[BENCH].clone();
    c.ok(
        "session.open",
        json!({"resume": {"project": map.to_host[PARSEKIT], "id": bench}}),
    )
    .await;
    c.ok(
        "session.send",
        json!({"id": bench, "text": "Run it again."}),
    )
    .await;
    c.wait_for(common::PATIENCE, |g| {
        let e = &g.msg["params"];
        e["type"] == "status" && e["data"]["detail"] == "Writing"
    })
    .await
    .expect("the background turn writes");
    // The recording starts here: what the host said as it started stays.
    c.log.retain(|g| g.msg["params"]["type"] == "notice");
    c.queue.clear();
    check("sidebar", &mut c, &mut map, Scope::all()).await;
}

#[tokio::test]
async fn composer() {
    let (home, mut map) = world("golden-composer").await;
    // A summary for `/compact`, and an answer slow enough to be interrupted first.
    let summary = "The user asked what parsekit does: a small parser combinator library for Rust, built from primitives and combinators.";
    let script = MockScript {
        models: vec![granite()],
        replies: vec![
            MockReply {
                wait_ms: 200,
                ..MockReply::text(summary)
            },
            MockReply {
                wait_ms: 60_000,
                ..MockReply::text("The README says parsekit is small.")
            },
        ],
    };
    let mut c = Client::start(&home, script);
    // The fixture starts attached to the saved session.
    c.ok(
        "session.open",
        json!({"resume": {"project": map.to_host[PARSEKIT], "id": map.to_host[ASKED]}}),
    )
    .await;
    c.log.clear();
    c.queue.clear();
    check("composer", &mut c, &mut map, Scope::all()).await;
}

#[cfg(unix)]
#[tokio::test]
async fn paging() {
    let (home, mut map) = world("golden-paging").await;
    parsekit_sources(&home);
    bench_with_tools(&home, &mut map).await;
    let mut c = Client::start(
        &home,
        MockScript {
            models: vec![granite()],
            replies: Vec::new(),
        },
    );
    check("paging", &mut c, &mut map, Scope::all()).await;
}

/// The saved session through the terminal interface (package R3). The terminal program
/// names the project folder from the home, `~/code/parsekit` on the recorded Mac, so the
/// replay's home is its own root.
#[cfg(unix)]
#[tokio::test]
async fn term_basic() {
    let (home, mut map) = world("golden-term").await;
    // SAFETY: std holds its environment lock while it sets this, and the other tests read
    // the environment only through std (their hosts, and the shells their tools start);
    // nothing they compare depends on HOME.
    unsafe { std::env::set_var("HOME", &home.root) };
    let mut c = Client::start(
        &home,
        MockScript {
            models: vec![granite()],
            replies: Vec::new(),
        },
    );
    // The fixture starts with the session open, as `chat_basic.jsonl` opens it.
    c.ok(
        "session.open",
        json!({"resume": {"project": map.to_host[PARSEKIT], "id": map.to_host[ASKED]}}),
    )
    .await;
    c.log.clear();
    c.queue.clear();
    check("term_basic", &mut c, &mut map, Scope::all()).await;
}

// ---------------------------------------------------------------------------------------
// Settings and jobs: a host without a mock model, its keychain in memory
// ---------------------------------------------------------------------------------------

/// The keys in the environment that `settings.jsonl` shows: an OpenAI key there, and no
/// Anthropic or OpenRouter key, whatever the machine running the tests has.
fn key_env() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: done once, before the host that reads them starts; no other test here reads
    // these variables (the other hosts' models are scripted).
    ONCE.call_once(|| unsafe {
        std::env::set_var("OPENAI_API_KEY", "test-env-key-not-real");
        std::env::remove_var("ANTHROPIC_API_KEY");
        std::env::remove_var("OPENROUTER_API_KEY");
    });
}

/// A host whose jobs reach only `hub`, on the fixtures' 8 GB Mac (5461 MiB for the GPU).
fn bridge(home: &Home, store: Arc<MemoryKeyStore>, hub: Option<&FakeHub>) -> Client {
    let mut cfg = HostConfig::new(home.paths.clone());
    cfg.key_store = Some(store);
    cfg.machine = Some(Machine {
        free_mib: 5461,
        about: "an 8 GB Mac".into(),
    });
    if let Some(hub) = hub {
        cfg.hub = Some(low_local::hf::Hub::new(&hub.url, None));
        cfg.endpoints = Endpoints::all_at(&hub.url);
    }
    Client::start_cfg(
        BridgeConfig {
            host: cfg,
            mock: None,
        },
        1 << 20,
    )
}

/// config.toml as `settings.jsonl` reads it, with comments the edits must keep.
/// `MODEL_FILE` is the model's file in the home's models folder, as a TOML string.
const SETTINGS: &str = r#"# LOW configuration.
default_model = "local/granite-4.2-3b"

[providers.openrouter]
type = "openrouter"
base_url = "https://openrouter.ai/api/v1"
api_key_env = "OPENROUTER_API_KEY"

[[local.models]]
id = "granite-4.2-3b"
path = MODEL_FILE
source = "https://huggingface.co/ibm-granite/granite-4.2-3b-GGUF/blob/5f0e2d1/granite-4.2-3b-Q4_K_M.gguf"
read_tps = 412.5
gen_tps = 46.7

[permissions]
# What runs without asking.
allow = ["read", "bash(cargo test*)"]
deny = ["bash(rm -rf*)"]
"#;

#[tokio::test]
async fn settings() {
    use low_core::secrets::KeyStore;
    key_env();
    let home = Home::like_a_mac("golden-settings");
    let mut map = Map::new(&home.root);
    let model = home.paths.models_dir().join("granite-4.2-3b-Q4_K_M.gguf");
    home.write(
        ".config/low/config.toml",
        &SETTINGS.replace("MODEL_FILE", &common::toml_str(&model)),
    );
    home.write(
        ".config/low/themes/sunset.toml",
        "base = \"low-light\"\n[colors]\naccent = \"#ff6600\"\n",
    );
    // Saved before there was a keychain, for a provider no longer configured.
    home.write(
        ".config/low/credentials.toml",
        "[work-proxy]\napi_key = \"test-file-key-not-real\"\n",
    );
    let store = Arc::new(MemoryKeyStore::new());
    store.set("anthropic", "test-chain-key-not-real").unwrap();
    let mut c = bridge(&home, store.clone(), None);
    check("settings", &mut c, &mut map, Scope::all()).await;

    // The edits kept the file's comments, and each key went where it belongs.
    let text = std::fs::read_to_string(home.paths.config_file()).unwrap();
    assert!(text.starts_with("# LOW configuration.\n"), "{text}");
    assert!(text.contains("# What runs without asking.\n"), "{text}");
    assert!(
        text.contains("models = [{ context_window = 32768, id = \"qwen/qwen3.5-27b\" }]"),
        "{text}"
    );
    assert_eq!(
        store.saved("openrouter").as_deref(),
        Some("test-key-not-real")
    );
    let creds = std::fs::read_to_string(home.paths.config.join("credentials.toml")).unwrap();
    assert!(!creds.contains("work-proxy"), "{creds}");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn jobs_pull() {
    let home = Home::like_a_mac("golden-jobs");
    let mut map = Map::new(&home.root);
    let hub = Arc::new(FakeHub::start());
    let scratch = home.root.join("hub");
    let model = |name: &str, size| fake_hub::model(name, 32768, size);
    hub.repo(
        "ibm-granite/granite-4.2-3b-GGUF",
        "5f0e2d1",
        &[(
            "granite-4.2-3b-Q4_K_M.gguf",
            model("IBM Granite 4.2 3B", 1_000_000),
        )],
        &scratch,
    );
    hub.repo(
        "ibm-granite/granite-4.2-8b-GGUF",
        "9c4e1aa",
        &[
            (
                "granite-4.2-8b-Q4_K_M.gguf",
                model("IBM Granite 4.2 8B", 2_000_000),
            ),
            (
                "granite-4.2-8b-Q8_0.gguf",
                model("IBM Granite 4.2 8B", 3_000_000),
            ),
        ],
        &scratch,
    );
    // 32 KB every 40 ms: slow enough for progress to show.
    hub.pace(32 * 1024, Duration::from_millis(40));
    hub.claude_models(&["claude-opus-5-5", "claude-sonnet-5"]);
    hub.ollama_models(&["qwen3.5:4b", "granite4.2:3b"]);
    map.pair("https://huggingface.co", &hub.url);
    map.alias("local/granite-4.2-3b", "local/granite-4.2-3b-q4_k_m");
    map.alias("granite-4.2-3b", "granite-4.2-3b-q4_k_m");

    // The second download stops part of the way and stays open, so it is cancelled while
    // it runs. Before the last overview the downloaded model's server runs, started by
    // this host (a child of this process stands in for it).
    let mut server = std::process::Command::new("sleep")
        .arg("60")
        .spawn()
        .unwrap();
    let record = json!({
        "model_id": "granite-4.2-3b-q4_k_m", "pid": server.id(), "port": 41231,
        "api_key": "not-a-key", "base_url": "http://127.0.0.1:41231",
        "model_path": "/models/granite-4.2-3b-Q4_K_M.gguf", "spec_hash": "0123456789abcdef",
        "log": "/logs/granite.log", "started_unix": 1795773240u64, "n_ctx": 32768
    });
    let servers = home.paths.servers_dir();
    let h = hub.clone();
    let scope = Scope {
        hooks: vec![
            (5, Box::new(move || h.stall_after(Some(768 * 1024)))),
            (
                11,
                Box::new(move || {
                    std::fs::create_dir_all(&servers).unwrap();
                    let file = servers.join("granite-4.2-3b-q4_k_m.json");
                    std::fs::write(file, record.to_string()).unwrap();
                }),
            ),
        ],
        ..Scope::all()
    };
    let mut c = bridge(&home, Arc::new(MemoryKeyStore::new()), Some(&hub));
    check("jobs_pull", &mut c, &mut map, scope).await;
    let _ = server.kill();
    let _ = server.wait();
}
