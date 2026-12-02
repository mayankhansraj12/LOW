//! The rollup of a month's ledger (`YYYY-MM.idx.json`): buckets by day, root session,
//! project, provider, model, kind and billing, folded incrementally by readers
//! ([`MonthIndex::catch_up`]), never by writers. Plan section 1.3.
//!
//! A reader stats the ledger: when its length is the index's `offset`, the index is
//! fresh and nothing else is read. When the ledger grew, only the new complete lines are
//! read and folded in (a torn last line waits for the next read). When it shrank, it was
//! replaced, and is folded again from the start. The index is then written beside the
//! ledger (a temporary file renamed over it), best effort: two processes racing both
//! write a valid prefix, and the loser folds a few lines again next time.

use super::Store;
use super::ledger::{ledger_path, parse_line};
use low_types::{Billing, CacheMiss, Usage, UsageKind, UsageRecord};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{self, BufRead, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

/// The index format; an index of another version is folded again. 2: the cache and speed
/// sums of plan-frontier 5.3. 3: turns and requests with unreported cache writes.
pub(super) const VERSION: u32 = 3;

/// The parsed indexes a [`Store`] keeps in memory: about a year, so a year's summary
/// stats each ledger and reads nothing else.
pub(super) const CACHED_MONTHS: usize = 13;

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// A month's rollup.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct MonthIndex {
    pub v: u32,
    pub month: String,
    /// Ledger bytes folded in, always at a line's end.
    pub offset: u64,
    /// Lines folded in, and lines that did not parse.
    pub records: u64,
    pub skipped: u64,
    /// `2026-11-29` → its buckets.
    pub days: BTreeMap<String, Vec<Bucket>>,
    /// Session id (the record's own, not its root) → what the ledger holds of it, so the
    /// import adds only what is missing.
    pub seq: BTreeMap<String, SeqMark>,
}

/// What the ledger holds of one session.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct SeqMark {
    /// The highest request number.
    pub max_seq: u32,
    /// The turns of an older log that were rebuilt from their totals (`approx`), sorted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub approx_turns: Vec<u32>,
    /// The turn number of its last turn request folded in ([`starts_turn`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_turn: Option<u32>,
}

/// Counting turns as records are folded: a session's turn request whose turn number is
/// not the one before it starts a turn. Older records have their numbers too, so they
/// count the same way.
pub(super) fn starts_turn(last: &mut Option<u32>, r: &UsageRecord) -> bool {
    if r.kind != UsageKind::Turn || r.turn.is_none() || *last == r.turn {
        return false;
    }
    *last = r.turn;
    true
}

/// The sums of the records of one day that share a root session, project, provider,
/// model, kind and billing class.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Bucket {
    /// The root session: a sub-agent's parent, else its own; empty without one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub session: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub project: String,
    pub provider: String,
    pub model: String,
    pub kind: UsageKind,
    pub billing: Billing,
    pub requests: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub retries: u64,
    pub usage: Usage,
    pub wall_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_equiv_usd: Option<f64>,
    /// Requests of metered records without a price.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub unpriced: u64,
    /// Requests of `approx` records.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub approx: u64,
    /// Requests of `partial` records.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub partial: u64,
    /// When the newest of them ended, Unix ms.
    pub last_ms: i64,
    /// The sum of their `cache_expect`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cache_expect: u64,
    /// Requests that report a first token, the sum of those times, and their output tokens
    /// and time after the first token (for tokens per second of writing).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ttft_n: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ttft_ms: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gen_out: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gen_ms: u64,
    /// The requests that missed the cache ([`UsageRecord::missed_cache`]), by reason.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub misses: BTreeMap<CacheMiss, MissSum>,
    /// Turns that started among them ([`starts_turn`]).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub turns: u64,
    /// Requests of routes that do not report cache writes.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cache_write_unreported: u64,
}

/// The cache misses of a bucket for one reason.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct MissSum {
    pub requests: u64,
    /// Expected from the cache and not read from it.
    pub tokens: u64,
}

impl Bucket {
    pub fn of(r: &UsageRecord) -> Bucket {
        Bucket {
            session: r.root_session().map(|s| s.0.clone()).unwrap_or_default(),
            project: r.project.clone(),
            provider: r.provider.clone(),
            model: r.model.clone(),
            kind: r.kind,
            billing: r.billing,
            requests: 0,
            retries: 0,
            usage: Usage::default(),
            wall_ms: 0,
            cost_usd: None,
            api_equiv_usd: None,
            unpriced: 0,
            approx: 0,
            partial: 0,
            last_ms: i64::MIN,
            cache_expect: 0,
            ttft_n: 0,
            ttft_ms: 0,
            gen_out: 0,
            gen_ms: 0,
            misses: BTreeMap::new(),
            turns: 0,
            cache_write_unreported: 0,
        }
    }

    pub fn holds(&self, r: &UsageRecord) -> bool {
        self.kind == r.kind
            && self.billing == r.billing
            && self.model == r.model
            && self.provider == r.provider
            && self.project == r.project
            && match r.root_session() {
                Some(s) => self.session == s.0,
                None => self.session.is_empty(),
            }
    }

    pub fn add(&mut self, r: &UsageRecord) {
        let n = u64::from(r.requests);
        self.requests += n;
        self.retries += u64::from(r.retries);
        self.usage.add(&r.usage);
        self.wall_ms += r.wall_ms;
        if let Some(c) = r.cost_usd {
            *self.cost_usd.get_or_insert(0.0) += c;
        }
        if let Some(c) = r.api_equiv_usd {
            *self.api_equiv_usd.get_or_insert(0.0) += c;
        }
        if r.unpriced() {
            self.unpriced += n;
        }
        if r.approx {
            self.approx += n;
        }
        if r.partial {
            self.partial += n;
        }
        if r.usage.cache_write_reported == Some(false) {
            self.cache_write_unreported += n;
        }
        self.last_ms = self.last_ms.max(r.at_ms);
        self.cache_expect += r.cache_expect;
        if let Some(t) = r.ttft_ms {
            self.ttft_n += 1;
            self.ttft_ms += t;
            self.gen_out += r.usage.output;
            self.gen_ms += r.wall_ms.saturating_sub(t);
        }
        if r.missed_cache() {
            let m = self
                .misses
                .entry(r.cache_miss.unwrap_or(CacheMiss::Unknown))
                .or_default();
            m.requests += n;
            m.tokens += r.cache_expect.saturating_sub(r.usage.cache_read);
        }
    }
}

impl MonthIndex {
    pub fn new(month: &str) -> MonthIndex {
        MonthIndex {
            v: VERSION,
            month: month.to_string(),
            ..Default::default()
        }
    }

    /// Fold one record in.
    pub fn fold(&mut self, r: &UsageRecord) {
        self.records += 1;
        let mut turned = false;
        if let Some(s) = &r.session {
            let mark = match self.seq.get_mut(&s.0) {
                Some(m) => m,
                None => self.seq.entry(s.0.clone()).or_default(),
            };
            mark.max_seq = mark.max_seq.max(r.seq);
            turned = starts_turn(&mut mark.last_turn, r);
            if r.approx
                && let Some(t) = r.turn
                && let Err(i) = mark.approx_turns.binary_search(&t)
            {
                mark.approx_turns.insert(i, t);
            }
        }
        let day = match self.days.get_mut(&r.day) {
            Some(d) => d,
            None => self.days.entry(r.day.clone()).or_default(),
        };
        let at = match day.iter().position(|b| b.holds(r)) {
            Some(i) => i,
            None => {
                day.push(Bucket::of(r));
                day.len() - 1
            }
        };
        day[at].add(r);
        if turned {
            day[at].turns += 1;
        }
    }

    /// Fold in what the ledger at `path` gained since the last time; `read` counts the
    /// ledger bytes read. Returns whether the index changed.
    pub fn catch_up(&mut self, path: &Path, read: &mut u64) -> io::Result<bool> {
        let len = match std::fs::metadata(path) {
            Ok(m) => m.len(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                // The ledger is the truth: without it, the month is empty.
                let was = self.offset != 0 || self.records != 0 || self.skipped != 0;
                *self = MonthIndex::new(&self.month);
                return Ok(was);
            }
            Err(e) => return Err(e),
        };
        if len == self.offset {
            return Ok(false);
        }
        if len < self.offset {
            *self = MonthIndex::new(&self.month);
        }
        let mut f = std::fs::File::open(path)?;
        f.seek(SeekFrom::Start(self.offset))?;
        let mut rd = io::BufReader::with_capacity(64 * 1024, f.take(len - self.offset));
        let mut line = Vec::new();
        let mut changed = false;
        loop {
            line.clear();
            let n = rd.read_until(b'\n', &mut line)?;
            *read += n as u64;
            if n == 0 || line.last() != Some(&b'\n') {
                // The end, or a line still being written: it waits.
                break;
            }
            self.offset += n as u64;
            changed = true;
            let text = &line[..n - 1];
            if text.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            match std::str::from_utf8(text).ok().and_then(parse_line) {
                Some(r) => self.fold(&r),
                None => self.skipped += 1,
            }
        }
        Ok(changed)
    }

    /// The index saved beside the ledgers, or a new one when it is missing, of another
    /// version or another month, or does not parse.
    pub fn load(dir: &Path, month: &str) -> MonthIndex {
        std::fs::read(index_path(dir, month))
            .ok()
            .and_then(|b| serde_json::from_slice::<MonthIndex>(&b).ok())
            .filter(|i| i.v == VERSION && i.month == month)
            .unwrap_or_else(|| MonthIndex::new(month))
    }

    /// Write the index beside the ledger: a temporary file renamed over the old one.
    /// Best effort: a failure costs a fold next time.
    pub fn save(&self, dir: &Path) {
        let path = index_path(dir, &self.month);
        let tmp = dir.join(format!(".{}.idx.{}.tmp", self.month, std::process::id()));
        let write = || -> io::Result<()> {
            let bytes = serde_json::to_vec(self).map_err(io::Error::other)?;
            std::fs::write(&tmp, bytes)?;
            std::fs::rename(&tmp, &path)
        };
        if let Err(e) = write() {
            let _ = std::fs::remove_file(&tmp);
            tracing::debug!("usage history: cannot save {}: {e}", path.display());
        }
    }

    /// The first day with a record.
    pub fn first_day(&self) -> Option<&str> {
        self.days.keys().next().map(String::as_str)
    }
}

/// `2026-11.idx.json` in `dir`.
pub(super) fn index_path(dir: &Path, month: &str) -> PathBuf {
    dir.join(format!("{month}.idx.json"))
}

/// The months that have a ledger in `dir`, oldest first.
pub(super) fn months(dir: &Path) -> io::Result<Vec<String>> {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out: Vec<String> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let month = name.strip_suffix(".jsonl")?;
            is_month(month).then(|| month.to_string())
        })
        .collect();
    out.sort();
    Ok(out)
}

/// `2026-11`.
pub(super) fn is_month(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 7
        && b[4] == b'-'
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[5..].iter().all(u8::is_ascii_digit)
}

impl Store {
    /// Run `f` over the fresh indexes of `months` (in that order), catching each up on its
    /// ledger first. The parsed indexes stay in memory, about a year of them.
    pub(super) fn with_months<R>(
        &self,
        months: &[String],
        f: impl FnOnce(&[&MonthIndex]) -> R,
    ) -> io::Result<R> {
        let dir = self.dir();
        let mut cache = self.months.lock().unwrap_or_else(|e| e.into_inner());
        let mut read = 0;
        for m in months {
            let idx = cache
                .entry(m.clone())
                .or_insert_with(|| MonthIndex::load(&dir, m));
            if idx.catch_up(&ledger_path(&dir, m), &mut read)? {
                if idx.offset > 0 {
                    idx.save(&dir);
                } else {
                    let _ = std::fs::remove_file(index_path(&dir, m));
                }
            }
        }
        self.ledger_bytes.fetch_add(read, Ordering::Relaxed);
        let out = {
            let list: Vec<&MonthIndex> = months.iter().filter_map(|m| cache.get(m)).collect();
            f(&list)
        };
        // Keep the newest months; the others are read from their files next time.
        while cache.len() > CACHED_MONTHS {
            let oldest = cache.keys().next().cloned().expect("not empty");
            cache.remove(&oldest);
        }
        Ok(out)
    }

    /// Forget the indexes held in memory.
    pub(super) fn forget(&self) {
        self.months
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

/// Fold every ledger again from its first line: delete every index, then fold. Reads only
/// the ledgers.
pub(super) fn rebuild(store: &Store) -> io::Result<()> {
    let dir = store.dir();
    store.forget();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let name = e.file_name();
            if name.to_string_lossy().ends_with(".idx.json") {
                std::fs::remove_file(e.path())?;
            }
        }
    }
    let months = months(&dir)?;
    store.with_months(&months, |_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Paths;
    use crate::usage::ledger::{LedgerSink, UsageSink};
    use low_types::SessionId;
    use std::io::Write;

    pub(crate) fn record(day: &str, seq: u32, session: &str) -> UsageRecord {
        UsageRecord {
            agent: None,
            at_ms: 1_796_116_512_345 + i64::from(seq),
            day: day.into(),
            session: Some(SessionId(session.into())),
            seq,
            turn: Some(1),
            parent: None,
            project: "/work/a".into(),
            provider: "anthropic".into(),
            model: "claude-opus-5-5".into(),
            served: None,
            kind: UsageKind::Turn,
            billing: Billing::Metered,
            usage: Usage {
                input: 100,
                cache_read: 1000,
                cache_write: 10,
                output: 50,
                ..Default::default()
            },
            cost_usd: Some(0.01),
            api_equiv_usd: None,
            price: Some("shipped:2026-11-29:434e229b".into()),
            wall_ms: 1000,
            ttft_ms: Some(100),
            retries: 0,
            requests: 1,
            approx: false,
            partial: false,
            cache_expect: 0,
            cache_miss: None,
        }
    }

    fn home(tag: &str) -> (PathBuf, Paths) {
        let home = crate::tools::testutil::tempdir(tag);
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        (home, paths)
    }

    #[test]
    fn catch_up_reads_only_new_bytes() {
        let (home, paths) = home("rollup-new");
        let dir = paths.usage_dir();
        let sink = LedgerSink::new(dir.clone());
        for i in 1..=10 {
            sink.record(&record("2026-11-29", i, "s1"));
        }
        let ledger = ledger_path(&dir, "2026-11");
        let len = std::fs::metadata(&ledger).unwrap().len();
        let mut idx = MonthIndex::new("2026-11");
        let mut read = 0;
        assert!(idx.catch_up(&ledger, &mut read).unwrap());
        assert_eq!((read, idx.offset, idx.records), (len, len, 10));
        // Fresh: one stat, no byte.
        let mut again = 0;
        assert!(!idx.catch_up(&ledger, &mut again).unwrap());
        assert_eq!(again, 0);
        // Two more lines: only they are read.
        sink.record(&record("2026-11-30", 11, "s1"));
        sink.record(&record("2026-11-30", 12, "s2"));
        let grown = std::fs::metadata(&ledger).unwrap().len();
        let mut more = 0;
        assert!(idx.catch_up(&ledger, &mut more).unwrap());
        assert_eq!(more, grown - len);
        assert_eq!(idx.records, 12);
        assert_eq!(idx.seq["s1"].max_seq, 11);
        assert_eq!(
            idx.days["2026-11-30"].len(),
            2,
            "one bucket per root session"
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_torn_line_waits_and_garbage_is_skipped() {
        let (home, paths) = home("rollup-torn");
        let dir = paths.usage_dir();
        let sink = LedgerSink::new(dir.clone());
        sink.record(&record("2026-11-29", 1, "s1"));
        let ledger = ledger_path(&dir, "2026-11");
        let line = serde_json::to_string(&record("2026-11-29", 2, "s1")).unwrap();
        let (head, tail) = line.split_at(40);
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&ledger)
            .unwrap();
        f.write_all(b"not json\n").unwrap();
        f.write_all(head.as_bytes()).unwrap();
        let mut idx = MonthIndex::new("2026-11");
        let mut read = 0;
        idx.catch_up(&ledger, &mut read).unwrap();
        assert_eq!((idx.records, idx.skipped), (1, 1));
        let at = idx.offset;
        f.write_all(tail.as_bytes()).unwrap();
        f.write_all(b"\n").unwrap();
        idx.catch_up(&ledger, &mut read).unwrap();
        assert_eq!((idx.records, idx.skipped), (2, 1));
        assert!(idx.offset > at);
        // Replaced by a shorter file: folded again from the start.
        drop(f);
        std::fs::write(&ledger, format!("{line}\n")).unwrap();
        idx.catch_up(&ledger, &mut read).unwrap();
        assert_eq!((idx.records, idx.skipped), (1, 0));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_second_read_reads_no_ledger_byte_and_a_rebuild_equals_the_increments() {
        let (home, paths) = home("rollup-store");
        let dir = paths.usage_dir();
        let sink = LedgerSink::new(dir.clone());
        for i in 1..=50 {
            let day = if i % 2 == 0 {
                "2026-10-31"
            } else {
                "2026-11-01"
            };
            sink.record(&record(day, i, &format!("s{}", i % 3)));
        }
        let store = Store::open(&paths);
        let months = months(&dir).unwrap();
        assert_eq!(months, ["2026-10", "2026-11"]);
        let first = store.with_months(&months, |m| {
            m.iter().map(|i| (*i).clone()).collect::<Vec<_>>()
        });
        let read = store.ledger_bytes.load(Ordering::Relaxed);
        assert!(read > 0);
        store.with_months(&months, |_| ()).unwrap();
        assert_eq!(
            store.ledger_bytes.load(Ordering::Relaxed),
            read,
            "warm: no byte"
        );
        // A new store reads the saved indexes, not the ledgers.
        let other = Store::open(&paths);
        let loaded = other.with_months(&months, |m| {
            m.iter().map(|i| (*i).clone()).collect::<Vec<_>>()
        });
        assert_eq!(other.ledger_bytes.load(Ordering::Relaxed), 0);
        assert_eq!(loaded.unwrap(), *first.as_ref().unwrap());
        // Rebuilt from the ledgers: the same.
        rebuild(&other).unwrap();
        let rebuilt = other.with_months(&months, |m| {
            m.iter().map(|i| (*i).clone()).collect::<Vec<_>>()
        });
        assert_eq!(rebuilt.unwrap(), first.unwrap());
        assert!(other.ledger_bytes.load(Ordering::Relaxed) > 0);
        let _ = std::fs::remove_dir_all(&home);
    }
}
