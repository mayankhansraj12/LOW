//! Changed files, their diffs, and the sidebar's edits (package R4): `session.diff`,
//! `sessions.rename`, `sessions.archive` and `projects.update`.
//!
//! The rest of R4 rides on the session view. An attached session's `changes` start from
//! `Snapshot.changes` and follow the engine's `FileChanged`, `FileReverted` and `Changes`
//! events (`low_view` folds them), so a tool's edit, a revert and a rewind that restores
//! files each reach the client as a `changes` update. Reverting is the engine's own
//! `revert_file`, which `session.op` passes through. Each answer to `Op::RewindPreview`
//! goes out once, in the next `session.update` (proposed: `docs/bridge-protocol.md`
//! section 16).
//!
//! The sidebar's edits are the host's: it sends `titled`, `sessions_changed` and
//! `projects_changed` itself, and those reach the client before the reply.

use crate::dispatch::{Ctx, Reply, host_error, unknown_session};
use crate::session_view::diff_lines;
use crate::wire::{
    Diff, DiffQuery, ErrorKind, ProjectUpdate, Request, RpcError, SessionArchive, SessionRename,
};
use low_core::host::HostError;
use low_core::tools;
use low_types::{Event, FileChangeSummary, Level, Op, ProjectFlags, SessionId};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// How long `session.diff` waits for the engine (the app gives up after 10 s).
const DIFF_WAIT: Duration = Duration::from_secs(8);

/// Answer `session.diff`, `sessions.rename`, `sessions.archive` and `projects.update`;
/// `None` for any other request.
pub(crate) async fn handle(ctx: &Arc<Ctx>, req: &Request) -> Option<Reply> {
    Some(match req {
        Request::SessionDiff(q) => diff(ctx, q).await,
        Request::SessionsRename(p) => rename(ctx, p),
        Request::SessionsArchive(p) => archive(ctx, p),
        Request::ProjectsUpdate(p) => update_project(ctx, p).await,
        _ => return None,
    })
}

// ---------------------------------------------------------------------------------------
// session.diff
// ---------------------------------------------------------------------------------------

/// `session.diff`: a changed file from before the session first changed it to now.
///
/// The engine answers `Op::FileDiff` to every subscriber, so the request subscribes on its
/// own. The snapshot that comes with that says which files the session changed: a file it
/// did not change is refused here, before the engine would add a notice about it to the
/// transcript.
async fn diff(ctx: &Ctx, q: &DiffQuery) -> Reply {
    let engine = match ctx.engine(&q.id) {
        Ok(e) => e,
        Err(r) => return r,
    };
    let asked = async {
        let Some((snap, mut events)) = engine.attach().await else {
            return unknown_session(&q.id);
        };
        let cwd = ctx
            .project_of(&q.id)
            .map_or_else(|| PathBuf::from(&snap.session.cwd), |p| p.path);
        let Some(path) = changed_path(&snap.changes, &q.path, &cwd) else {
            return Reply::err(RpcError::bad_params(format!(
                "session.diff: this session did not change {}",
                q.path
            )));
        };
        drop(snap);
        // What the engine says instead of a diff (`Engine::file_diff`).
        let unreadable = format!("cannot show the changes to {path}: ");
        let reverted = format!("{path} has no changes from this session");
        engine.send(Op::FileDiff { path: path.clone() });
        while let Some(ev) = events.recv().await {
            match ev {
                Event::Diff {
                    path: p,
                    unified,
                    rev,
                } if p == path => {
                    return Reply::ok(&Diff {
                        // No classes in low-memory mode: the apps colour nothing there.
                        lines: diff_lines(
                            &unified,
                            (!crate::dispatch::low_memory()).then_some(path.as_str()),
                        ),
                        path,
                        rev,
                    });
                }
                Event::Notice {
                    level: Level::Error,
                    text,
                } if text.starts_with(&unreadable) => {
                    return Reply::error(ErrorKind::Io, text);
                }
                Event::Notice {
                    level: Level::Warn,
                    text,
                } if text == reverted => {
                    return Reply::err(RpcError::bad_params(format!("session.diff: {text}")));
                }
                _ => {}
            }
        }
        // The session stopped while it was asked.
        unknown_session(&q.id)
    };
    tokio::time::timeout(DIFF_WAIT, asked)
        .await
        .unwrap_or_else(|_| {
            Reply::error(
                ErrorKind::Io,
                format!("the session did not send the changes to {} in time", q.path),
            )
        })
}

/// A changed file's path as its `changes` row spells it, which is what the engine names
/// in its answer: `asked` as the row has it, or another spelling of the same file
/// (`./src/a.rs`, an absolute path). `None` when the session did not change it.
fn changed_path(changes: &[FileChangeSummary], asked: &str, cwd: &Path) -> Option<String> {
    let row = |p: &str| changes.iter().find(|c| c.path == p).map(|c| c.path.clone());
    row(asked).or_else(|| row(&tools::display(&tools::resolve(cwd, asked), cwd)))
}

// ---------------------------------------------------------------------------------------
// The sidebar's edits
// ---------------------------------------------------------------------------------------

/// `sessions.rename`: the host renames the saved session (an open one through its
/// engine) and sends `titled` and `sessions_changed`.
fn rename(ctx: &Ctx, p: &SessionRename) -> Reply {
    match ctx.host.rename_session(&p.project, &p.id, &p.title) {
        Ok(()) => Reply::empty(),
        Err(e) => saved_session_error("sessions.rename", &p.id, e),
    }
}

/// `sessions.archive`: into the archived list or back out of it; the host sends
/// `sessions_changed` when that changed anything.
fn archive(ctx: &Ctx, p: &SessionArchive) -> Reply {
    match ctx.host.archive_session(&p.project, &p.id, p.archived) {
        Ok(()) => Reply::empty(),
        Err(e) => saved_session_error("sessions.archive", &p.id, e),
    }
}

/// `projects.update`: the project as it is now; the host sends `projects_changed` when
/// anything changed. A `path` moves it first ("Locate…"), and `sessions_changed` follows;
/// its open sessions start again in the new folder.
async fn update_project(ctx: &Ctx, p: &ProjectUpdate) -> Reply {
    if let Some(path) = &p.path {
        match ctx.host.relocate_project(&p.id, Path::new(path)).await {
            Ok(_) => {}
            Err(HostError::Invalid(message)) => {
                return Reply::err(RpcError::bad_params(format!("projects.update: {message}")));
            }
            Err(e) => return host_error(e),
        }
    }
    let flags = ProjectFlags {
        scratch: None,
        work_here: p.work_here,
        pinned: p.pinned,
        trusted: p.trusted,
        name: p.name.clone(),
    };
    match ctx.host.set_project_flags(&p.id, flags) {
        Ok(project) => Reply::ok(&project),
        Err(e) => host_error(e),
    }
}

/// A host error about a saved session as the client sees it: [`host_error`], with the
/// session and the method named.
fn saved_session_error(method: &str, id: &SessionId, e: HostError) -> Reply {
    match e {
        HostError::UnknownSession => Reply::error(
            ErrorKind::UnknownSession,
            format!("no saved session {id} in this project"),
        ),
        HostError::Invalid(message) => {
            Reply::err(RpcError::bad_params(format!("{method}: {message}")))
        }
        e => host_error(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(path: &str) -> FileChangeSummary {
        FileChangeSummary {
            path: path.into(),
            created: false,
            added: 1,
            removed: 0,
            edits: 1,
            ..Default::default()
        }
    }

    #[test]
    fn a_changed_file_is_found_by_any_spelling_of_its_path() {
        let cwd = Path::new("/work/parsekit");
        let changes = [row("src/parse.rs"), row("/tmp/outside.txt")];
        let found = |p: &str| changed_path(&changes, p, cwd);
        assert_eq!(found("src/parse.rs").as_deref(), Some("src/parse.rs"));
        assert_eq!(found("./src/parse.rs").as_deref(), Some("src/parse.rs"));
        assert_eq!(
            found("src/../src/parse.rs").as_deref(),
            Some("src/parse.rs")
        );
        assert_eq!(
            found("/work/parsekit/src/parse.rs").as_deref(),
            Some("src/parse.rs")
        );
        assert_eq!(
            found("/tmp/outside.txt").as_deref(),
            Some("/tmp/outside.txt")
        );
        assert_eq!(found("src/lib.rs"), None);
        assert_eq!(found(""), None);
        assert_eq!(found("."), None);
    }
}
