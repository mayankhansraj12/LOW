//! The engine's rewind and Review: putting files back to a checkpoint, reverting a file
//! or some of its hunks, its diff, and what a rewind would change. What `bash` commands
//! changed (the command checkpoints, `crate::checkpoint`) is in the same change list, so
//! all of it covers them; the commands' call ids tell their changes apart, for the counts,
//! links and the rewind preview's notes.

use super::*;
use low_view::words;

impl Engine {
    /// Whether a change's call id is a `bash` command's (it changed files).
    fn command_ids(&self) -> impl Fn(&str) -> bool + use<> {
        let ids = self.checkpoint.commands();
        move |id: &str| ids.contains(id)
    }

    /// The session's record of a file it changed and has not reverted, with its commands.
    fn changed_now(&self, path: &std::path::Path) -> Option<crate::changes::Changed> {
        let by = self.command_ids();
        let st = self.tool_state.lock().unwrap();
        crate::changes::changed_files_with(&st.changes, &by)
            .into_iter()
            .find(|f| f.path == path)
    }

    /// The folders a rewind or a revert puts files back below: the session's working
    /// folder and the added ones, as given and resolved. Nothing goes through a folder
    /// under them that is a symbolic link now (`changes::folders_unlinked`).
    fn restore_roots(&self) -> Vec<std::path::PathBuf> {
        let mut roots = vec![self.cfg.cwd.clone()];
        roots.extend(self.perms.roots().iter().cloned());
        roots
    }

    /// Folders commands made that a rewind just emptied, from `file`'s up.
    fn remove_made_dirs(&self, file: &std::path::Path) {
        let roots = self.restore_roots();
        let mut dir = file.parent();
        while let Some(d) = dir {
            if d == self.cfg.cwd
                || !d.starts_with(&self.cfg.cwd)
                || !self.checkpoint.made_dir(d)
                || crate::changes::folders_unlinked(d, &roots).is_err()
                || std::fs::remove_dir(d).is_err()
            {
                break;
            }
            dir = d.parent();
        }
    }

    pub(super) fn rewind(&mut self, to: low_types::ItemId, conversation: bool, files: bool) {
        // Background commands started after this point stop first: they would hold
        // files open (Windows) or write them again (plan-windows-shell 2.4).
        let stopped = self.procs.stop_after(to).len();
        if stopped > 0 {
            self.notice(
                Level::Info,
                match stopped {
                    1 => words::STOPPED_BG_ONE.to_string(),
                    n => words::fill(words::STOPPED_BG_MANY, &[("n", &n.to_string())]),
                },
            );
        }
        let cp = self.checkpoints.iter().position(|c| c.0 == to);
        let mut restored = Vec::new();
        // The records of files that could not be put back: they stay changed on disk, so
        // they stay in the list, after the checkpoint, where the same rewind finds them again.
        let mut kept: Vec<crate::tools::FileChange> = Vec::new();
        let mut logged_to_keep = false;
        if files && let Some(keep) = cp.map(|i| self.checkpoints[i].1) {
            let store = self.snapshot_dir();
            let by = self.command_ids();
            let (restores, mut failed, later) = {
                let st = self.tool_state.lock().unwrap();
                let (restores, failed) =
                    crate::changes::rewind_plan_with(&st.changes, keep, &store, &by);
                (
                    restores,
                    failed,
                    st.changes.get(keep..).unwrap_or_default().to_vec(),
                )
            };
            let undone_n = later.len();
            let undone = undone_n > 0;
            let roots = self.restore_roots();
            for r in &restores {
                self.forget_reads(&r.path);
                // What is there now is saved first, so a rewind never destroys content (a
                // later edit by hand); a file it cannot save is not overwritten.
                let done = crate::changes::save_now(&store, &r.path, r.now_link, &roots)
                    .and_then(|_| crate::changes::restore(r, &roots));
                match done {
                    Ok(()) => {
                        restored.push(tools::display(&r.path, &self.cfg.cwd));
                        if r.then.is_none() && r.link.is_none() && r.commands > 0 {
                            self.remove_made_dirs(&r.path);
                        }
                    }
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
                    .map(|(p, e)| {
                        let file = tools::display(p, &self.cfg.cwd);
                        if crate::changes::is_in_use(e) {
                            words::fill(words::COULD_NOT_RESTORE_IN_USE, &[("file", &file)])
                        } else {
                            format!("could not restore {file}: {e}")
                        }
                    })
                    .collect();
                self.notice(
                    Level::Warn,
                    format!(
                        "restored {} of {} file(s); {}",
                        restored.len(),
                        restored.len() + failed.len(),
                        list.join("; ")
                    ),
                );
            } else if !restored.is_empty() {
                self.notice(
                    Level::Info,
                    match restored.len() {
                        1 => words::REWOUND_RESTORED_ONE.to_string(),
                        n => words::fill(words::REWOUND_RESTORED_MANY, &[("n", &n.to_string())]),
                    },
                );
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
        let Some(file) = self.changed_now(&full) else {
            self.notice(
                Level::Warn,
                format!("{shown} has no changes from this session to revert"),
            );
            return;
        };
        if let Some(size) = file.unkept {
            self.notice(
                Level::Warn,
                format!("cannot revert {shown}: {}", crate::changes::too_large(size)),
            );
            return;
        }
        let store = self.snapshot_dir();
        let no_follow = file.no_follow();
        let roots = self.restore_roots();
        // What is there now is saved first, so a rewind past this revert brings it back.
        let reverted = crate::changes::stored(&store, file.base.as_deref()).and_then(|before| {
            let (now, link) = crate::changes::save_now(&store, &full, no_follow, &roots)?;
            let mode = crate::changes::mode_of(&full);
            crate::changes::restore(
                &crate::changes::Restore {
                    path: full.clone(),
                    then: before,
                    mode: file.mode,
                    link: file.link.clone(),
                    now: None,
                    now_link: link.is_some(),
                    edits: file.edits,
                    commands: file.commands,
                },
                &roots,
            )?;
            Ok((now, mode, link))
        });
        let (now, mode, link) = match reverted {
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
                link,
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
        let Some(file) = self.changed_now(&full) else {
            self.notice(
                Level::Warn,
                format!("{shown} has no changes from this session to revert"),
            );
            return;
        };
        let roots = self.restore_roots();
        let why = if let Some(size) = file.unkept {
            Some(crate::changes::too_large(size).to_string())
        } else if file.link.is_some() || (file.no_follow() && crate::changes::is_link(&full)) {
            Some("it is a symbolic link".to_string())
        } else if let Err(e) = crate::changes::folders_unlinked(&full, &roots) {
            Some(e.to_string())
        } else {
            None
        };
        if let Some(why) = why {
            self.notice(
                Level::Warn,
                format!("cannot revert hunks of {shown}: {why}"),
            );
            return;
        }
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
        let done = crate::changes::save_now(&store, &full, false, &roots).and_then(|(pre, _)| {
            let content = if whole {
                before.as_deref()
            } else {
                Some(undone.content.as_slice())
            };
            crate::changes::put_back(&full, content, file.mode, &roots)?;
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
        let Some(file) = self.changed_now(&full) else {
            self.notice(
                Level::Warn,
                format!("{shown} has no changes from this session"),
            );
            return;
        };
        if let Some(size) = file.unkept {
            // No diff from a content not kept: the sentence Review shows, as the binary
            // file's line is.
            let now = crate::changes::current(&full);
            self.emit(Event::Diff {
                path: shown,
                unified: words::fill(
                    words::TOO_LARGE_TO_KEEP,
                    &[("size", &low_view::attach::size(size))],
                ) + "\n",
                rev: crate::changes::rev(now.as_deref()),
            });
            return;
        }
        match crate::changes::stored(&self.snapshot_dir(), file.base.as_deref()) {
            Ok(before) => {
                let now = crate::changes::now_of(&full, file.no_follow());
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
        let (files, notes) = match self.checkpoints.iter().find(|c| c.0 == to) {
            Some(&(_, keep)) => {
                let changes = self.tool_state.lock().unwrap().changes.clone();
                let by = self.command_ids();
                let (plan, mut failed) =
                    crate::changes::rewind_plan_with(&changes, keep, &self.snapshot_dir(), &by);
                // A file under a folder that is a link now is not put back: the dialog says
                // why, as the rewind will.
                let roots = self.restore_roots();
                let mut restores = Vec::new();
                for r in plan {
                    match crate::changes::folders_unlinked(&r.path, &roots) {
                        Ok(()) => restores.push(r),
                        Err(e) => failed.push((r.path, e)),
                    }
                }
                let later = changes.get(keep..).unwrap_or_default();
                let notes = self.rewind_notes(to, later, &restores, &failed, &by);
                (
                    crate::changes::preview_rows(&restores, &self.cfg.cwd),
                    notes,
                )
            }
            None => (Vec::new(), Vec::new()),
        };
        self.emit(Event::RewindPreview { to, files, notes });
    }

    /// The rewind dialog's lines (plan-windows-shell 2.4): what commands it also undoes,
    /// what it cannot put back, that ignored files stay, and that git's history stays.
    fn rewind_notes(
        &self,
        to: low_types::ItemId,
        later: &[crate::tools::FileChange],
        restores: &[crate::changes::Restore],
        failed: &[(std::path::PathBuf, std::io::Error)],
        by_command: &dyn Fn(&str) -> bool,
    ) -> Vec<String> {
        let mut notes = Vec::new();
        let mut calls = std::collections::BTreeSet::new();
        let mut files = 0usize;
        for path in restores
            .iter()
            .map(|r| &r.path)
            .chain(failed.iter().map(|f| &f.0))
        {
            let ids: Vec<&str> = later
                .iter()
                .filter(|c| c.path == *path && !c.revert && by_command(&c.call_id))
                .map(|c| c.call_id.as_str())
                .collect();
            if !ids.is_empty() {
                files += 1;
                calls.extend(ids);
            }
        }
        if files > 0 {
            let commands = match calls.len() {
                1 => words::COMMANDS_ONE.to_string(),
                n => words::fill(words::COMMANDS_N, &[("n", &n.to_string())]),
            };
            let files = match files {
                1 => words::FILES_ONE.to_string(),
                n => words::fill(words::FILES_N, &[("n", &n.to_string())]),
            };
            notes.push(words::fill(
                words::REWIND_ALSO_UNDOES,
                &[("commands", &commands), ("files", &files)],
            ));
        }
        match self.procs.running_after(to) {
            0 => {}
            1 => notes.push(words::REWIND_STOPS_ONE.to_string()),
            n => notes.push(words::fill(
                words::REWIND_STOPS_MANY,
                &[("n", &n.to_string())],
            )),
        }
        for (path, e) in failed {
            let file = tools::display(path, &self.cfg.cwd);
            let unkept = later
                .iter()
                .find(|c| c.path == *path)
                .and_then(|c| c.unkept);
            notes.push(match unkept {
                Some(size) => words::fill(
                    words::REWIND_CANNOT_PUT_BACK,
                    &[("file", &file), ("size", &low_view::attach::size(size))],
                ),
                None => words::fill(
                    words::REWIND_CANNOT_PUT_BACK_ERROR,
                    &[("file", &file), ("error", &e.to_string())],
                ),
            });
        }
        if files > 0 {
            notes.push(words::REWIND_NOT_IGNORED.to_string());
        }
        if self.checkpoint.moved_since(to) {
            notes.push(words::REWIND_GIT_MOVED.to_string());
        }
        notes
    }
}
