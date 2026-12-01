//! `profiles.list`, `skills.list`, `projects.scratch`, `sessions.fork` and
//! `complete.refs`: the general harness's methods (plan-finish F5-02).
//!
//! - `profiles.list`: the one built-in profile (`low`), then the user's, and
//!   `[profiles] default`. The apps offer no choice of them; the method stays for
//!   compatibility and for a client that wants the user's own.
//! - `skills.list`: the user's skills and, for a trusted project, its `.low/skills`.
//! - `projects.scratch`: a new folder under `<data>/scratch/`, added as a trusted project
//!   flagged `scratch` and named for when it was made ("Scratch 30 Nov 10:15").
//! - `sessions.fork`: the saved session copied up to an item (`low_core::fork`); the new
//!   session's row.
//! - `complete.refs`: what `#` completes in the composer, the open session's turns and
//!   tool calls by handle, from the cells the session view would show.

use crate::dispatch::{Ctx, Reply, host_error, unknown_project, unknown_session};
use crate::wire::{
    ForkParams, ProfileList, RefItem, RefKind, RefList, RefsQuery, Request, RpcError, SessionRow,
    SkillList, SkillsQuery,
};
use low_core::host::HostError;
use low_types::{ProjectFlags, SessionId, Snapshot};
use low_view::state::{AppState, CellKind};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// The most refs one `complete.refs` answer holds.
const MAX_REFS: u32 = 200;
/// A turn's title is its message's first line, cut to this many characters.
const TITLE_CHARS: usize = 80;

pub(crate) async fn handle(ctx: &Arc<Ctx>, req: &Request) -> Option<Reply> {
    use Request as R;
    Some(match req {
        R::ProfilesList(_) => Reply::ok(&ProfileList {
            profiles: ctx.host.profiles(),
            default: ctx.host.default_profile(),
        }),
        R::SkillsList(q) => skills(ctx, q),
        R::ProjectsScratch(_) => scratch(ctx),
        R::SessionsFork(p) => fork(ctx, p),
        R::CompleteRefs(q) => refs(ctx, q).await,
        _ => return None,
    })
}

fn skills(ctx: &Ctx, q: &SkillsQuery) -> Reply {
    if let Some(p) = &q.project
        && ctx.host.project(p).is_none()
    {
        return unknown_project();
    }
    Reply::ok(&SkillList {
        skills: ctx.host.skills(q.project.as_ref()),
    })
}

fn scratch(ctx: &Ctx) -> Reply {
    let project = match ctx.host.scratch_project() {
        Ok(p) => p,
        Err(e) => return host_error(e),
    };
    let Some(name) = low_core::scratch::name(&project.path) else {
        return Reply::ok(&project);
    };
    let flags = ProjectFlags {
        name: Some(name),
        ..Default::default()
    };
    match ctx.host.set_project_flags(&project.id, flags) {
        Ok(p) => Reply::ok(&p),
        Err(e) => host_error(e),
    }
}

fn fork(ctx: &Ctx, p: &ForkParams) -> Reply {
    match ctx.host.fork(&p.project, &p.id, p.at) {
        Ok(meta) => Reply::ok(&SessionRow {
            status: ctx.host.status(&meta.id),
            detail: None,
            meta,
        }),
        Err(HostError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => Reply::err(
            RpcError::new(crate::wire::ErrorKind::UnknownSession, e.to_string()),
        ),
        Err(HostError::Io(e)) if e.kind() == std::io::ErrorKind::InvalidInput => {
            Reply::err(RpcError::bad_params(format!("sessions.fork: {e}")))
        }
        Err(e) => host_error(e),
    }
}

// ---------------------------------------------------------------------------------------
// `#` completion
// ---------------------------------------------------------------------------------------

/// A turn or a call to cite, with what a query is matched against.
#[derive(Clone, Debug)]
struct Cite {
    item: RefItem,
    /// The handle without its `#`: `6`, `6.3`.
    bare: String,
    /// The title in lower case.
    words: String,
}

/// A session's refs, kept until its transcript changes: building them parses every answer,
/// and the composer asks again on every key.
#[derive(Default)]
struct RefCache {
    map: Mutex<HashMap<SessionId, (Stamp, Cites)>>,
}

type Cites = Arc<Vec<Cite>>;

/// What the refs were built from: the number of items, the last one, and whether a turn
/// was running.
type Stamp = (usize, Option<u64>, bool);

fn stamp(snap: &Snapshot) -> Stamp {
    (
        snap.items.len(),
        snap.items.last().map(|i| i.id.0),
        snap.busy,
    )
}

async fn refs(ctx: &Arc<Ctx>, q: &RefsQuery) -> Reply {
    let engine = match ctx.engine(&q.id) {
        Ok(e) => e,
        Err(reply) => return reply,
    };
    let Some((snap, _events)) = engine.attach().await else {
        return unknown_session(&q.id);
    };
    let cache = ctx.state::<RefCache>();
    let key = stamp(&snap);
    let held = cache
        .map
        .lock()
        .unwrap()
        .get(&q.id)
        .filter(|(at, _)| *at == key && !snap.busy)
        .map(|(_, c)| c.clone());
    let cites = match held {
        Some(c) => c,
        None => {
            let c = Arc::new(cites(&snap));
            cache
                .map
                .lock()
                .unwrap()
                .insert(q.id.clone(), (key, c.clone()));
            c
        }
    };
    Reply::ok(&RefList {
        refs: matching(&cites, &q.query, q.limit.clamp(1, MAX_REFS) as usize),
    })
}

/// The session's turns (their user cells), the files each attached and the tool calls, in
/// transcript order, as the session view numbers its cells.
fn cites(snap: &Snapshot) -> Vec<Cite> {
    let state = AppState::new(snap, false);
    let mut out = Vec::new();
    for (i, c) in state.cells.iter().enumerate() {
        out.extend(cite_of(i, c));
        // A turn's files, `#6.f1`, after the turn (plan-attachments 5.6).
        for f in &c.files {
            let text = f.handle.to_string();
            out.push(Cite {
                bare: text.trim_start_matches('#').to_string(),
                words: f.name.to_lowercase(),
                item: RefItem {
                    handle: text,
                    kind: RefKind::File,
                    title: f.name.clone(),
                    cell: u32::try_from(i).unwrap_or(u32::MAX),
                },
            });
        }
    }
    out
}

/// A turn (its user cell) or a tool call, by its handle.
fn cite_of(i: usize, c: &low_view::state::Cell) -> Option<Cite> {
    let handle = c.handle?;
    let (kind, title) = match c.kind {
        CellKind::User => (RefKind::Turn, first_line(&c.text)),
        CellKind::Tool => {
            let title = if c.title.trim().is_empty() {
                c.label.clone().unwrap_or_default()
            } else {
                c.title.clone()
            };
            (RefKind::Call, first_line(&title))
        }
        _ => return None,
    };
    let text = handle.to_string();
    Some(Cite {
        bare: text.trim_start_matches('#').to_string(),
        words: title.to_lowercase(),
        item: RefItem {
            handle: text,
            kind,
            title,
            cell: u32::try_from(i).unwrap_or(u32::MAX),
        },
    })
}

fn first_line(text: &str) -> String {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let line = line.trim();
    if line.chars().count() > TITLE_CHARS {
        let cut: String = line.chars().take(TITLE_CHARS - 1).collect();
        format!("{}…", cut.trim_end())
    } else {
        line.to_string()
    }
}

/// What `query` (the text after `#`) completes to, at most `limit`:
/// - nothing: the newest first;
/// - a number (`6`, `6.`, `6.3`): turn 6 and its calls, in order, then the other handles
///   that start that way (`#60`, `#61.2`);
/// - words: the turns and calls whose title has them, newest first.
fn matching(cites: &[Cite], query: &str, limit: usize) -> Vec<RefItem> {
    let q = query.trim().trim_start_matches('#').to_lowercase();
    let pick = |it: Box<dyn Iterator<Item = &Cite> + '_>| -> Vec<RefItem> {
        it.take(limit).map(|c| c.item.clone()).collect()
    };
    if q.is_empty() {
        return pick(Box::new(cites.iter().rev()));
    }
    // A handle's start: `6`, `6.`, `6.3`, `6.f`, `6.f1`.
    let handle_like = q.starts_with(|c: char| c.is_ascii_digit())
        && q.chars()
            .all(|c| c.is_ascii_digit() || c == '.' || c == 'f');
    if handle_like {
        let turn = q.trim_end_matches('.');
        let own = |c: &Cite| {
            c.bare == q || c.bare.starts_with(&format!("{turn}.")) && c.bare.starts_with(&q)
        };
        let others = |c: &Cite| !own(c) && c.bare.starts_with(&q);
        return pick(Box::new(
            cites
                .iter()
                .filter(|c| own(c))
                .chain(cites.iter().filter(|c| others(c))),
        ));
    }
    pick(Box::new(
        cites.iter().rev().filter(|c| c.words.contains(&q)),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cite(handle: &str, kind: RefKind, title: &str, cell: u32) -> Cite {
        Cite {
            bare: handle.trim_start_matches('#').to_string(),
            words: title.to_lowercase(),
            item: RefItem {
                handle: handle.into(),
                kind,
                title: title.into(),
                cell,
            },
        }
    }

    fn handles(cites: &[Cite], q: &str, limit: usize) -> Vec<String> {
        matching(cites, q, limit)
            .into_iter()
            .map(|r| r.handle)
            .collect()
    }

    #[test]
    fn numbers_complete_their_turn_first_and_words_the_newest_titles() {
        let mut all = vec![
            cite("#1", RefKind::Turn, "What does this chart say?", 0),
            cite("#1.1", RefKind::Call, "read data/sales.csv", 1),
            cite("#1.2", RefKind::Call, "grep north", 2),
        ];
        for t in 2..=12 {
            all.push(cite(
                &format!("#{t}"),
                RefKind::Turn,
                &format!("turn {t}"),
                t * 2,
            ));
        }
        all.push(cite("#12.1", RefKind::Call, "read src/parser.rs", 30));
        assert_eq!(
            handles(&all, "1", 20),
            ["#1", "#1.1", "#1.2", "#10", "#11", "#12", "#12.1"]
        );
        assert_eq!(handles(&all, "#1", 2), ["#1", "#1.1"]);
        assert_eq!(handles(&all, "1.", 20), ["#1.1", "#1.2"]);
        assert_eq!(handles(&all, "1.2", 20), ["#1.2"]);
        assert_eq!(handles(&all, "12", 20), ["#12", "#12.1"]);
        assert_eq!(handles(&all, "READ", 20), ["#12.1", "#1.1"]);
        assert_eq!(handles(&all, "", 2), ["#12.1", "#12"]);
        assert!(handles(&all, "nothing like it", 20).is_empty());
    }

    #[test]
    fn a_turns_files_complete_by_handle_and_by_name() {
        let all = vec![
            cite("#1", RefKind::Turn, "Summarise the findings.", 0),
            cite("#1.f1", RefKind::File, "report.pdf", 0),
            cite("#1.f2", RefKind::File, "Pasted image", 0),
            cite("#1.1", RefKind::Call, "read notes.md", 1),
        ];
        assert_eq!(handles(&all, "1", 20), ["#1", "#1.f1", "#1.f2", "#1.1"]);
        assert_eq!(handles(&all, "1.f", 20), ["#1.f1", "#1.f2"]);
        assert_eq!(handles(&all, "#1.f2", 20), ["#1.f2"]);
        assert_eq!(handles(&all, "report", 20), ["#1.f1"]);
    }

    #[test]
    fn titles_are_one_line_and_cut() {
        assert_eq!(
            first_line("\n  Fix the parser  \nand more"),
            "Fix the parser"
        );
        let long = "x".repeat(200);
        let cut = first_line(&long);
        assert_eq!(cut.chars().count(), TITLE_CHARS);
        assert!(cut.ends_with('…'));
    }
}
