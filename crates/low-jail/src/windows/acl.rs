//! Allow ACEs for a SID on one file or folder, held for as long as a [`Grant`] lives: the
//! readers' AppContainer gets read on its job's `src` and modify on its `out`, and loses
//! both when the job ends.
//!
//! One explicit ACE is added with `SetEntriesInAclW` and `SetNamedSecurityInfoW` (which
//! carries an inheritable one down to what the folder already holds), and removed the same
//! way (`REVOKE_ACCESS` takes out every explicit ACE of that SID, and the inherited copies
//! follow). Grants are counted by path and SID in this process, so two jobs that share a
//! path do not take each other's access away.
//!
//! The `restricted` sandbox's per-folder grants, deny ACEs and "Remove the sandbox's access
//! from this folder" come here too: lane A3.

use super::sid::Sid;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HLOCAL, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ACCESS_MODE, EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, NO_MULTIPLE_TRUSTEE,
    REVOKE_ACCESS, SE_FILE_OBJECT, SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID,
    TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows_sys::Win32::Security::{
    ACE_FLAGS, ACL, DACL_SECURITY_INFORMATION, NO_INHERITANCE, PSECURITY_DESCRIPTOR,
    SUB_CONTAINERS_AND_OBJECTS_INHERIT,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
};

/// What a [`Grant`] allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Read the file (or list the folder), nothing inherited.
    Read,
    /// Read, write, create and delete in the folder, inherited by everything in it.
    Modify,
}

impl Access {
    fn mask(self) -> u32 {
        match self {
            Access::Read => FILE_GENERIC_READ,
            Access::Modify => {
                FILE_GENERIC_READ | FILE_GENERIC_WRITE | FILE_GENERIC_EXECUTE | DELETE
            }
        }
    }

    fn inheritance(self) -> ACE_FLAGS {
        match self {
            Access::Read => NO_INHERITANCE,
            Access::Modify => SUB_CONTAINERS_AND_OBJECTS_INHERIT,
        }
    }
}

/// An allow ACE for a SID on a path; revoked on drop (when it is the last grant for that
/// path and SID in this process).
#[derive(Debug)]
pub struct Grant {
    path: PathBuf,
    sid: Sid,
}

/// The grants this process holds: path, SID, how many.
static HELD: Mutex<Vec<(PathBuf, Sid, usize)>> = Mutex::new(Vec::new());

/// Give `sid` `access` on `path` until the [`Grant`] is dropped.
pub fn grant(path: &Path, sid: &Sid, access: Access) -> std::io::Result<Grant> {
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    // Applied every time: a second grant of another kind adds its rights to the ACE.
    set(path, sid, GRANT_ACCESS, access.mask(), access.inheritance())?;
    match held.iter_mut().find(|(p, s, _)| p == path && s == sid) {
        Some((_, _, n)) => *n += 1,
        None => held.push((path.to_path_buf(), sid.clone(), 1)),
    }
    Ok(Grant {
        path: path.to_path_buf(),
        sid: sid.clone(),
    })
}

impl Grant {
    /// The path it is on.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Grant {
    fn drop(&mut self) {
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        let Some(i) = held
            .iter()
            .position(|(p, s, _)| *p == self.path && *s == self.sid)
        else {
            return;
        };
        held[i].2 -= 1;
        if held[i].2 == 0 {
            held.swap_remove(i);
            // Nothing to do if it fails (the path is gone with its ACL, most often).
            let _ = set(&self.path, &self.sid, REVOKE_ACCESS, 0, NO_INHERITANCE);
        }
    }
}

/// Frees what the security functions allocated.
struct Local(HLOCAL);

impl Drop for Local {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: allocated by the system with `LocalAlloc`, freed once.
            unsafe {
                LocalFree(self.0);
            }
        }
    }
}

/// Apply one `EXPLICIT_ACCESS` entry for `sid` to `path`'s DACL.
fn set(
    path: &Path,
    sid: &Sid,
    mode: ACCESS_MODE,
    mask: u32,
    inheritance: ACE_FLAGS,
) -> std::io::Result<()> {
    let name = super::wide(path.as_os_str())?;
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: a NUL-terminated path; the out pointers are ours; `sd` owns `dacl`.
    let e = unsafe {
        GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut dacl,
            std::ptr::null_mut(),
            &mut sd,
        )
    };
    if e != ERROR_SUCCESS {
        return Err(std::io::Error::from_raw_os_error(e as i32));
    }
    let _sd = Local(sd);
    if dacl.is_null() {
        // A NULL DACL lets everyone in already; adding an ACE would make one that shuts
        // everyone else out.
        return Ok(());
    }
    let entry = EXPLICIT_ACCESS_W {
        grfAccessPermissions: mask,
        grfAccessMode: mode,
        grfInheritance: inheritance,
        Trustee: TRUSTEE_W {
            pMultipleTrustee: std::ptr::null_mut(),
            MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_UNKNOWN,
            ptstrName: sid.as_psid().cast(),
        },
    };
    let mut new: *mut ACL = std::ptr::null_mut();
    // SAFETY: one entry whose SID outlives the call; `dacl` is valid while `sd` is.
    let e = unsafe { SetEntriesInAclW(1, &entry, dacl, &mut new) };
    if e != ERROR_SUCCESS {
        return Err(std::io::Error::from_raw_os_error(e as i32));
    }
    let _new = Local(new.cast());
    // SAFETY: the path as above, and the ACL just made. Only the DACL is set: the
    // inheritance of what was there is kept, and inheritable ACEs reach the children.
    let e = unsafe {
        SetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            new,
            std::ptr::null(),
        )
    };
    if e != ERROR_SUCCESS {
        return Err(std::io::Error::from_raw_os_error(e as i32));
    }
    Ok(())
}
