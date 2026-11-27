//! Changed files and their diffs (package R4): `session.diff`.
//!
//! The rest of R4 rides on the session view. An attached session's `changes` start from
//! `Snapshot.changes` and follow the engine's `FileChanged`, `FileReverted` and `Changes`
//! events (`low_view` folds them), so a tool's edit, a revert and a rewind that restores
//! files each reach the client as a `changes` update. Reverting is the engine's own
//! `revert_file`, which `session.op` passes through.
//!
//! `projects.update`, `sessions.rename` and `sessions.archive` are not served yet.

use crate::dispatch::{Ctx, Reply, unknown_session};
use crate::session_view::diff_lines;
use crate::wire::{Diff, DiffQuery, ErrorKind, Request, RpcError};
use low_core::tools;
use low_types::{Event, FileChangeSummary, Level, Op};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// How long `session.diff` waits for the engine (the app gives up after 10 s).
const DIFF_WAIT: Duration = Duration::from_secs(8);

/// Answer `session.diff`; `None` for any other request, which the client gets as
/// `unsupported`.
pub(crate) async fn handle(ctx: &Arc<Ctx>, req: &Request) -> Option<Reply> {
    match req {
        Request::SessionDiff(q) => Some(diff(ctx, q).await),
        _ => None,
    }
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
                Event::Diff { path: p, unified } if p == path => {
                    return Reply::ok(&Diff {
                        lines: diff_lines(&unified),
                        path,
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
