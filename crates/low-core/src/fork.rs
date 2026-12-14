//! Forking a saved session (plan-frontier 3.3, F5-02): copy its log up to an item into a
//! new session with the same model and bytes, so the fork's first request reads the
//! parent's cache; `forked_from` and the profile go in the new log's header.
//!
//! # What is copied
//!
//! The parent's records, as written, up to the item `at` (the last item the fork keeps)
//! and what belongs to it: the tool results that answer its calls, its tool summaries,
//! checkpoints and file changes, the title, todos and pins. A rewind or a compaction
//! after the cut is not copied. Everything when `at` is `None`.
//!
//! Left out: the parent's usage and turn records (the fork's costs start at zero, and the
//! usage history never counts a request twice) and "allow for this session" answers (a
//! new session asks again). The session folder's file snapshots and spilled outputs are
//! copied, so a rewind and a handle's full output work in the fork too.
//!
//! The fork keeps the parent's prompt-cache seed ([`Record::CacheKey`]), so a provider
//! that routes by key reads the same cache.

use crate::config::Paths;
use crate::session::{self, Record};
use low_types::{ItemId, Origin, ProjectId, SessionId, SessionMeta};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

/// Fork session `id` of `project` after item `at` (all of it when `None`): the new
/// session's listing. `NotFound` when the project or the session is unknown,
/// `InvalidInput` when `at` is not in the session's conversation.
pub fn fork(
    paths: &Paths,
    project: &ProjectId,
    id: &SessionId,
    at: Option<ItemId>,
) -> io::Result<SessionMeta> {
    check_id(id)?;
    let projects = crate::project::Projects::load(paths);
    let p = projects
        .get(project)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "unknown project"))?;
    let log = paths
        .sessions_dir()
        .join(crate::engine::project_key(&p.path))
        .join(format!("{}.jsonl", id.0));
    if !log.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("no saved session {id}"),
        ));
    }
    fork_log(&log, at)
}

/// [`fork`] for the log at `log` (`low sessions fork`): the fork is written beside it.
pub fn fork_log(log: &Path, at: Option<ItemId>) -> io::Result<SessionMeta> {
    let parent = session::load(log)?;
    let info = parent.info.as_ref().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} has no session header", log.display()),
        )
    })?;
    if let Some(at) = at
        && !parent.items.iter().any(|i| i.id == at)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("item {} is not in session {}", at.0, info.id),
        ));
    }
    let records = read_records(log)?;
    let kept = cut(&records, at);
    let header_model = records
        .iter()
        .find_map(|(r, _)| match r {
            Record::Session { model, .. } => Some(model.clone()),
            _ => None,
        })
        .unwrap_or_else(|| parent.model.clone());

    let dir = log.parent().unwrap_or(Path::new("."));
    let (new_id, path) = fresh_id(dir);
    let header = Record::Session {
        shell: None,
        v: 1,
        id: new_id.clone(),
        cwd: info.cwd.clone(),
        created: jiff::ZonedDateTime::now()
            .strftime("%Y-%m-%d %H:%M")
            .to_string(),
        model: header_model,
        low: env!("CARGO_PKG_VERSION").to_string(),
        profile: parent.profile.clone(),
        forked_from: Some(info.id.clone()),
    };
    let seed = parent
        .cache_seed
        .clone()
        .unwrap_or_else(|| info.id.0.clone());
    let mut text = String::new();
    for r in [header, Record::CacheKey { seed }] {
        text.push_str(&serde_json::to_string(&r).map_err(io::Error::other)?);
        text.push('\n');
    }
    for (_, line) in kept {
        text.push_str(line);
        text.push('\n');
    }
    let result = write_fork(&path, &text)
        .and_then(|()| copy_folder(&dir.join(&info.id.0), &dir.join(&new_id.0)))
        .and_then(|()| listing(&path, at));
    if result.is_err() {
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir_all(dir.join(&new_id.0));
    }
    result
}

/// A session id names a file: letters, digits, `-` and `_` only.
fn check_id(id: &SessionId) -> io::Result<()> {
    let ok = !id.0.is_empty()
        && id
            .0
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("`{}` is not a session id", id.0),
        ))
    }
}

/// Every record of the log that parses, with its line as written. A truncated last line
/// and records from a newer version are left out, as [`session::load`] skips them.
fn read_records(log: &Path) -> io::Result<Vec<(Record, String)>> {
    let f = std::fs::File::open(log)?;
    let mut out = Vec::new();
    for line in io::BufReader::new(f).lines() {
        let line = line?;
        if let Ok(r) = serde_json::from_str::<Record>(&line) {
            out.push((r, line));
        }
    }
    Ok(out)
}

/// Records that belong to the parent alone: its header, what it spent (the fork's costs
/// start at zero) and what the user allowed for it.
fn copied(r: &Record) -> bool {
    !matches!(
        r,
        Record::Session { .. }
            | Record::CacheKey { .. }
            | Record::Usage { .. }
            | Record::Turn { .. }
            | Record::Allow { .. }
    )
}

/// The records the fork keeps, in order: all of them up to the last time item `at` was
/// written, then what belongs to it, up to the next message (the results of its tool
/// calls are kept with it), rewind or compaction.
fn cut(records: &[(Record, String)], at: Option<ItemId>) -> Vec<&(Record, String)> {
    let Some(at) = at else {
        return records.iter().filter(|(r, _)| copied(r)).collect();
    };
    let Some(pos) = records
        .iter()
        .rposition(|(r, _)| matches!(r, Record::Item { item } if item.id == at))
    else {
        return Vec::new();
    };
    let mut items: Vec<ItemId> = records[..=pos]
        .iter()
        .filter_map(|(r, _)| match r {
            Record::Item { item } => Some(item.id),
            _ => None,
        })
        .collect();
    let mut want_results = match &records[pos].0 {
        Record::Item { item } => {
            item.origin == Origin::Assistant && item.message.tool_uses().next().is_some()
        }
        _ => false,
    };
    let mut end = pos + 1;
    while let Some((r, _)) = records.get(end) {
        match r {
            Record::Item { item } if want_results && item.origin == Origin::ToolResults => {
                want_results = false;
                items.push(item.id);
            }
            Record::Item { .. } | Record::Rewind { .. } | Record::RewindFiles { .. } => break,
            Record::Epoch { first, .. } if !items.contains(first) => break,
            _ => {}
        }
        end += 1;
    }
    records[..end].iter().filter(|(r, _)| copied(r)).collect()
}

/// A new session id with no log in `dir` yet, and that log's path.
fn fresh_id(dir: &Path) -> (SessionId, PathBuf) {
    loop {
        let id = crate::engine::new_session_id();
        let path = dir.join(format!("{}.jsonl", id.0));
        if !path.exists() && !dir.join(&id.0).exists() {
            return (id, path);
        }
    }
}

/// Write the log whole, readable by its owner only, under a name the listing skips until
/// it is complete.
fn write_fork(path: &Path, text: &str) -> io::Result<()> {
    let tmp = path.with_extension("jsonl.part");
    {
        let mut f = std::fs::File::create(&tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

/// Copy the parent's file snapshots and spilled outputs (not its sub-agents' logs).
fn copy_folder(from: &Path, to: &Path) -> io::Result<()> {
    for sub in ["snapshots", "spill"] {
        let src = from.join(sub);
        if src.is_dir() {
            copy_tree(&src, &to.join(sub))?;
        }
    }
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let ty = e.file_type()?;
        let dest = to.join(e.file_name());
        if ty.is_dir() {
            copy_tree(&e.path(), &dest)?;
        } else if ty.is_file() {
            std::fs::copy(e.path(), &dest)?;
        }
    }
    Ok(())
}

/// The fork as the sidebar lists it, read back from its log.
fn listing(path: &Path, at: Option<ItemId>) -> io::Result<SessionMeta> {
    let s = session::load(path)?;
    if let Some(at) = at
        && !s.items.iter().any(|i| i.id == at)
    {
        return Err(io::Error::other(format!(
            "the fork lost item {}; nothing was kept",
            at.0
        )));
    }
    let info = s
        .info
        .as_ref()
        .ok_or_else(|| io::Error::other("the fork has no header"))?;
    let updated = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64);
    Ok(SessionMeta {
        id: info.id.clone(),
        title: s.title(),
        model: s.model.clone(),
        turns: s.items.iter().filter(|i| i.origin == Origin::User).count() as u32,
        updated,
        cost_usd: s.stats.cost_usd,
        profile: s.profile.clone(),
        forked_from: s.forked_from.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::SessionLog;
    use low_types::{ContentBlock, Message, ResultPart, TokenCount, TranscriptItem};

    fn item(id: u64, turn: u32, origin: Origin, message: Message) -> TranscriptItem {
        TranscriptItem {
            id: ItemId(id),
            epoch: 0,
            turn,
            origin,
            message,
            tokens: TokenCount::default(),
            shown: Default::default(),
        }
    }

    fn call(id: u64, turn: u32) -> TranscriptItem {
        item(
            id,
            turn,
            Origin::Assistant,
            Message {
                role: low_types::Role::Assistant,
                content: vec![ContentBlock::ToolUse {
                    id: format!("c{id}"),
                    name: "read".into(),
                    input: serde_json::json!({"path": "a.txt"}),
                    raw: None,
                }],
                control: None,
            },
        )
    }

    fn results(id: u64, turn: u32, call: u64) -> TranscriptItem {
        item(
            id,
            turn,
            Origin::ToolResults,
            Message {
                role: low_types::Role::User,
                content: vec![ContentBlock::ToolResult {
                    tool_use_id: format!("c{call}"),
                    content: vec![ResultPart::Text {
                        text: "alpha".into(),
                    }],
                    is_error: false,
                }],
                control: None,
            },
        )
    }

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "low-fork-{tag}-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Turn 1 reads a file and answers; turn 2 is rewound and asked again.
    fn parent(dir: &Path) -> PathBuf {
        let path = dir.join("p1.jsonl");
        let mut log = SessionLog::open(&path).unwrap();
        let w = |log: &mut SessionLog, r: Record| log.write(&r);
        w(
            &mut log,
            Record::Session {
                shell: None,
                v: 1,
                id: SessionId("p1".into()),
                cwd: "/p".into(),
                created: "2026-11-30 10:00".into(),
                model: "anthropic/claude-opus-5-5".into(),
                low: "0.1.0".into(),
                profile: Some("writer".into()),
                forked_from: None,
            },
        );
        w(
            &mut log,
            Record::Item {
                item: item(1, 1, Origin::User, Message::user_text("read a")),
            },
        );
        w(
            &mut log,
            Record::Checkpoint {
                item: ItemId(1),
                changes: 0,
            },
        );
        w(&mut log, Record::Item { item: call(2, 1) });
        w(
            &mut log,
            Record::Allow {
                rule: "read".into(),
            },
        );
        w(
            &mut log,
            Record::Item {
                item: results(3, 1, 2),
            },
        );
        w(
            &mut log,
            Record::Item {
                item: item(4, 1, Origin::Assistant, Message::assistant_text("done one")),
            },
        );
        w(
            &mut log,
            Record::Turn {
                stats: Default::default(),
            },
        );
        w(
            &mut log,
            Record::Title {
                title: "Reading a".into(),
            },
        );
        w(
            &mut log,
            Record::Item {
                item: item(5, 2, Origin::User, Message::user_text("second")),
            },
        );
        w(
            &mut log,
            Record::Rewind {
                to: ItemId(5),
                files: false,
            },
        );
        w(
            &mut log,
            Record::Item {
                item: item(5, 2, Origin::User, Message::user_text("second, again")),
            },
        );
        drop(log);
        path
    }

    fn texts(s: &session::LoadedSession) -> Vec<String> {
        s.items
            .iter()
            .map(|i| match i.message.content.first() {
                Some(ContentBlock::Text { text }) => text.clone(),
                Some(ContentBlock::ToolUse { name, .. }) => format!("call {name}"),
                Some(ContentBlock::ToolResult { .. }) => "result".into(),
                _ => String::new(),
            })
            .collect()
    }

    #[test]
    fn a_fork_keeps_the_conversation_up_to_an_item_and_names_its_parent() {
        let dir = tmp("cut");
        let log = parent(&dir);
        std::fs::create_dir_all(dir.join("p1/snapshots")).unwrap();
        std::fs::write(dir.join("p1/snapshots/abc"), "before").unwrap();

        let meta = fork_log(&log, Some(ItemId(4))).unwrap();
        assert_ne!(meta.id.0, "p1");
        assert_eq!(meta.forked_from, Some(SessionId("p1".into())));
        assert_eq!(meta.profile.as_deref(), Some("writer"));
        assert_eq!(meta.model, "anthropic/claude-opus-5-5");
        assert_eq!((meta.turns, meta.cost_usd), (1, 0.0));
        assert_eq!(meta.title, "Reading a");
        let fork = session::load(&dir.join(format!("{}.jsonl", meta.id.0))).unwrap();
        assert_eq!(texts(&fork), ["read a", "call read", "result", "done one"]);
        assert!(fork.allowed.is_empty(), "a new session asks again");
        assert_eq!(fork.checkpoints, vec![(ItemId(1), 0)]);
        assert_eq!(fork.cache_seed.as_deref(), Some("p1"));
        assert_eq!(
            std::fs::read_to_string(dir.join(&meta.id.0).join("snapshots/abc")).unwrap(),
            "before"
        );
        // The items are the parent's, byte for byte.
        let parent = session::load(&log).unwrap();
        assert_eq!(fork.items[..], parent.items[..4]);

        // A fork at a call keeps the results that answer it.
        let at_call = fork_log(&log, Some(ItemId(2))).unwrap();
        let s = session::load(&dir.join(format!("{}.jsonl", at_call.id.0))).unwrap();
        assert_eq!(texts(&s), ["read a", "call read", "result"]);

        // A fork of a fork keeps the first one's cache seed; the item rewritten after the
        // rewind is the live one.
        let all = fork_log(&dir.join(format!("{}.jsonl", meta.id.0)), None).unwrap();
        let s = session::load(&dir.join(format!("{}.jsonl", all.id.0))).unwrap();
        assert_eq!(s.cache_seed.as_deref(), Some("p1"));
        assert_eq!(s.forked_from, Some(meta.id.clone()));
        let latest = fork_log(&log, Some(ItemId(5))).unwrap();
        let s = session::load(&dir.join(format!("{}.jsonl", latest.id.0))).unwrap();
        assert_eq!(texts(&s).last().unwrap(), "second, again");
        assert_eq!(s.items.len(), 5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_item_not_in_the_conversation_is_refused_and_leaves_nothing() {
        let dir = tmp("refuse");
        let log = parent(&dir);
        let e = fork_log(&log, Some(ItemId(9))).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
        let logs = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
            .count();
        assert_eq!(logs, 1);
        let paths = Paths::from_env(|k| (k == "LOW_HOME").then(|| dir.join("home")), None);
        let e = fork(
            &paths,
            &ProjectId("nope".into()),
            &SessionId("p1".into()),
            None,
        )
        .unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
        let e = fork(
            &paths,
            &ProjectId("nope".into()),
            &SessionId("../p1".into()),
            None,
        )
        .unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
