//! The engine's rewind and Review: putting files back to a checkpoint, reverting a file
//! or some of its hunks, its diff, and what a rewind would change. Lane F5 extends them to
//! what commands changed.

use super::*;

impl Engine {
    pub(super) fn rewind(&mut self, to: low_types::ItemId, conversation: bool, files: bool) {
        let cp = self.checkpoints.iter().position(|c| c.0 == to);
        let mut restored = Vec::new();
        // The records of files that could not be put back: they stay changed on disk, so
        // they stay in the list, after the checkpoint, where the same rewind finds them again.
        let mut kept: Vec<crate::tools::FileChange> = Vec::new();
        let mut logged_to_keep = false;
        if files && let Some(keep) = cp.map(|i| self.checkpoints[i].1) {
            let store = self.snapshot_dir();
            let (restores, mut failed, later) = {
                let st = self.tool_state.lock().unwrap();
                let (restores, failed) = crate::changes::rewind_plan(&st.changes, keep, &store);
                (
                    restores,
                    failed,
                    st.changes.get(keep..).unwrap_or_default().to_vec(),
                )
            };
            let undone_n = later.len();
            let undone = undone_n > 0;
            for r in &restores {
                self.forget_reads(&r.path);
                // What is there now is saved first, so a rewind never destroys content (a
                // later edit by hand); a file it cannot save is not overwritten.
                let done = crate::changes::save(&store, &r.path)
                    .and_then(|_| crate::changes::put_back(&r.path, r.then.as_deref(), r.mode));
                match done {
                    Ok(()) => restored.push(tools::display(&r.path, &self.cfg.cwd)),
                    Err(e) => failed.push((r.path.clone(), e)),
                }
            }
            kept = later
                .into_iter()
                .filter(|c| failed.iter().any(|(p, _)| *p == c.path))
                .collect();
            {
                // Anything recorded meanwhile stays, after the kept records.
                let mut st = self.tool_state.lock().unwrap();
                let at = keep.min(st.changes.len());
                let since = st.changes.split_off(at);
                st.changes.extend(kept.iter().cloned());
                st.changes.extend(since.into_iter().skip(undone_n));
            }
            logged_to_keep = self.logged_changes >= keep;
            self.logged_changes = self.logged_changes.min(keep);
            // Later checkpoints cannot get their files back; rewinding to one now ends here.
            for c in &mut self.checkpoints {
                c.1 = c.1.min(keep);
            }
            if !failed.is_empty() {
                let list: Vec<String> = failed
                    .iter()
                    .map(|(p, e)| format!("{}: {e}", tools::display(p, &self.cfg.cwd)))
                    .collect();
                self.notice(
                    Level::Warn,
                    format!(
                        "restored {} of {} file(s); could not restore {}",
                        restored.len(),
                        restored.len() + failed.len(),
                        list.join("; ")
                    ),
                );
            } else if !restored.is_empty() {
                self.notice(Level::Info, format!("restored {} file(s)", restored.len()));
            }
            if undone {
                let files = self.change_summaries();
                self.emit(Event::Changes { files });
            }
        }
        if conversation && self.ctx.rewind_to(to) {
            self.rewound = true;
            if let Some(i) = cp {
                self.checkpoints.truncate(i);
            }
            self.tool_state.lock().unwrap().reads.clear();
            self.log(crate::session::Record::Rewind { to, files });
            self.emit(Event::Rewound { to });
            let meter = self.ctx.meter();
            self.emit(Event::Context(meter));
        } else if files && cp.is_some() {
            // Only the files went back, so the log must say so and the model's memory of its
            // edits no longer matches the disk.
            self.log(crate::session::Record::RewindFiles { to });
            if !restored.is_empty() {
                self.ctx.queue_reminder(format!(
                    "The user rewound these files to an earlier state, undoing your later changes to them: {}. Read them again before you edit them.",
                    restored.join(", ")
                ));
            }
        }
        // The kept records go in the log after the rewind that dropped the rest, so a
        // resumed session has them too (older readers see ordinary changes). Records not yet
        // logged before them wait for `log_changes`, which then writes these in order.
        if logged_to_keep {
            for c in &kept {
                self.log(crate::session::Record::Change {
                    path: c.path.clone(),
                    pre: c.pre.clone(),
                    call_id: c.call_id.clone(),
                    revert: c.revert,
                    mode: c.mode,
                    link: c.link.clone(),
                    unkept: c.unkept,
                });
            }
            self.logged_changes += kept.len();
        }
    }

    /// `Op::RevertFile`: put a file back as it was before the session first changed it.
    pub(super) fn revert_file(&mut self, path: &str) {
        let full = tools::resolve(&self.cfg.cwd, path);
        let shown = tools::display(&full, &self.cfg.cwd);
        let Some(file) = self.changed(&full) else {
            self.notice(
                Level::Warn,
                format!("{shown} has no changes from this session to revert"),
            );
            return;
        };
        let store = self.snapshot_dir();
        // What is there now is saved first, so a rewind past this revert brings it back.
        let reverted = crate::changes::stored(&store, file.base.as_deref()).and_then(|before| {
            let mode = crate::changes::mode_of(&full);
            let now = crate::changes::save(&store, &full)?;
            crate::changes::put_back(&full, before.as_deref(), file.mode)?;
            Ok((now, mode))
        });
        let (now, mode) = match reverted {
            Ok(now) => now,
            Err(e) => {
                self.notice(Level::Error, format!("cannot revert {shown}: {e}"));
                return;
            }
        };
        self.tool_state
            .lock()
            .unwrap()
            .changes
            .push(crate::tools::FileChange {
                path: full.clone(),
                pre: now,
                call_id: "revert".into(),
                revert: true,
                mode,
                link: None,
                unkept: None,
            });
        self.forget_reads(&full);
        self.log_changes();
        self.ctx.queue_reminder(match file.base {
            Some(_) => format!(
                "The user reverted {shown} to its state before your changes. Read it again before you edit it."
            ),
            None => format!(
                "The user reverted {shown} to its state before your changes: you had created it, so it no longer exists."
            ),
        });
        self.emit(Event::FileReverted {
            path: shown.clone(),
        });
        self.notice(
            Level::Info,
            format!("reverted {shown} to its state before this session"),
        );
    }

    /// `Op::RevertHunks`: undo some hunks of a changed file's diff, the one made when the
    /// file was at `rev`. A file that changed since is left alone: the user is told, and
    /// gets the list and the diff again.
    pub(super) fn revert_hunks(&mut self, path: &str, rev: &str, hunks: &[u32]) {
        let full = tools::resolve(&self.cfg.cwd, path);
        let shown = tools::display(&full, &self.cfg.cwd);
        let Some(file) = self.changed(&full) else {
            self.notice(
                Level::Warn,
                format!("{shown} has no changes from this session to revert"),
            );
            return;
        };
        let now = crate::changes::current(&full);
        if crate::changes::rev(now.as_deref()) != rev {
            self.notice(
                Level::Warn,
                format!("{shown} changed since its diff was made; nothing was reverted"),
            );
            let files = self.change_summaries();
            self.emit(Event::Changes { files });
            self.file_diff(&shown);
            return;
        }
        let store = self.snapshot_dir();
        let before = match crate::changes::stored(&store, file.base.as_deref()) {
            Ok(b) => b,
            Err(e) => {
                self.notice(Level::Error, format!("cannot revert {shown}: {e}"));
                return;
            }
        };
        let undone = match crate::changes::revert_hunks(before.as_deref(), now.as_deref(), hunks) {
            Ok(u) => u,
            Err(e) => {
                self.notice(Level::Warn, format!("cannot revert hunks of {shown}: {e}"));
                return;
            }
        };
        // Back to where the session found it: a revert of the whole file.
        let whole = match &before {
            Some(b) => undone.content == *b,
            None => undone.content.is_empty(),
        };
        let lines = crate::changes::lines_words(&undone.lines);
        // What is there now is saved first, so a rewind past this revert brings it back.
        let mode = crate::changes::mode_of(&full);
        let done = crate::changes::save(&store, &full).and_then(|pre| {
            let content = if whole {
                before.as_deref()
            } else {
                Some(undone.content.as_slice())
            };
            crate::changes::put_back(&full, content, file.mode)?;
            Ok(pre)
        });
        let pre = match done {
            Ok(pre) => pre,
            Err(e) => {
                self.notice(Level::Error, format!("cannot revert {shown}: {e}"));
                return;
            }
        };
        self.tool_state
            .lock()
            .unwrap()
            .changes
            .push(crate::tools::FileChange {
                path: full.clone(),
                pre,
                call_id: "revert".into(),
                revert: whole,
                mode,
                link: None,
                unkept: None,
            });
        self.forget_reads(&full);
        self.log_changes();
        self.ctx.queue_reminder(format!(
            "The user reverted {lines} of {shown}. Read it again before you edit it."
        ));
        if whole {
            self.emit(Event::FileReverted {
                path: shown.clone(),
            });
        } else {
            let files = self.change_summaries();
            self.emit(Event::Changes { files });
            self.file_diff(&shown);
        }
        self.notice(Level::Info, format!("reverted {lines} of {shown}"));
    }

    /// `Op::FileDiff`: a changed file from before the session first changed it to now.
    pub(super) fn file_diff(&mut self, path: &str) {
        let full = tools::resolve(&self.cfg.cwd, path);
        let shown = tools::display(&full, &self.cfg.cwd);
        let Some(file) = self.changed(&full) else {
            self.notice(
                Level::Warn,
                format!("{shown} has no changes from this session"),
            );
            return;
        };
        match crate::changes::stored(&self.snapshot_dir(), file.base.as_deref()) {
            Ok(before) => {
                let now = crate::changes::current(&full);
                let unified =
                    crate::changes::unified_diff(&shown, before.as_deref(), now.as_deref());
                self.emit(Event::Diff {
                    path: shown,
                    unified,
                    rev: crate::changes::rev(now.as_deref()),
                });
            }
            Err(e) => self.notice(
                Level::Error,
                format!("cannot show the changes to {shown}: {e}"),
            ),
        }
    }

    /// `Op::RewindPreview`: the files `Op::Rewind { to, files: true, .. }` would change.
    pub(super) fn rewind_preview(&mut self, to: low_types::ItemId) {
        let files = match self.checkpoints.iter().find(|c| c.0 == to) {
            Some(&(_, keep)) => {
                let changes = self.tool_state.lock().unwrap().changes.clone();
                crate::changes::rewind_preview(&changes, keep, &self.snapshot_dir(), &self.cfg.cwd)
            }
            None => Vec::new(),
        };
        self.emit(Event::RewindPreview {
            to,
            files,
            notes: Vec::new(),
        });
    }
}
