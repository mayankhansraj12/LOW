//! Windows: a Job object per command, and no shared console.

use low_jail::windows::job::Job;
use std::os::windows::process::CommandExt;
use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW};

const FLAGS: u32 = CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP;

pub(super) fn prepare(cmd: &mut tokio::process::Command) {
    cmd.creation_flags(FLAGS);
}

pub(super) struct Tree {
    job: Option<Job>,
    /// The shell's pid, for `taskkill /T` when there is no job.
    pid: Option<u32>,
}

impl Tree {
    pub(super) fn new(child: &tokio::process::Child) -> Tree {
        let pid = child.id();
        let Some(process) = child.raw_handle() else {
            // Already ended and reaped: nothing to hold.
            return Tree {
                job: None,
                pid: None,
            };
        };
        let job = Job::new().and_then(|job| {
            // SAFETY: the child's handle is valid; it is not reaped while we hold it.
            unsafe { job.assign(process) }?;
            Ok(job)
        });
        match job {
            Ok(job) => Tree {
                job: Some(job),
                pid,
            },
            Err(e) => {
                tracing::debug!(
                    "a command is not in a job ({e}); stopping it falls back to taskkill /T"
                );
                Tree { job: None, pid }
            }
        }
    }

    pub(super) fn kill(&mut self) {
        let pid = self.pid.take();
        if let Some(job) = self.job.take() {
            match job.terminate(1) {
                Ok(()) => return,
                Err(e) => tracing::debug!(
                    "terminating a command's job failed ({e}); falling back to taskkill /T"
                ),
            }
        }
        if let Some(pid) = pid {
            kill_group(pid);
        }
    }

    pub(super) fn release(&mut self) {
        self.pid = None;
        if let Some(job) = self.job.take() {
            // Closing the job must not end what the command left running.
            if let Err(e) = job.limit(0) {
                tracing::debug!("a command's job keeps KILL_ON_JOB_CLOSE ({e})");
            }
        }
    }

    pub(super) fn contained(&self) -> bool {
        self.job.is_some()
    }
}

/// The tree of `pid` by its parent links. Blocks while `taskkill` runs (well under a second).
pub(super) fn kill_group(pid: u32) {
    let _ = std::process::Command::new("taskkill")
        .args(["/F", "/T", "/PID", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(FLAGS)
        .status();
}
