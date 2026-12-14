//! Reading sessions saved before LOW kept each request (plan section 1.4): a cheap scan of
//! `<state>/sessions/*/*.jsonl` and `*/<id>/agents/*.jsonl`, legacy turns as `approx`
//! records, `Record::Usage` lines the ledger lacks as they are. `import.json` says it ran.
//!
//! - Only lines that start with `{"t":"session"`, `{"t":"resume"`, `{"t":"turn"` or
//!   `{"t":"usage"` are parsed (serde writes the tag first); the others, transcript items
//!   that can be megabytes, are passed over as bytes and never held.
//! - A legacy turn is a `Record::Turn` with requests and no `Record::Usage` of a turn
//!   since the turn before it. It becomes one `approx` record: the turn's totals, its
//!   ordinal in the log as `turn`, the model and time of the last `session` or `resume`
//!   record, the billing class today's config gives that model.
//! - In `agents/` logs only `Record::Usage` is read: a child's legacy turns are already
//!   inside its parent's.
//! - A `Record::Usage` whose `seq` is above the highest the ledger holds for its session
//!   is added as it is: the ledger is recovered from the logs.
//! - Idempotent: what the ledger holds of each session (its highest `seq`, its `approx`
//!   turns) comes from the month indexes, so running it again adds nothing.

use super::Store;
use super::ledger::{LedgerSink, UsageSink};
use super::rollup::{self, SeqMark};
use crate::config::{Config, Paths, ProviderType};
use crate::session::Record;
use low_providers::CancellationToken;
use low_types::{
    Billing, ModelRef, ProviderKind, SessionId, UsageImportResult, UsageKind, UsageRecord,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};

/// The file that says older sessions were read in.
pub(super) fn marker(paths: &Paths) -> std::path::PathBuf {
    paths.usage_dir().join("import.json")
}

pub(super) fn imported(paths: &Paths) -> bool {
    marker(paths).exists()
}

/// `import.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Marker {
    v: u32,
    done_at_ms: i64,
    logs: u64,
    records: u64,
}

/// A `Record::Usage` newer than this (ms) may still be on its way to the ledger from a
/// session that is running: it is left for the session to write.
const SETTLE_MS: i64 = 60_000;

pub(super) fn run(
    paths: &Paths,
    cfg: &Config,
    progress: &(dyn Fn(u64, u64) + Send + Sync),
    cancel: &CancellationToken,
) -> io::Result<UsageImportResult> {
    let logs = logs(&paths.sessions_dir());
    let total = logs.len() as u64;
    progress(0, total);
    // What the ledger holds now.
    let store = Store::open(paths);
    let dir = store.dir();
    let months = rollup::months(&dir)?;
    let mut marks: BTreeMap<String, SeqMark> = store.with_months(&months, |m| {
        let mut all: BTreeMap<String, SeqMark> = BTreeMap::new();
        for idx in m {
            for (s, mark) in &idx.seq {
                let to = all.entry(s.clone()).or_default();
                to.max_seq = to.max_seq.max(mark.max_seq);
                to.approx_turns.extend(&mark.approx_turns);
            }
        }
        for mark in all.values_mut() {
            mark.approx_turns.sort_unstable();
            mark.approx_turns.dedup();
        }
        all
    })?;
    let sink = LedgerSink::new(dir.clone());
    let settled = super::now_ms() - SETTLE_MS;
    let mut out = UsageImportResult::default();
    for (i, log) in logs.iter().enumerate() {
        if cancel.is_cancelled() {
            return Ok(out);
        }
        let found = match read_log(&log.path, log.agent, cfg) {
            Ok(f) => f,
            Err(e) => {
                tracing::warn!("usage import: cannot read {}: {e}", log.path.display());
                Found::default()
            }
        };
        for r in found.usage {
            let Some(s) = &r.session else { continue };
            let mark = marks.entry(s.0.clone()).or_default();
            if r.seq > mark.max_seq && r.at_ms <= settled {
                mark.max_seq = r.seq;
                sink.record(&r);
                out.records += 1;
            }
        }
        for r in found.legacy {
            let (Some(s), Some(t)) = (&r.session, r.turn) else {
                continue;
            };
            let mark = marks.entry(s.0.clone()).or_default();
            if let Err(at) = mark.approx_turns.binary_search(&t) {
                mark.approx_turns.insert(at, t);
                sink.record(&r);
                out.records += 1;
                out.approx += 1;
            }
        }
        out.logs += 1;
        progress(i as u64 + 1, total);
    }
    let m = Marker {
        v: 1,
        done_at_ms: super::now_ms(),
        logs: out.logs,
        records: out.records,
    };
    std::fs::create_dir_all(&dir)?;
    let path = marker(paths);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(&m).map_err(io::Error::other)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(out)
}

/// One session log to read.
struct Log {
    path: PathBuf,
    /// A sub-agent's log (`<id>/agents/<child>.jsonl`).
    agent: bool,
}

/// Every session log under `sessions`: each project folder's `*.jsonl`, and the
/// `<id>/agents/*.jsonl` beside them, in a stable order.
fn logs(sessions: &Path) -> Vec<Log> {
    let mut out = Vec::new();
    let jsonl = |dir: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "jsonl"))
            .collect();
        v.sort();
        v
    };
    let mut projects: Vec<PathBuf> = std::fs::read_dir(sessions)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    projects.sort();
    for project in projects {
        for path in jsonl(&project) {
            let agents = path.with_extension("").join("agents");
            out.push(Log { path, agent: false });
            out.extend(
                jsonl(&agents)
                    .into_iter()
                    .map(|path| Log { path, agent: true }),
            );
        }
    }
    out
}

/// What a log holds for the ledger.
#[derive(Default)]
struct Found {
    /// Its `Record::Usage` records.
    usage: Vec<UsageRecord>,
    /// Its legacy turns, as `approx` records.
    legacy: Vec<UsageRecord>,
}

/// The lines worth parsing start with one of these.
const WANTED: [&[u8]; 4] = [
    br#"{"t":"session""#,
    br#"{"t":"resume""#,
    br#"{"t":"turn""#,
    br#"{"t":"usage""#,
];
/// Enough of a line to tell.
const PEEK: usize = 16;

/// Call `f` with each line of `path` that starts with a [`WANTED`] tag; the other lines
/// are passed over without being kept.
pub(super) fn wanted_lines(path: &Path, mut f: impl FnMut(&[u8])) -> io::Result<()> {
    #[derive(PartialEq)]
    enum Mode {
        Head,
        Keep,
        Skip,
    }
    let wanted = |head: &[u8]| WANTED.iter().any(|w| head.starts_with(w));
    let mut rd = io::BufReader::with_capacity(64 * 1024, std::fs::File::open(path)?);
    let mut line = Vec::new();
    let mut mode = Mode::Head;
    loop {
        let buf = rd.fill_buf()?;
        if buf.is_empty() {
            if mode == Mode::Keep || (mode == Mode::Head && wanted(&line)) {
                f(&line);
            }
            return Ok(());
        }
        let nl = buf.iter().position(|&b| b == b'\n');
        let end = nl.unwrap_or(buf.len());
        let mut used = match mode {
            Mode::Head => {
                let take = (PEEK - line.len()).min(end);
                line.extend_from_slice(&buf[..take]);
                if line.len() >= PEEK || nl == Some(take) {
                    mode = if wanted(&line) {
                        Mode::Keep
                    } else {
                        Mode::Skip
                    };
                }
                take
            }
            Mode::Keep => {
                line.extend_from_slice(&buf[..end]);
                end
            }
            Mode::Skip => end,
        };
        if mode != Mode::Head && nl == Some(used) {
            used += 1;
            if mode == Mode::Keep {
                f(&line);
            }
            line.clear();
            mode = Mode::Head;
        }
        rd.consume(used);
    }
}

/// The model and time a log's turns ran with: its last `session` or `resume` record.
struct Context {
    model: String,
    at: String,
}

fn read_log(path: &Path, agent: bool, cfg: &Config) -> io::Result<Found> {
    let mut found = Found::default();
    let mut id: Option<SessionId> = path
        .file_stem()
        .map(|s| SessionId(s.to_string_lossy().into_owned()));
    let mut cwd = String::new();
    let mut ctx: Option<Context> = None;
    let mut ordinal = 0u32;
    let mut turn_usage = false;
    let mtime_ms = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| jiff::Timestamp::try_from(t).ok())
        .map(|t| t.as_millisecond());
    wanted_lines(path, |line| {
        let Ok(rec) = serde_json::from_slice::<Record>(line) else {
            return;
        };
        match rec {
            Record::Session {
                id: sid,
                cwd: c,
                created,
                model,
                ..
            } => {
                id = Some(sid);
                cwd = c;
                ctx = Some(Context { model, at: created });
            }
            Record::Resume { at, model, .. } => ctx = Some(Context { model, at }),
            Record::Usage { r } => {
                turn_usage |= r.turn.is_some();
                found.usage.push(r);
            }
            Record::Turn { stats } => {
                ordinal += 1;
                let legacy = !turn_usage && stats.requests > 0;
                turn_usage = false;
                if agent || !legacy {
                    return;
                }
                let Some(c) = &ctx else { return };
                let at_ms = local_ms(&c.at).or(mtime_ms).unwrap_or(0);
                let model: ModelRef = c
                    .model
                    .parse()
                    .unwrap_or_else(|_| ModelRef::new("unknown", c.model.clone()));
                let billing = billing_of(cfg, &model);
                let cost = stats.cost_usd.filter(|_| billing == Billing::Metered);
                found.legacy.push(UsageRecord {
                    agent: None,
                    at_ms,
                    day: super::day_of(at_ms),
                    session: id.clone(),
                    seq: 0,
                    turn: Some(ordinal),
                    parent: None,
                    project: cwd.clone(),
                    provider: model.provider,
                    model: model.model,
                    served: None,
                    kind: UsageKind::Turn,
                    billing,
                    usage: stats.usage,
                    cost_usd: cost,
                    api_equiv_usd: None,
                    price: cost.map(|_| "legacy".into()),
                    wall_ms: stats.wall_ms,
                    ttft_ms: None,
                    retries: 0,
                    requests: stats.requests,
                    approx: true,
                    partial: false,
                    cache_expect: 0,
                    cache_miss: None,
                });
            }
            _ => {}
        }
    })?;
    Ok(found)
}

/// Unix ms of a log's local time, `2026-11-29 09:15` (or an RFC 3339 time).
fn local_ms(at: &str) -> Option<i64> {
    let at = at.trim();
    if let Ok(dt) = jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M", at) {
        return dt
            .to_zoned_datetime(jiff::tz::TimeZone::system())
            .ok()
            .map(|z| z.timestamp().as_millisecond());
    }
    at.parse::<jiff::Timestamp>()
        .ok()
        .map(|t| t.as_millisecond())
}

/// Who pays for `model`'s requests by today's config (plan section 2.3).
fn billing_of(cfg: &Config, model: &ModelRef) -> Billing {
    let kind = match model.provider.as_str() {
        "local" => ProviderKind::LlamaServer,
        "mock" => ProviderKind::Mock,
        p => match crate::settings::provider_kind(cfg, p) {
            ProviderType::OpenaiCompatible | ProviderType::Openrouter | ProviderType::Venice => {
                ProviderKind::OpenAiCompat
            }
            ProviderType::LlamaServer => ProviderKind::LlamaServer,
            ProviderType::Ollama => ProviderKind::Ollama,
            ProviderType::Openai => ProviderKind::OpenAi,
            ProviderType::Anthropic => ProviderKind::Anthropic,
            ProviderType::Chatgpt => ProviderKind::OpenAiResponses,
        },
    };
    crate::pricing::billing(cfg, model, kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_huge_line_is_passed_over_and_the_wanted_ones_are_whole() {
        let dir = crate::tools::testutil::tempdir("import-lines");
        let path = dir.join("log.jsonl");
        let mut f = std::fs::File::create(&path).unwrap();
        writeln!(f, r#"{{"t":"session","x":1}}"#).unwrap();
        let big = "x".repeat(5 * 1024 * 1024);
        writeln!(f, r#"{{"t":"item","text":"{big}"}}"#).unwrap();
        writeln!(f, "{{}}").unwrap();
        writeln!(f, r#"{{"t":"turnover"}}"#).unwrap();
        let long_turn = format!(r#"{{"t":"turn","pad":"{}"}}"#, "y".repeat(200_000));
        writeln!(f, "{long_turn}").unwrap();
        write!(f, r#"{{"t":"usage","last":true}}"#).unwrap();
        drop(f);
        let mut got = Vec::new();
        let mut longest = 0;
        wanted_lines(&path, |l| {
            longest = longest.max(l.len());
            got.push(String::from_utf8_lossy(&l[..l.len().min(20)]).into_owned());
        })
        .unwrap();
        assert_eq!(
            got,
            [
                r#"{"t":"session","x":1"#,
                r#"{"t":"turn","pad":"y"#,
                r#"{"t":"usage","last":"#
            ]
        );
        assert_eq!(longest, long_turn.len(), "kept lines are whole");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn log_times_are_local() {
        let ms = local_ms("2026-11-29 09:15").unwrap();
        assert_eq!(super::super::day_of(ms), "2026-11-29");
        assert_eq!(local_ms("2026-11-29T09:15:00Z"), Some(1_795_943_700_000));
        assert_eq!(local_ms("yesterday"), None);
    }
}
