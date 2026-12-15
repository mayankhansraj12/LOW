//! SIDs as owned values: [`Sid`], copied out of whatever the system allocated, so nothing
//! has to be freed later. The readers' AppContainer SID is one ([`super::appcontainer`]).
//! The `restricted` sandbox's SIDs (one per writable folder, derived from a secret kept in
//! `<state>\sandbox-sid.toml` and the folder's canonical path) come here too: lane A3.

use windows_sys::Win32::Foundation::{HLOCAL, LocalFree};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{CopySid, GetLengthSid, IsValidSid, PSID};

/// A SID, owned. Kept in `u32`s so it is aligned as the system wants.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Sid(Vec<u32>);

impl Sid {
    /// A copy of the SID at `psid`.
    ///
    /// # Safety
    ///
    /// `psid` must be null or point to a SID that stays valid for the call.
    pub unsafe fn copy_from(psid: PSID) -> std::io::Result<Sid> {
        // SAFETY: the caller's pointer; `IsValidSid` reads its header.
        if psid.is_null() || unsafe { IsValidSid(psid) } == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "not a valid SID",
            ));
        }
        // SAFETY: a valid SID, as checked.
        let len = unsafe { GetLengthSid(psid) };
        let mut buf = vec![0u32; (len as usize).div_ceil(4)];
        // SAFETY: `buf` has room for `len` bytes; the source is valid.
        if unsafe { CopySid(len, buf.as_mut_ptr().cast(), psid) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Sid(buf))
    }

    /// The SID as the system's functions take it. Valid while `self` is, and only read
    /// by those functions (the `*mut` is their signature's).
    pub fn as_psid(&self) -> PSID {
        self.0.as_ptr().cast_mut().cast()
    }

    /// `S-1-15-2-…`.
    pub fn string(&self) -> String {
        let mut p: windows_sys::core::PWSTR = std::ptr::null_mut();
        // SAFETY: our valid SID; the system allocates the string, freed below.
        if unsafe { ConvertSidToStringSidW(self.as_psid(), &mut p) } == 0 || p.is_null() {
            return "S-?".into();
        }
        let mut n = 0;
        // SAFETY: a NUL-terminated string the system wrote.
        while unsafe { *p.add(n) } != 0 {
            n += 1;
        }
        // SAFETY: `n` UTF-16 units, read before the string is freed.
        let s = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, n) });
        // SAFETY: allocated with `LocalAlloc` by the call above, freed once.
        unsafe {
            LocalFree(p as HLOCAL);
        }
        s
    }
}

impl std::fmt::Debug for Sid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.string())
    }
}

impl std::fmt::Display for Sid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.string())
    }
}
