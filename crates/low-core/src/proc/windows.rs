//! Windows: a Job object per command, and no shared console.

use std::os::windows::process::CommandExt;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_LIMIT_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW};

const FLAGS: u32 = CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP;

pub(super) fn prepare(cmd: &mut tokio::process::Command) {
    cmd.creation_flags(FLAGS);
}

/// A job handle, closed on drop (which, with `KILL_ON_JOB_CLOSE` still set, ends the tree).
struct Job(HANDLE);

// SAFETY: a kernel handle; the job functions may be called from any thread.
unsafe impl Send for Job {}
// SAFETY: as above; nothing is shared but the handle's value.
unsafe impl Sync for Job {}

impl Job {
    fn new() -> std::io::Result<Job> {
        // SAFETY: no attributes, no name; the handle is checked.
        let h = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if h.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let job = Job(h);
        job.limit(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)?;
        Ok(job)
    }

    /// Set the job's limit flags (0: none).
    fn limit(&self, flags: u32) -> std::io::Result<()> {
        let info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
            BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION {
                LimitFlags: flags,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: `info` is the struct this class takes, with its size.
        let ok = unsafe {
            SetInformationJobObject(
                self.0,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and closed once.
        unsafe {
            CloseHandle(self.0);
        }
    }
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
            // SAFETY: both handles are valid; the child is not reaped while we hold it.
            if unsafe { AssignProcessToJobObject(job.0, process) } == 0 {
                return Err(std::io::Error::last_os_error());
            }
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
            // SAFETY: our job handle.
            if unsafe { TerminateJobObject(job.0, 1) } != 0 {
                return;
            }
            tracing::debug!(
                "terminating a command's job failed ({}); falling back to taskkill /T",
                std::io::Error::last_os_error()
            );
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
