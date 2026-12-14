//! Sessions on disk: one append-only JSONL file per session, flushed per record.
//!
//! `<state>/sessions/<project-key>/<id>.jsonl` holds the log; `<id>/` beside it holds spill
//! files and file snapshots (for rewind). Nothing is ever rewritten: a rewind is a record.

pub mod archive;
pub mod index;
pub mod lock;

use low_types::{
    CallSummary, EpochReason, ItemId, Origin, SessionId, SessionInfo, SessionStats, Todo,
    ToolSummary, TranscriptItem, TurnStats, UsageKind, UsageRecord,
};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Record {
    Session {
        v: u32,
        id: SessionId,
        cwd: String,
        created: String,
        model: String,
        low: String,
        /// The session's profile; left out for the built-in and by older versions. An
        /// earlier version's built-in id (`code`, `general`, `research`) is the built-in.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        /// The session this one was forked from (`sessions.fork`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        forked_from: Option<SessionId>,
        /// The shell its commands run in ([`low_types::ShellKind::name`]: `bash`, `Git
        /// Bash`); left out by older versions. Lane A2a writes it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shell: Option<String>,
    },
    Resume {
        at: String,
        model: String,
        /// The shell its commands run in from now on, as on [`Record::Session`]: a resumed
        /// session that resolves another is told once. Left out by older versions.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shell: Option<String>,
    },
    Item {
        item: TranscriptItem,
    },
    Epoch {
        id: u32,
        reason: EpochReason,
        first: ItemId,
    },
    Turn {
        stats: TurnStats,
    },
    Todos {
        todos: Vec<Todo>,
    },
    Pins {
        pins: Vec<String>,
    },
    Change {
        path: PathBuf,
        pre: Option<String>,
        call_id: String,
        /// The user reverted the file. Readers that predate this field see an ordinary
        /// change, which rewinds the same way.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        revert: bool,
        /// The file's permission bits before the change ([`crate::tools::FileChange::mode`]);
        /// left out when unknown. Older readers skip it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<u32>,
        /// The link's target, when the path was a symbolic link before the change
        /// ([`crate::tools::FileChange::link`]); left out otherwise. Older readers skip it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        link: Option<PathBuf>,
        /// The content before was not kept: its size ([`crate::tools::FileChange::unkept`]);
        /// left out when it was. Older readers skip it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unkept: Option<u64>,
    },
    Checkpoint {
        item: ItemId,
        changes: usize,
    },
    Rewind {
        to: ItemId,
        files: bool,
    },
    /// Files went back to checkpoint `to` while the conversation stayed. Older readers skip
    /// this record.
    RewindFiles {
        to: ItemId,
    },
    Title {
        title: String,
    },
    /// A tool call of the answer `item` finished, summed up as frontends showed it, so a
    /// resumed transcript shows it the same way. Older readers skip this record.
    Tool {
        item: ItemId,
        call: String,
        summary: ToolSummary,
        /// The call's label ([`low_types::Event::ToolStarted::label`]); left out when none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        /// A `task` call: its sub-agent's final node ([`CallSummary::agent`]); left out
        /// for every other call.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<low_types::AgentNode>,
    },
    /// "Always allow" for the rest of the session: the rule the user allowed, as
    /// `bash(cargo test*)` or a bare tool name, so a resumed session (after hibernation or
    /// a restart) still allows it. Older readers skip this record.
    ///
    /// Seam S3: read back into [`LoadedSession::allowed`]; DATA writes it and grants it.
    Allow {
        rule: String,
    },
    /// One model request: what the usage ledger keeps too, so the session is complete on
    /// its own. Older readers skip this record.
    Usage {
        r: UsageRecord,
    },
    /// The seed of the session's prompt-cache key when it is not the session's id: a fork
    /// keeps its parent's ([`crate::fork`]), so a provider that routes by key (OpenAI's
    /// `prompt_cache_key`) reads the parent's cache. Written after the header. Older
    /// readers skip this record.
    CacheKey {
        seed: String,
    },
    /// The user ran a command of their own (`!cargo test`). Its output is not kept: the
    /// record says the session has more than its header ([`LoadedSession::is_empty`]).
    /// Older readers skip this record.
    Shell {
        command: String,
    },
    /// "For this session" on a sandboxed command's new domain (the allowlist,
    /// plan-windows-shell 2.5), so a resumed session allows it again. Older readers skip
    /// this record. Lane K2 writes it.
    AllowDomain {
        domain: String,
    },
}

impl Record {
    /// Whether this record is the user's own part of a conversation: a message they sent
    /// (or a file it mentioned), a turn that ran, a command they ran. A new session is a
    /// draft, kept in memory, until the first of them; then it is written and listed.
    pub fn starts_conversation(&self) -> bool {
        match self {
            Record::Item { item } => matches!(item.origin, Origin::User | Origin::Mention),
            Record::Turn { .. } | Record::Shell { .. } => true,
            _ => false,
        }
    }
}

pub struct SessionLog {
    file: std::fs::File,
    pub path: PathBuf,
}

impl SessionLog {
    pub fn open(path: &Path) -> std::io::Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(Self {
            file,
            path: path.to_path_buf(),
        })
    }

    pub fn write(&mut self, r: &Record) {
        if let Err(e) = self.append(r) {
            tracing::warn!("cannot write session log: {e}");
        }
    }

    /// [`Self::write`], reporting a failure instead of logging it.
    pub fn append(&mut self, r: &Record) -> std::io::Result<()> {
        let mut line = serde_json::to_string(r).map_err(std::io::Error::other)?;
        line.push('\n');
        self.file.write_all(line.as_bytes())?;
        self.file.flush()
    }
}

/// A session rebuilt from its log.
#[derive(Clone, Debug, Default)]
pub struct LoadedSession {
    pub info: Option<SessionInfo>,
    pub model: String,
    pub items: Vec<TranscriptItem>,
    /// Index of the current epoch's first item.
    pub epoch_first: usize,
    pub epoch_id: u32,
    pub todos: Vec<Todo>,
    pub pins: Vec<String>,
    pub changes: Vec<crate::tools::FileChange>,
    pub checkpoints: Vec<(ItemId, usize)>,
    pub stats: SessionStats,
    pub path: PathBuf,
    /// The rules allowed for the rest of the session ([`Record::Allow`]), in order.
    pub allowed: Vec<String>,
    /// The highest request number of its [`Record::Usage`] records: the next one is above.
    pub usage_seq: u32,
    /// The profile its header names; `None` is the built-in, as is an earlier version's
    /// built-in id ([`crate::profiles::canonical`]).
    pub profile: Option<String>,
    /// The session it was forked from, as its header says.
    pub forked_from: Option<SessionId>,
    /// The prompt-cache seed ([`Record::CacheKey`]); `None` is the session's id.
    pub cache_seed: Option<String>,
    /// Commands the user ran ([`Record::Shell`]).
    pub shell_runs: u32,
    /// The shell its commands last ran in ([`Record::Session`] or [`Record::Resume`]);
    /// `None` when no record says.
    pub shell: Option<String>,
    /// The domains the allowlist allowed for the rest of the session
    /// ([`Record::AllowDomain`]), in order.
    pub allowed_domains: Vec<String>,
    /// It has a record beyond its header, a model switch and an epoch's start.
    pub content: bool,
}

impl LoadedSession {
    /// No conversation: no message from the user, no turn, no command they ran. Lists
    /// leave such a session out (a session opened and left before 0.x's drafts).
    pub fn is_empty(&self) -> bool {
        self.shell_runs == 0
            && self.stats.turns == 0
            && !self
                .items
                .iter()
                .any(|i| matches!(i.origin, Origin::User | Origin::Mention))
    }

    pub fn title(&self) -> String {
        self.info
            .as_ref()
            .and_then(|i| i.title.clone())
            .or_else(|| {
                self.items
                    .iter()
                    .find(|i| i.origin == Origin::User)
                    .map(|i| {
                        i.message
                            .content
                            .iter()
                            .find_map(|b| match b {
                                low_types::ContentBlock::Text { text } => Some(
                                    text.lines().next().unwrap_or("").chars().take(60).collect(),
                                ),
                                _ => None,
                            })
                            .unwrap_or_default()
                    })
            })
            .unwrap_or_else(|| "(untitled)".into())
    }
}

/// Read a log, tolerating a truncated last line (crash mid-write).
pub fn load(path: &Path) -> std::io::Result<LoadedSession> {
    let f = std::fs::File::open(path)?;
    let mut s = LoadedSession {
        path: path.to_path_buf(),
        ..Default::default()
    };
    for line in std::io::BufReader::new(f).lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let Ok(rec) = serde_json::from_str::<Record>(&line) else {
            continue;
        };
        if !matches!(
            rec,
            Record::Session { .. }
                | Record::Resume { .. }
                | Record::Epoch { .. }
                | Record::CacheKey { .. }
        ) {
            s.content = true;
        }
        match rec {
            Record::Session {
                id,
                cwd,
                created,
                model,
                profile,
                forked_from,
                shell,
                ..
            } => {
                s.profile = profile;
                s.forked_from = forked_from;
                s.shell = shell;
                s.info = Some(SessionInfo {
                    id,
                    cwd,
                    title: None,
                    created,
                });
                s.model = model;
            }
            Record::Resume { model, shell, .. } => {
                s.model = model;
                if shell.is_some() {
                    s.shell = shell;
                }
            }
            Record::Item { item } => s.items.push(item),
            Record::Epoch { id, first, .. } => {
                s.epoch_id = id;
                s.epoch_first = s
                    .items
                    .iter()
                    .position(|i| i.id == first)
                    .unwrap_or(s.items.len());
            }
            Record::Turn { stats } => s.stats.absorb(&stats),
            Record::Todos { todos } => s.todos = todos,
            Record::Pins { pins } => s.pins = pins,
            Record::Change {
                path,
                pre,
                call_id,
                revert,
                mode,
                link,
                unkept,
            } => s.changes.push(crate::tools::FileChange {
                path,
                pre,
                call_id,
                revert,
                mode,
                link,
                unkept,
            }),
            Record::Checkpoint { item, changes } => s.checkpoints.push((item, changes)),
            Record::Rewind { to, files } => {
                if let Some(pos) = s.items.iter().position(|i| i.id == to) {
                    s.items.truncate(pos);
                    s.epoch_first = s.epoch_first.min(s.items.len());
                }
                if let Some(cp) = s.checkpoints.iter().position(|c| c.0 == to) {
                    if files {
                        s.changes.truncate(s.checkpoints[cp].1);
                    }
                    s.checkpoints.truncate(cp);
                }
            }
            Record::RewindFiles { to } => {
                if let Some(cp) = s.checkpoints.iter().position(|c| c.0 == to) {
                    let keep = s.checkpoints[cp].1;
                    s.changes.truncate(keep);
                    for c in &mut s.checkpoints {
                        c.1 = c.1.min(keep);
                    }
                }
            }
            Record::Title { title } => {
                if let Some(i) = s.info.as_mut() {
                    i.title = Some(title);
                }
            }
            Record::Tool {
                item,
                call,
                summary,
                label,
                agent,
            } => {
                if let Some(it) = s.items.iter_mut().rev().find(|i| i.id == item) {
                    it.shown.tools.push(CallSummary {
                        call,
                        summary,
                        label,
                        agent,
                    });
                }
            }
            Record::Allow { rule } => {
                if !s.allowed.contains(&rule) {
                    s.allowed.push(rule);
                }
            }
            Record::CacheKey { seed } => s.cache_seed = Some(seed),
            Record::Shell { .. } => s.shell_runs += 1,
            Record::AllowDomain { domain } => {
                if !s.allowed_domains.contains(&domain) {
                    s.allowed_domains.push(domain);
                }
            }
            Record::Usage { r } => {
                s.usage_seq = s.usage_seq.max(r.seq);
                // A `/compact` outside a turn is in no `Record::Turn`.
                if r.turn.is_none() && r.kind == UsageKind::Compaction {
                    s.stats.absorb_request(&r);
                }
            }
        }
    }
    Ok(s)
}

#[derive(Clone, Debug)]
pub struct SessionSummary {
    pub id: String,
    pub path: PathBuf,
    pub modified: std::time::SystemTime,
    pub title: String,
    pub turns: u32,
}

/// Sessions for a project directory, newest first, without those with nothing said in them
/// ([`LoadedSession::is_empty`]).
pub fn list(project_dir: &Path) -> Vec<SessionSummary> {
    let Ok(rd) = std::fs::read_dir(project_dir) else {
        return Vec::new();
    };
    let mut out: Vec<SessionSummary> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .filter_map(|e| {
            let path = e.path();
            let modified = e.metadata().ok()?.modified().ok()?;
            let loaded = load(&path).ok().filter(|l| !l.is_empty())?;
            Some(SessionSummary {
                id: path.file_stem()?.to_string_lossy().into_owned(),
                title: loaded.title(),
                turns: loaded
                    .items
                    .iter()
                    .filter(|i| i.origin == Origin::User)
                    .count() as u32,
                path,
                modified,
            })
        })
        .collect();
    out.sort_by_key(|s| std::cmp::Reverse(s.modified));
    out
}

/// Markdown transcript for sharing.
pub fn export_markdown(s: &LoadedSession) -> String {
    let mut md = format!("# {}\n\n", s.title());
    if let Some(i) = &s.info {
        md.push_str(&format!(
            "_Session {} · {} · {} · model {}_\n\n",
            i.id, i.created, i.cwd, s.model
        ));
    }
    for it in &s.items {
        match it.origin {
            Origin::User | Origin::Mention => {
                let text = it.message.content.iter().find_map(|b| match b {
                    low_types::ContentBlock::Text { text } => Some(text.clone()),
                    _ => None,
                });
                if let Some(t) = text {
                    md.push_str(&format!("## You\n\n{}\n\n", t.trim()));
                }
                // Each file attached to the message, under it (plan-attachments 4.4).
                for b in &it.message.content {
                    if let low_types::ContentBlock::File(f) = b {
                        md.push_str(&format!("Attached: {}\n\n", crate::attach::described(f)));
                    }
                }
            }
            Origin::Assistant => {
                let t = it.message.text();
                let tools: Vec<String> = it
                    .message
                    .tool_uses()
                    .map(|(_, n, input)| format!("`{n}` {}", input))
                    .collect();
                if !t.trim().is_empty() {
                    md.push_str(&format!("## LOW\n\n{}\n\n", t.trim()));
                }
                for tool in tools {
                    md.push_str(&format!("> tool: {tool}\n\n"));
                }
            }
            Origin::Summary => md.push_str("---\n_Earlier conversation compacted._\n\n"),
            _ => {}
        }
    }
    md
}

/// `low sessions export --files <dir>`: copy each file attached to `s` that the store
/// still has into `dir`, as `<turn>-<n>-<name>` (`6-1-report.pdf`). Returns what was
/// written, and the names of the files the store no longer has.
pub fn export_files(
    s: &LoadedSession,
    store: &crate::attach::Store,
    dir: &Path,
) -> std::io::Result<(Vec<std::path::PathBuf>, Vec<String>)> {
    std::fs::create_dir_all(dir)?;
    let (mut written, mut gone) = (Vec::new(), Vec::new());
    let mut seen = std::collections::HashSet::new();
    for it in s.items.iter().filter(|i| i.origin == Origin::User) {
        for b in &it.message.content {
            let low_types::ContentBlock::File(f) = b else {
                continue;
            };
            if !seen.insert((it.turn, f.n)) {
                continue;
            }
            match store.bytes(&f.blob) {
                Ok(bytes) => {
                    let name = format!(
                        "{}-{}-{}",
                        it.turn,
                        f.n,
                        low_view::attach::clean_name(&f.name)
                    );
                    let path = dir.join(name);
                    std::fs::write(&path, &bytes[..])?;
                    written.push(path);
                }
                Err(_) => gone.push(f.name.clone()),
            }
        }
    }
    Ok((written, gone))
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::{Message, TokenCount};

    fn item(id: u64, origin: Origin, text: &str) -> TranscriptItem {
        let m = if origin == Origin::Assistant {
            Message::assistant_text(text)
        } else {
            Message::user_text(text)
        };
        TranscriptItem {
            id: ItemId(id),
            epoch: 0,
            turn: id as u32,
            origin,
            message: m,
            tokens: TokenCount::default(),
            shown: Default::default(),
        }
    }

    fn usage(seq: u32, turn: Option<u32>, kind: UsageKind, cost: Option<f64>) -> UsageRecord {
        UsageRecord {
            agent: None,
            at_ms: 1,
            day: "2026-11-29".into(),
            session: Some(SessionId("s2".into())),
            seq,
            turn,
            parent: None,
            project: "/p".into(),
            provider: "anthropic".into(),
            model: "claude-opus-5-5".into(),
            served: None,
            kind,
            billing: low_types::Billing::Metered,
            usage: low_types::Usage {
                input: 100,
                output: 10,
                ..Default::default()
            },
            cost_usd: cost,
            api_equiv_usd: None,
            price: None,
            wall_ms: 3,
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
    fn usage_records_restore_the_sequence_and_count_a_compact_outside_turns() {
        let dir = std::env::temp_dir().join(format!("low-sess-usage-{}", std::process::id()));
        let path = dir.join("s2.jsonl");
        let _ = std::fs::remove_file(&path);
        let mut log = SessionLog::open(&path).unwrap();
        // In a turn: counted by the turn's record, not again here.
        log.write(&Record::Usage {
            r: usage(1, Some(1), UsageKind::Turn, Some(0.5)),
        });
        log.write(&Record::Usage {
            r: usage(2, Some(1), UsageKind::Compaction, Some(0.5)),
        });
        log.write(&Record::Turn {
            stats: TurnStats {
                requests: 2,
                cost_usd: Some(1.0),
                ..Default::default()
            },
        });
        // `/compact` between turns, once with and once without a price.
        log.write(&Record::Usage {
            r: usage(3, None, UsageKind::Compaction, Some(0.25)),
        });
        log.write(&Record::Usage {
            r: usage(4, None, UsageKind::Compaction, None),
        });
        // A pre-warm counts in no total.
        log.write(&Record::Usage {
            r: usage(5, None, UsageKind::Prewarm, None),
        });
        drop(log);
        let s = load(&path).unwrap();
        assert_eq!(s.usage_seq, 5);
        assert_eq!((s.stats.turns, s.stats.requests), (1, 4));
        assert_eq!(s.stats.usage.input, 200);
        assert_eq!(s.stats.unpriced, 1);
        assert!((s.stats.cost_usd - 1.25).abs() < 1e-12);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_record_starts_with_its_tag() {
        // The import's cheap scan reads only lines that start `{"t":"usage"` and the like.
        let line = serde_json::to_string(&Record::Usage {
            r: usage(1, None, UsageKind::Turn, None),
        })
        .unwrap();
        assert!(line.starts_with(r#"{"t":"usage","r":{"#), "{line}");
        let line = serde_json::to_string(&Record::Turn {
            stats: TurnStats::default(),
        })
        .unwrap();
        assert!(line.starts_with(r#"{"t":"turn""#), "{line}");
    }

    #[test]
    fn round_trip_rewind_and_truncated_tail() {
        let dir = std::env::temp_dir().join(format!("low-sess-{}", std::process::id()));
        let path = dir.join("s1.jsonl");
        let _ = std::fs::remove_file(&path);
        let mut log = SessionLog::open(&path).unwrap();
        log.write(&Record::Session {
            shell: None,
            forked_from: None,
            profile: None,
            v: 1,
            id: SessionId("s1".into()),
            cwd: "/p".into(),
            created: "now".into(),
            model: "local/m".into(),
            low: "0.1.0".into(),
        });
        log.write(&Record::Item {
            item: item(1, Origin::User, "first question"),
        });
        log.write(&Record::Checkpoint {
            item: ItemId(1),
            changes: 0,
        });
        log.write(&Record::Item {
            item: item(2, Origin::Assistant, "answer one"),
        });
        log.write(&Record::Item {
            item: item(3, Origin::User, "second question"),
        });
        log.write(&Record::Checkpoint {
            item: ItemId(3),
            changes: 0,
        });
        log.write(&Record::Change {
            link: None,
            unkept: None,
            path: "/p/a.rs".into(),
            pre: Some("abc".into()),
            call_id: "c1".into(),
            revert: false,
            mode: None,
        });
        log.write(&Record::Item {
            item: item(4, Origin::Assistant, "answer two"),
        });
        log.write(&Record::Rewind {
            to: ItemId(3),
            files: true,
        });
        log.write(&Record::Pins {
            pins: vec!["keep it short".into()],
        });
        for rule in ["bash(cargo test*)", "bash(cargo test*)", "edit"] {
            log.write(&Record::Allow { rule: rule.into() });
        }
        drop(log);
        // Simulate a crash in the middle of a write.
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        f.write_all(b"{\"t\":\"item\",\"item\":{\"id\":5,").unwrap();

        let s = load(&path).unwrap();
        assert_eq!(s.items.len(), 2);
        assert_eq!(s.title(), "first question");
        assert!(s.changes.is_empty());
        assert_eq!(s.checkpoints.len(), 1);
        assert_eq!(s.pins, vec!["keep it short".to_string()]);
        assert_eq!(s.allowed, ["bash(cargo test*)", "edit"]);
        let md = export_markdown(&s);
        assert!(md.contains("## You\n\nfirst question"));
        assert!(md.contains("## LOW\n\nanswer one"));
        let listed = list(&dir);
        assert!(listed.iter().any(|x| x.id == "s1" && x.turns == 1));
    }

    #[test]
    fn a_files_only_rewind_keeps_the_conversation() {
        let dir = std::env::temp_dir().join(format!("low-sess-files-{}", std::process::id()));
        let path = dir.join("s2.jsonl");
        let _ = std::fs::remove_file(&path);
        let mut log = SessionLog::open(&path).unwrap();
        let change = |p: &str| Record::Change {
            link: None,
            unkept: None,
            path: p.into(),
            pre: None,
            call_id: "c".into(),
            revert: false,
            mode: None,
        };
        log.write(&Record::Item {
            item: item(1, Origin::User, "first"),
        });
        log.write(&Record::Checkpoint {
            item: ItemId(1),
            changes: 0,
        });
        log.write(&change("/p/a"));
        log.write(&Record::Item {
            item: item(2, Origin::User, "second"),
        });
        log.write(&Record::Checkpoint {
            item: ItemId(2),
            changes: 1,
        });
        log.write(&change("/p/b"));
        log.write(&Record::RewindFiles { to: ItemId(2) });
        drop(log);
        let s = load(&path).unwrap();
        assert_eq!(s.items.len(), 2);
        assert_eq!(s.changes.len(), 1);
        assert_eq!(s.checkpoints, vec![(ItemId(1), 0), (ItemId(2), 1)]);

        let mut log = SessionLog::open(&path).unwrap();
        log.write(&Record::RewindFiles { to: ItemId(1) });
        drop(log);
        let s = load(&path).unwrap();
        assert_eq!(s.items.len(), 2);
        assert!(s.changes.is_empty());
        // The later checkpoint's files are gone too, so it now ends where the rewind did.
        assert_eq!(s.checkpoints, vec![(ItemId(1), 0), (ItemId(2), 0)]);
    }

    #[test]
    fn change_records_are_unchanged_on_disk_unless_they_are_reverts() {
        let old = r#"{"t":"change","path":"/p/a.rs","pre":"abc","call_id":"c1"}"#;
        let rec: Record = serde_json::from_str(old).unwrap();
        assert_eq!(
            rec,
            Record::Change {
                link: None,
                unkept: None,
                path: "/p/a.rs".into(),
                pre: Some("abc".into()),
                call_id: "c1".into(),
                revert: false,
                mode: None,
            }
        );
        assert_eq!(serde_json::to_string(&rec).unwrap(), old);
        let revert = Record::Change {
            link: None,
            unkept: None,
            path: "/p/a.rs".into(),
            pre: Some("def".into()),
            call_id: "revert".into(),
            revert: true,
            mode: None,
        };
        let s = serde_json::to_string(&revert).unwrap();
        assert!(s.ends_with(r#","revert":true}"#), "{s}");
        assert_eq!(serde_json::from_str::<Record>(&s).unwrap(), revert);
        // A known mode is written; an old record has none.
        let moded = Record::Change {
            link: None,
            unkept: None,
            path: "/p/run.sh".into(),
            pre: Some("abc".into()),
            call_id: "c2".into(),
            revert: false,
            mode: Some(0o755),
        };
        let s = serde_json::to_string(&moded).unwrap();
        assert!(s.ends_with(r#","mode":493}"#), "{s}");
        assert_eq!(serde_json::from_str::<Record>(&s).unwrap(), moded);
    }

    #[test]
    fn tool_summaries_join_the_answer_that_made_the_call() {
        let dir = std::env::temp_dir().join(format!("low-sess-tools-{}", std::process::id()));
        let path = dir.join("s3.jsonl");
        let _ = std::fs::remove_file(&path);
        let summary = |title: &str, tokens| ToolSummary {
            ok: true,
            title: title.into(),
            detail: Some("7 lines".into()),
            tokens,
            elapsed_ms: 12,
            spilled: None,
            ..Default::default()
        };
        let tool = |item, title: &str, tokens| Record::Tool {
            item: ItemId(item),
            call: "call_0".into(),
            summary: summary(title, tokens),
            label: None,
            agent: None,
        };
        let s = serde_json::to_string(&tool(2, "read a.rs", 40)).unwrap();
        assert_eq!(
            s,
            r#"{"t":"tool","item":2,"call":"call_0","summary":{"ok":true,"title":"read a.rs","detail":"7 lines","tokens":40,"elapsed_ms":12}}"#
        );
        let mut log = SessionLog::open(&path).unwrap();
        for (id, origin) in [(1, Origin::User), (2, Origin::Assistant)] {
            log.write(&Record::Item {
                item: item(id, origin, "x"),
            });
        }
        log.write(&tool(2, "read a.rs", 40));
        log.write(&Record::Item {
            item: item(3, Origin::User, "again"),
        });
        log.write(&Record::Checkpoint {
            item: ItemId(3),
            changes: 0,
        });
        log.write(&Record::Item {
            item: item(4, Origin::Assistant, "y"),
        });
        // The same call id in a later answer (servers without ids number calls per answer).
        log.write(&tool(4, "read b.rs", 50));
        drop(log);
        // A record from a newer version: skipped, as older readers skip `tool`.
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        f.write_all(b"{\"t\":\"from_the_future\",\"x\":1}\n")
            .unwrap();
        drop(f);

        let s = load(&path).unwrap();
        assert_eq!(s.items.len(), 4);
        let titles = |i: usize| -> Vec<String> {
            s.items[i]
                .shown
                .tools
                .iter()
                .map(|t| format!("{} {}", t.call, t.summary.title))
                .collect()
        };
        assert_eq!(titles(1), ["call_0 read a.rs"]);
        assert_eq!(titles(3), ["call_0 read b.rs"]);
        assert!(s.items[0].shown.is_empty() && s.items[2].shown.is_empty());

        // A rewind takes an answer's summaries with it.
        let mut log = SessionLog::open(&path).unwrap();
        log.write(&Record::Rewind {
            to: ItemId(3),
            files: false,
        });
        drop(log);
        let s = load(&path).unwrap();
        assert_eq!(s.items.len(), 2);
        assert_eq!(s.items[1].shown.tools[0].summary, summary("read a.rs", 40));

        // A `task` call keeps its sub-agent's final node, and a resume has it.
        let node = low_types::AgentNode {
            status: low_types::AgentStatus::Done,
            steps: 12,
            ..low_types::AgentNode::queued("call_1", 1, "Find the parser")
        };
        let mut log = SessionLog::open(&path).unwrap();
        log.write(&Record::Tool {
            item: ItemId(2),
            call: "call_1".into(),
            summary: summary("task Find the parser", 90),
            label: None,
            agent: Some(node.clone()),
        });
        drop(log);
        let s = load(&path).unwrap();
        assert_eq!(s.items[1].shown.tools[1].agent.as_ref(), Some(&node));
        assert_eq!(s.items[1].shown.tools[0].agent, None);
    }

    #[test]
    fn messages_keep_how_they_are_shown_and_older_items_load_without_it() {
        // An item as older versions wrote it: no `shown`.
        let old = r#"{"t":"item","item":{"id":3,"epoch":0,"turn":1,"origin":"user","message":{"role":"user","content":[{"type":"text","text":"Fix @a.rs\n\n<file path=\"a.rs\">\n     1\tfn a() {}\n</file>"}]},"tokens":{"n":20,"exact":false}}}"#;
        let Record::Item { item: loaded } = serde_json::from_str::<Record>(old).unwrap() else {
            panic!("not an item")
        };
        assert!(loaded.shown.is_empty());
        assert_eq!(
            serde_json::to_string(&Record::Item { item: loaded }).unwrap(),
            old
        );

        let mut mentioned = item(4, Origin::User, "Fix @a.rs\n\n<file path=\"a.rs\">…</file>");
        mentioned.shown = low_types::Shown {
            text: Some("Fix @a.rs".into()),
            attachments: vec![low_types::Attachment {
                path: "a.rs".into(),
                range: Some([1, 1]),
                lines: 1,
            }],
            ..Default::default()
        };
        let rec = Record::Item { item: mentioned };
        let s = serde_json::to_string(&rec).unwrap();
        assert!(
            s.ends_with(r#""shown":{"text":"Fix @a.rs","attachments":[{"path":"a.rs","range":[1,1],"lines":1}]}}}"#),
            "{s}"
        );
        assert_eq!(serde_json::from_str::<Record>(&s).unwrap(), rec);
    }

    /// The fields and the record plan-windows-shell adds are left out when unset, so a log
    /// reads and writes as before; a log that has them loads them.
    #[test]
    fn the_shell_the_links_and_the_allowed_domains_are_kept_and_left_out_when_unset() {
        let old = r#"{"t":"change","path":"/p/a.rs","pre":null,"call_id":"c1"}"#;
        let rec: Record = serde_json::from_str(old).unwrap();
        assert_eq!(serde_json::to_string(&rec).unwrap(), old);
        let old = r#"{"t":"resume","at":"now","model":"m"}"#;
        let rec: Record = serde_json::from_str(old).unwrap();
        assert_eq!(serde_json::to_string(&rec).unwrap(), old);

        let dir = std::env::temp_dir().join(format!("low-sess-shell-{}", fastrand::u32(..)));
        let path = dir.join("s.jsonl");
        let mut log = SessionLog::open(&path).unwrap();
        log.write(&Record::Session {
            v: 1,
            id: SessionId("s".into()),
            cwd: "/p".into(),
            created: "now".into(),
            model: "m".into(),
            low: "0".into(),
            profile: None,
            forked_from: None,
            shell: Some("bash".into()),
        });
        log.write(&Record::Change {
            path: "/p/link".into(),
            pre: None,
            call_id: "c1".into(),
            revert: false,
            mode: None,
            link: Some("/p/target".into()),
            unkept: Some(14_000_000),
        });
        log.write(&Record::AllowDomain {
            domain: "registry.npmjs.org".into(),
        });
        log.write(&Record::AllowDomain {
            domain: "registry.npmjs.org".into(),
        });
        log.write(&Record::Resume {
            at: "later".into(),
            model: "m".into(),
            shell: Some("Git Bash".into()),
        });
        let s = load(&path).unwrap();
        assert_eq!(s.shell.as_deref(), Some("Git Bash"));
        assert_eq!(s.allowed_domains, ["registry.npmjs.org"]);
        assert_eq!(s.changes[0].link.as_deref(), Some(Path::new("/p/target")));
        assert_eq!(s.changes[0].unkept, Some(14_000_000));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
