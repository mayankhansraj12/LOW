//! Job objects: a process tree that is stopped as one, and ended with LOW.

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_LIMIT_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};

/// A job handle, closed on drop (which, with `KILL_ON_JOB_CLOSE` still set, ends the tree).
pub struct Job(HANDLE);

// SAFETY: a kernel handle; the job functions may be called from any thread.
unsafe impl Send for Job {}
// SAFETY: as above; nothing is shared but the handle's value.
unsafe impl Sync for Job {}

impl Job {
    /// A new job that ends its processes when it is closed.
    pub fn new() -> std::io::Result<Job> {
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
    pub fn limit(&self, flags: u32) -> std::io::Result<()> {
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

    /// The job's handle, for limits this type does not set itself (the readers' jail).
    pub(crate) fn raw(&self) -> HANDLE {
        self.0
    }

    /// Put a process in the job.
    ///
    /// # Safety
    ///
    /// `process` must be a valid process handle, kept open for the call.
    pub unsafe fn assign(&self, process: HANDLE) -> std::io::Result<()> {
        // SAFETY: our job handle, and the caller's valid process handle.
        if unsafe { AssignProcessToJobObject(self.0, process) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    /// End every process in the job with `code`.
    pub fn terminate(&self, code: u32) -> std::io::Result<()> {
        // SAFETY: our job handle.
        if unsafe { TerminateJobObject(self.0, code) } == 0 {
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
