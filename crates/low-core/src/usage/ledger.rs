//! The usage ledger: every request's [`UsageRecord`], one JSON line each, in
//! `<state>/usage/YYYY-MM.jsonl` (named by the record's `day`), mode 0600.
//!
//! Writing is two cheap appends per request (the session log's and this one): no fsync,
//! no read, no lock across processes, no thread. Several LOW processes append to the same
//! file; a line is far below a pipe buffer, so appends do not interleave in practice, and
//! readers skip a line that does not parse. A failure is logged once and never fails a
//! turn.

use crate::config::{Config, Paths};
use low_types::{Rate, UsageRecord};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::File;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Where finished requests go: the ledger in production, nothing when `[usage] record =
/// false`, memory in tests (`Extras.usage`).
pub trait UsageSink: Send + Sync {
    /// Keep one request. Never fails: a problem is logged.
    fn record(&self, r: &UsageRecord);

    /// A price was applied (its [`Rate::id`] is in a record): note it in the price
    /// journal once, so an old record's price can be shown later. The default keeps
    /// nothing.
    fn price(&self, _provider: &str, _model: &str, _rate: &Rate, _source: Option<&str>) {}
}

/// Keeps nothing.
pub struct NullSink;

impl UsageSink for NullSink {
    fn record(&self, _: &UsageRecord) {}
}

/// Keeps records in memory, for tests.
#[derive(Default)]
pub struct MemorySink {
    records: Mutex<Vec<UsageRecord>>,
    prices: Mutex<Vec<String>>,
}

impl MemorySink {
    pub fn records(&self) -> Vec<UsageRecord> {
        self.records.lock().unwrap().clone()
    }

    /// The price ids noted, in order, once each.
    pub fn prices(&self) -> Vec<String> {
        self.prices.lock().unwrap().clone()
    }
}

impl UsageSink for MemorySink {
    fn record(&self, r: &UsageRecord) {
        self.records.lock().unwrap().push(r.clone());
    }

    fn price(&self, _provider: &str, _model: &str, rate: &Rate, _source: Option<&str>) {
        let mut p = self.prices.lock().unwrap();
        if !p.contains(&rate.id) {
            p.push(rate.id.clone());
        }
    }
}

/// One line of `prices.jsonl`: a price that some record names.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PriceNote {
    pub id: String,
    pub provider: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub as_of: Option<String>,
    pub rate: Rate,
}

/// The ledger of a month (`2026-11`) in `dir`.
pub fn ledger_path(dir: &Path, month: &str) -> PathBuf {
    dir.join(format!("{month}.jsonl"))
}

/// The price journal in `dir`.
pub fn journal_path(dir: &Path) -> PathBuf {
    dir.join("prices.jsonl")
}

/// `2026-11` of `2026-11-29`.
pub fn month_of(day: &str) -> &str {
    day.get(..7).unwrap_or(day)
}

/// One ledger line, or `None` for a line that does not parse (counted as skipped).
pub fn parse_line(line: &str) -> Option<UsageRecord> {
    serde_json::from_str(line.trim()).ok()
}

/// Every record of a ledger file, and how many lines were skipped. A missing file is
/// empty.
pub fn read_ledger(path: &Path) -> std::io::Result<(Vec<UsageRecord>, u64)> {
    let f = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Vec::new(), 0)),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    let mut skipped = 0;
    for line in std::io::BufReader::new(f).lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        match parse_line(&line) {
            Some(r) => out.push(r),
            None => skipped += 1,
        }
    }
    Ok((out, skipped))
}

/// The ledger writer.
pub struct LedgerSink {
    dir: PathBuf,
    /// The month open now, and its file.
    file: Mutex<Option<(String, File)>>,
    /// The price ids already in the journal: read once, lazily.
    noted: Mutex<Option<HashSet<String>>>,
    warned: AtomicBool,
}

impl LedgerSink {
    /// A writer for `dir` (`Paths::usage_dir`). Touches no file until the first record.
    pub fn new(dir: PathBuf) -> LedgerSink {
        LedgerSink {
            dir,
            file: Mutex::new(None),
            noted: Mutex::new(None),
            warned: AtomicBool::new(false),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn warn_once(&self, what: &str, e: &std::io::Error) {
        if !self.warned.swap(true, Ordering::Relaxed) {
            tracing::warn!("usage history: cannot {what}: {e}; requests are not recorded");
        }
    }

    fn open(&self, path: &Path) -> std::io::Result<File> {
        std::fs::create_dir_all(&self.dir)?;
        let mut o = std::fs::OpenOptions::new();
        o.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        o.open(path)
    }

    fn append(&self, r: &UsageRecord) -> std::io::Result<()> {
        let mut line = serde_json::to_string(r).map_err(std::io::Error::other)?;
        line.push('\n');
        let month = month_of(&r.day).to_string();
        let mut slot = self.file.lock().unwrap();
        if slot.as_ref().is_none_or(|(m, _)| *m != month) {
            let f = self.open(&ledger_path(&self.dir, &month))?;
            *slot = Some((month, f));
        }
        let (_, f) = slot.as_mut().expect("just opened");
        // One write of the whole line, so concurrent appenders do not interleave.
        f.write_all(line.as_bytes())
    }
}

impl UsageSink for LedgerSink {
    fn record(&self, r: &UsageRecord) {
        if let Err(e) = self.append(r) {
            self.warn_once("write the ledger", &e);
        }
    }

    fn price(&self, provider: &str, model: &str, rate: &Rate, source: Option<&str>) {
        let mut noted = self.noted.lock().unwrap();
        let seen = noted.get_or_insert_with(|| {
            let Ok(text) = std::fs::read_to_string(journal_path(&self.dir)) else {
                return HashSet::new();
            };
            text.lines()
                .filter_map(|l| serde_json::from_str::<PriceNote>(l).ok())
                .map(|n| n.id)
                .collect()
        });
        if !seen.insert(rate.id.clone()) {
            return;
        }
        let note = PriceNote {
            id: rate.id.clone(),
            provider: provider.into(),
            model: model.into(),
            source: source.map(str::to_string),
            as_of: rate.as_of.clone(),
            rate: rate.clone(),
        };
        let write = || -> std::io::Result<()> {
            let mut line = serde_json::to_string(&note).map_err(std::io::Error::other)?;
            line.push('\n');
            self.open(&journal_path(&self.dir))?
                .write_all(line.as_bytes())
        };
        if let Err(e) = write() {
            self.warn_once("write the price journal", &e);
        }
    }
}

/// The sink a session's engine writes to: the ledger in `paths`, or nothing when
/// `[usage] record = false`.
pub fn ledger_sink(paths: &Paths, cfg: &Config) -> Arc<dyn UsageSink> {
    if cfg.usage.record {
        Arc::new(LedgerSink::new(paths.usage_dir()))
    } else {
        Arc::new(NullSink)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::{Billing, Usage, UsageKind};

    fn record(day: &str, seq: u32) -> UsageRecord {
        UsageRecord {
            agent: None,
            at_ms: 1,
            day: day.into(),
            session: None,
            seq,
            turn: None,
            parent: None,
            project: String::new(),
            provider: "local".into(),
            model: "m".into(),
            served: None,
            kind: UsageKind::Bench,
            billing: Billing::Local,
            usage: Usage {
                input: 10,
                output: 2,
                ..Default::default()
            },
            cost_usd: None,
            api_equiv_usd: None,
            price: None,
            wall_ms: 5,
            ttft_ms: None,
            retries: 0,
            requests: 1,
            approx: false,
            partial: false,
            cache_expect: 0,
            cache_miss: None,
        }
    }

    #[test]
    fn records_go_to_their_month_and_are_read_back() {
        let dir = crate::tools::testutil::tempdir("ledger").join("usage");
        let sink = LedgerSink::new(dir.clone());
        assert!(!dir.exists(), "nothing is touched before a record");
        sink.record(&record("2026-11-30", 1));
        sink.record(&record("2026-12-01", 2));
        sink.record(&record("2026-11-30", 3));
        let (nov, skipped) = read_ledger(&ledger_path(&dir, "2026-11")).unwrap();
        assert_eq!(nov.iter().map(|r| r.seq).collect::<Vec<_>>(), [1, 3]);
        assert_eq!(skipped, 0);
        let (dec, _) = read_ledger(&ledger_path(&dir, "2026-12")).unwrap();
        assert_eq!(dec, [record("2026-12-01", 2)]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(ledger_path(&dir, "2026-11"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // A torn or foreign line is skipped and counted.
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(ledger_path(&dir, "2026-11"))
            .unwrap();
        f.write_all(b"{\"at_ms\":\n").unwrap();
        let (nov, skipped) = read_ledger(&ledger_path(&dir, "2026-11")).unwrap();
        assert_eq!((nov.len(), skipped), (2, 1));
        assert_eq!(read_ledger(&dir.join("1999-01.jsonl")).unwrap().0, []);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn two_writers_lose_no_line() {
        let dir = crate::tools::testutil::tempdir("ledger-two").join("usage");
        let a = Arc::new(LedgerSink::new(dir.clone()));
        let b = Arc::new(LedgerSink::new(dir.clone()));
        let run = |s: Arc<LedgerSink>, base: u32| {
            std::thread::spawn(move || {
                for i in 0..1000 {
                    s.record(&record("2026-11-29", base + i));
                }
            })
        };
        let (ta, tb) = (run(a, 0), run(b, 10_000));
        ta.join().unwrap();
        tb.join().unwrap();
        let (all, skipped) = read_ledger(&ledger_path(&dir, "2026-11")).unwrap();
        assert_eq!((all.len(), skipped), (2000, 0));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn a_price_is_journalled_once_across_writers() {
        let dir = crate::tools::testutil::tempdir("journal").join("usage");
        let rate = crate::pricing::fixed(1.0, 2.0);
        let sink = LedgerSink::new(dir.clone());
        sink.price("p", "m", &rate, Some("https://example.com/prices"));
        sink.price("p", "m", &rate, None);
        // A later process reads the journal before it adds to it.
        LedgerSink::new(dir.clone()).price("p", "m", &rate, None);
        let text = std::fs::read_to_string(journal_path(&dir)).unwrap();
        assert_eq!(text.lines().count(), 1, "{text}");
        let note: PriceNote = serde_json::from_str(text.lines().next().unwrap()).unwrap();
        assert_eq!(note.id, rate.id);
        assert_eq!(note.source.as_deref(), Some("https://example.com/prices"));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn recording_can_be_turned_off() {
        let home = crate::tools::testutil::tempdir("ledger-off");
        let paths = Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None);
        let mut cfg = Config::default();
        cfg.usage.record = false;
        ledger_sink(&paths, &cfg).record(&record("2026-11-29", 1));
        assert!(!paths.usage_dir().exists());
        cfg.usage.record = true;
        ledger_sink(&paths, &cfg).record(&record("2026-11-29", 1));
        assert!(ledger_path(&paths.usage_dir(), "2026-11").exists());
        let _ = std::fs::remove_dir_all(&home);
    }
}
