//! The attached-file readers' jail on Windows: an AppContainer with no capabilities, named
//! [`READER`], in a Job object (plan-windows-shell 2.2, "Readers (A7)").
//!
//! - **The container.** [`Container::open`] makes its profile once
//!   (`CreateAppContainerProfile`; when it exists, `DeriveAppContainerSidFromAppContainerName`).
//!   The profile is needed: a process started for a container that has none fails with
//!   "file not found" (spike Q10). It is kept for later runs. No capabilities: no network
//!   (loopback included), no user profile, no registry beyond its own.
//! - **The grants.** [`spawn`] gives the container's SID read on the job's `src` and modify
//!   (inherited) on its `out`, and the [`Jailed`] it returns takes both back when it is
//!   dropped ([`super::acl`]). Nothing else is granted: the job's folders are fresh and
//!   small, so there is no tree walk.
//! - **LOW's own program** is not granted anything. The system opens a program's file with
//!   the parent's token, so the child starts from wherever LOW is installed (spike Q10: an
//!   ungranted copy, and the build output in `target\`, both ran); the DLLs it loads are the
//!   system's, which `ALL APPLICATION PACKAGES` may read.
//! - **The process** ([`super::spawn`]): `CreateProcessW` with the container in
//!   `SECURITY_CAPABILITIES`, three anonymous pipes as its only inherited handles (std's
//!   spawn fails here: it opens `NUL`, spike Q11), no console, the child-process mitigation
//!   policy, and created suspended, put in the job, then resumed.
//! - **The job**: kill on close, one active process (so no second program even if the
//!   policy did not hold), the process dies on an unhandled exception (no error dialog),
//!   and every UI limit (no clipboard, desktop, atoms, system settings or exit).
//!
//! Left out: the win32k lockdown. With it and the child-process policy together the child
//! did not start (spike Q10: `0xC0000142`, a DLL failing to initialise); which of the two
//! did it was not tried apart, and a console the child had then may have been the cause.
//! The child-process policy is kept (the job's limit stands behind it) and the win32k one
//! is left for when it can be tried on Windows by itself.

use super::acl::{self, Access, Grant};
use super::job::Job;
use super::sid::Sid;
use super::spawn::{self, Pipes, Process};
use std::ffi::OsString;
use std::path::Path;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows_sys::Win32::Security::{
    FreeSid, GetTokenInformation, PSID, TOKEN_QUERY, TokenIsAppContainer,
};
use windows_sys::Win32::System::JobObjects::{
    JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_UILIMIT_DESKTOP,
    JOB_OBJECT_UILIMIT_DISPLAYSETTINGS, JOB_OBJECT_UILIMIT_EXITWINDOWS,
    JOB_OBJECT_UILIMIT_GLOBALATOMS, JOB_OBJECT_UILIMIT_HANDLES, JOB_OBJECT_UILIMIT_READCLIPBOARD,
    JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS, JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
    JOBOBJECT_BASIC_LIMIT_INFORMATION, JOBOBJECT_BASIC_UI_RESTRICTIONS,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicUIRestrictions,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// The readers' container.
pub const READER: &str = "low.reader";

/// `HRESULT_FROM_WIN32(ERROR_ALREADY_EXISTS)`: the profile is there from an earlier run.
const ALREADY_EXISTS: i32 = 0x8007_00B7_u32 as i32;

/// An AppContainer's name and SID.
#[derive(Clone, Debug)]
pub struct Container {
    name: String,
    sid: Sid,
}

impl Container {
    /// The container `name`, its profile made if it has none.
    pub fn open(name: &str) -> std::io::Result<Container> {
        let wname = super::wide(std::ffi::OsStr::new(name))?;
        let mut psid: PSID = std::ptr::null_mut();
        // SAFETY: NUL-terminated strings, no capabilities, an out SID freed below.
        let hr = unsafe {
            CreateAppContainerProfile(
                wname.as_ptr(),
                wname.as_ptr(),
                wname.as_ptr(),
                std::ptr::null(),
                0,
                &mut psid,
            )
        };
        if hr == ALREADY_EXISTS {
            // SAFETY: as above.
            let hr =
                unsafe { DeriveAppContainerSidFromAppContainerName(wname.as_ptr(), &mut psid) };
            if hr < 0 {
                return Err(hresult("DeriveAppContainerSidFromAppContainerName", hr));
            }
        } else if hr < 0 {
            return Err(hresult("CreateAppContainerProfile", hr));
        }
        // SAFETY: the SID the call returned, valid until freed just after.
        let sid = unsafe { Sid::copy_from(psid) };
        // SAFETY: allocated by the call above (`FreeSid` is how both are freed).
        unsafe {
            FreeSid(psid);
        }
        Ok(Container {
            name: name.to_string(),
            sid: sid?,
        })
    }

    /// Its name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Its SID (`S-1-15-2-…`).
    pub fn sid(&self) -> &Sid {
        &self.sid
    }
}

fn hresult(call: &str, hr: i32) -> std::io::Error {
    // A Win32 error wrapped in an HRESULT says itself best as that error.
    if (hr as u32) & 0xFFFF_0000 == 0x8007_0000 {
        let e = std::io::Error::from_raw_os_error((hr as u32 & 0xFFFF) as i32);
        return std::io::Error::new(e.kind(), format!("{call}: {e}"));
    }
    std::io::Error::other(format!("{call}: HRESULT {:#010x}", hr as u32))
}

/// Whether this process runs in an AppContainer: the jailed child checks it of itself.
pub fn inside() -> std::io::Result<bool> {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: our own process's pseudo-handle; an out handle closed below.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut is = 0u32;
    let mut len = 0u32;
    // SAFETY: the token is open; the class's value is a DWORD.
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenIsAppContainer,
            (&raw mut is).cast(),
            std::mem::size_of::<u32>() as u32,
            &mut len,
        )
    };
    let e = std::io::Error::last_os_error();
    // SAFETY: opened above, closed once.
    unsafe {
        CloseHandle(token);
    }
    if ok == 0 {
        return Err(e);
    }
    Ok(is != 0)
}

/// What to run in the container.
pub struct Request<'a> {
    /// The program (LOW's own, in its reader mode).
    pub exe: &'a Path,
    pub args: &'a [String],
    /// Its whole environment.
    pub env: &'a [(OsString, OsString)],
    /// The one file it may read.
    pub read: &'a Path,
    /// The folder it may work in, and its working directory.
    pub work: &'a Path,
}

/// A child running in the container. Dropping it ends the child (the job is closed) and
/// then takes the grants back.
pub struct Jailed {
    process: Process,
    pipes: Option<Pipes>,
    // Fields drop in this order: the job (and with it the child) before the grants.
    job: Job,
    _grants: Vec<Grant>,
}

impl Jailed {
    /// The child's process.
    pub fn process(&self) -> &Process {
        &self.process
    }

    /// The parent's ends of its stdin, stdout and stderr, once.
    pub fn take_pipes(&mut self) -> Option<Pipes> {
        self.pipes.take()
    }

    /// End the child now.
    pub fn terminate(&self) {
        let _ = self.job.terminate(1);
    }
}

/// Start `r` in `container`: grants, job, then the process (see the module).
pub fn spawn(container: &Container, r: &Request<'_>) -> std::io::Result<Jailed> {
    let context = |what: &str, p: &Path, e: std::io::Error| {
        std::io::Error::new(e.kind(), format!("{what} {}: {e}", p.display()))
    };
    let grants = vec![
        acl::grant(r.read, &container.sid, Access::Read)
            .map_err(|e| context("granting the reader read on", r.read, e))?,
        acl::grant(r.work, &container.sid, Access::Modify)
            .map_err(|e| context("granting the reader its folder", r.work, e))?,
    ];
    let named = |what: &'static str| {
        move |e: std::io::Error| std::io::Error::new(e.kind(), format!("{what}: {e}"))
    };
    let job = Job::new().map_err(named("making its job"))?;
    limit(&job).map_err(named("limiting its job"))?;
    let child = spawn::spawn(&spawn::Options {
        exe: r.exe,
        args: r.args,
        env: r.env,
        dir: Some(r.work),
        container: Some(&container.sid),
        no_children: true,
        job: Some(&job),
    })
    .map_err(named("starting it"))?;
    Ok(Jailed {
        process: child.process,
        pipes: Some(child.pipes),
        job,
        _grants: grants,
    })
}

/// The readers' job limits, on top of [`Job::new`]'s kill-on-close.
fn limit(job: &Job) -> std::io::Result<()> {
    let info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
        BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION {
            LimitFlags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
                | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
            ActiveProcessLimit: 1,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: our job; the struct this class takes, with its size.
    let ok = unsafe {
        SetInformationJobObject(
            job.raw(),
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS {
        UIRestrictionsClass: JOB_OBJECT_UILIMIT_DESKTOP
            | JOB_OBJECT_UILIMIT_DISPLAYSETTINGS
            | JOB_OBJECT_UILIMIT_EXITWINDOWS
            | JOB_OBJECT_UILIMIT_GLOBALATOMS
            | JOB_OBJECT_UILIMIT_HANDLES
            | JOB_OBJECT_UILIMIT_READCLIPBOARD
            | JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS
            | JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
    };
    // SAFETY: as above.
    let ok = unsafe {
        SetInformationJobObject(
            job.raw(),
            JobObjectBasicUIRestrictions,
            (&raw const ui).cast(),
            std::mem::size_of::<JOBOBJECT_BASIC_UI_RESTRICTIONS>() as u32,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}
