//! Process trees. A command LOW runs (a `bash` call, a hook) starts a tree: its shell and
//! whatever the shell starts. A timeout, an interrupt or the end of the session stops the
//! whole tree, not only the shell.
//!
//! - **Unix.** The command leads its own process group (`process_group(0)`); stopping it is
//!   `SIGKILL` to the group, then the shell is reaped (orphaned descendants go to init). A
//!   descendant that leaves the group on purpose (`setsid`, a daemon) is out of reach, as it
//!   is for a terminal's Ctrl+C.
//! - **Windows.** The command starts with `CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP`: it
//!   gets no console window and does not share the console LOW runs in (so it cannot reach
//!   that terminal, nor get its Ctrl+C); its pipes are unaffected. Right after it starts it
//!   is put in a Job object with `KILL_ON_JOB_CLOSE`: stopping it is `TerminateJobObject`,
//!   and LOW's own end (even a crash) closes the job and ends the tree. std and tokio cannot
//!   start a process suspended and resume it, so there is a small race: what the shell
//!   starts in the moment between `CreateProcess` returning and the assignment is outside
//!   the job. `cmd.exe` takes milliseconds to read its command line before it starts
//!   anything, far longer than the assignment. When the assignment fails (a job that allows
//!   no nesting, before Windows 8), the tree is stopped with `taskkill /T`, which walks the
//!   parent links, and a debug log says so.
//!
//! A command that ends on its own is [released](Tree::release): what it left running in
//! the background keeps running, on every OS.

mod decode;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use self::unix as imp;
#[cfg(windows)]
use self::windows as imp;

pub use decode::Utf8Stream;

/// `cmd`'s flags before the command: `/D` skips the AutoRun commands in the registry, `/S`
/// with the quotes [`shell_arg`] adds runs the command exactly as written, `/C` runs it and
/// ends.
pub const CMD_FLAGS: &[&str] = &["/D", "/S", "/C"];

/// Append the command text, after the shell and its flags. On Windows it goes as it is,
/// in one pair of quotes `cmd /S` takes off: quoted as a C program's argument, a command's
/// own quotes would reach `cmd` as `\"`.
pub fn shell_arg(cmd: &mut tokio::process::Command, command: &str) {
    #[cfg(windows)]
    cmd.raw_arg(format!("\"{command}\""));
    #[cfg(not(windows))]
    cmd.arg(command);
}

/// Set a command up so its tree can be stopped as one: its own process group on unix; no
/// console and its own process group on Windows. Call [`Tree::new`] right after it starts.
pub fn prepare(cmd: &mut tokio::process::Command) {
    imp::prepare(cmd);
}

/// Start `cmd` as a tree that can be stopped as one: [`prepare`], spawn, [`Tree::new`].
pub fn spawn(cmd: &mut tokio::process::Command) -> std::io::Result<(tokio::process::Child, Tree)> {
    prepare(cmd);
    let child = cmd.spawn()?;
    let tree = Tree::new(&child);
    Ok((child, tree))
}

/// A started command's tree. Dropped while armed (the call was dropped, the session
/// closed) it is killed; [`release`](Tree::release) it when the command ended on its own.
pub struct Tree {
    inner: imp::Tree,
    armed: bool,
}

impl Tree {
    /// The tree of a command just started from a [`prepare`]d command.
    pub fn new(child: &tokio::process::Child) -> Tree {
        Tree {
            inner: imp::Tree::new(child),
            armed: true,
        }
    }

    /// Stop the command and all it started. Reap the child afterwards (`child.kill()`).
    pub fn kill(&mut self) {
        if std::mem::take(&mut self.armed) {
            self.inner.kill();
        }
    }

    /// The command ended on its own: leave alone what it left running.
    pub fn release(mut self) {
        self.armed = false;
        self.inner.release();
    }

    /// Whether the whole tree is held: a process group on unix, a Job object on Windows
    /// (false when the assignment failed and stopping falls back to `taskkill /T`).
    pub fn contained(&self) -> bool {
        self.inner.contained()
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Kill the tree of `pid`, a process started in its own group ([`prepare`], or
/// `process_group(0)` on a std command): its group on unix, `taskkill /T` on Windows.
pub fn kill_group(pid: u32) {
    imp::kill_group(pid);
}
