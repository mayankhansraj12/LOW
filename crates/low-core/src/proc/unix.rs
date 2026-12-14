//! Unix: a process group per command.

pub(super) fn prepare(cmd: &mut tokio::process::Command) {
    cmd.process_group(0);
}

pub(super) struct Tree {
    /// The group's id (the shell's pid): known while the shell is not yet reaped, so the
    /// id cannot have been reused.
    group: Option<u32>,
}

impl Tree {
    pub(super) fn new(child: &tokio::process::Child) -> Tree {
        Tree { group: child.id() }
    }

    pub(super) fn kill(&mut self) {
        if let Some(g) = self.group.take() {
            kill_group(g);
        }
    }

    pub(super) fn release(&mut self) {
        self.group = None;
    }

    pub(super) fn contained(&self) -> bool {
        self.group.is_some()
    }
}

pub(super) fn kill_group(pid: u32) {
    // `kill(0)` and `kill(-1)` would reach LOW's own group or every process it may signal.
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return;
    };
    if pid <= 1 {
        return;
    }
    // SAFETY: a signal to a process group LOW started.
    unsafe {
        libc::kill(-pid, libc::SIGKILL);
    }
}
