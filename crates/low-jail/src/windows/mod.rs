//! Windows: a Job object per process tree ([`job`]), LOW's own spawner ([`spawn`]), owned
//! SIDs ([`sid`]) and ACL grants ([`acl`]), and the readers' AppContainer
//! ([`appcontainer`], plan-windows-shell 2.2). The restricted token ([`token`]) is not a
//! command sandbox: that was dropped after the check on real Windows, and commands run in
//! a Job object only.

pub mod acl;
pub mod appcontainer;
pub mod job;
pub mod sid;
pub mod spawn;
pub mod token;

/// `s` as a NUL-terminated UTF-16 string; one with a NUL inside is refused.
pub(crate) fn wide(s: &std::ffi::OsStr) -> std::io::Result<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;
    let mut v: Vec<u16> = s.encode_wide().collect();
    if v.contains(&0) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "a NUL inside a string for Windows",
        ));
    }
    v.push(0);
    Ok(v)
}
