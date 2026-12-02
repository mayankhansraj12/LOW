//! Linux fallback: Landlock, with raw system calls through `libc` (no `landlock` crate).
//!
//! Why raw calls (plan 4.3): what runs between `fork` and `exec` must be async-signal-safe,
//! and is two calls written by hand either way (`prctl(PR_SET_NO_NEW_PRIVS)` and
//! `landlock_restrict_self`), with the ruleset and its `O_PATH` descriptors made in the
//! parent; the ruleset is small and fixed; LOW wants hard requirements, not a best-effort
//! downgrade; and lanes add no dependency. The cost is owning the ABI table below.
//!
//! Handled access is the write class only, so reads stay open; each root allows all of it
//! beneath, and `/dev` allows writing files. Landlock cannot say "allow, then deny
//! beneath", so on this path the read-deny list and the read-only paths inside the roots
//! are not enforced (docs/sandbox.md says so), and `.git/hooks` stays writable.
//!
//! With the network off: ABI 4 handles TCP bind and connect with no port allowed, and the
//! seccomp filter ([`super::seccomp`]) refuses every socket but `AF_UNIX`.

// Only Linux applies it; elsewhere the tests still check it.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

/// System call numbers: the same on every architecture since they were added (5.13).
#[cfg(target_os = "linux")]
mod nr {
    pub const CREATE_RULESET: libc::c_long = 444;
    pub const ADD_RULE: libc::c_long = 445;
    pub const RESTRICT_SELF: libc::c_long = 446;
}

const CREATE_RULESET_VERSION: u32 = 1;
#[cfg(target_os = "linux")]
const RULE_PATH_BENEATH: u32 = 1;

// LANDLOCK_ACCESS_FS_*
const FS_WRITE_FILE: u64 = 1 << 1;
const FS_REMOVE_DIR: u64 = 1 << 4;
const FS_REMOVE_FILE: u64 = 1 << 5;
const FS_MAKE_CHAR: u64 = 1 << 6;
const FS_MAKE_DIR: u64 = 1 << 7;
const FS_MAKE_REG: u64 = 1 << 8;
const FS_MAKE_SOCK: u64 = 1 << 9;
const FS_MAKE_FIFO: u64 = 1 << 10;
const FS_MAKE_BLOCK: u64 = 1 << 11;
const FS_MAKE_SYM: u64 = 1 << 12;
/// ABI 2.
const FS_REFER: u64 = 1 << 13;
/// ABI 3.
const FS_TRUNCATE: u64 = 1 << 14;
/// ABI 5.
const FS_IOCTL_DEV: u64 = 1 << 15;

// LANDLOCK_ACCESS_NET_* (ABI 4)
const NET_BIND_TCP: u64 = 1 << 0;
const NET_CONNECT_TCP: u64 = 1 << 1;

/// The write class this ABI knows.
pub(crate) fn handled_fs(abi: u32) -> u64 {
    let mut a = FS_WRITE_FILE
        | FS_REMOVE_DIR
        | FS_REMOVE_FILE
        | FS_MAKE_CHAR
        | FS_MAKE_DIR
        | FS_MAKE_REG
        | FS_MAKE_SOCK
        | FS_MAKE_FIFO
        | FS_MAKE_BLOCK
        | FS_MAKE_SYM;
    if abi >= 2 {
        a |= FS_REFER;
    }
    if abi >= 3 {
        a |= FS_TRUNCATE;
    }
    if abi >= 5 {
        a |= FS_IOCTL_DEV;
    }
    a
}

/// TCP handled (so refused) when the network is off and the ABI knows it.
pub(crate) fn handled_net(abi: u32, network: bool) -> u64 {
    if abi >= 4 && !network {
        NET_BIND_TCP | NET_CONNECT_TCP
    } else {
        0
    }
}

/// `struct landlock_ruleset_attr` without `scoped` (ABI 6): the kernel takes a shorter
/// struct and fills the rest with zeroes.
#[repr(C)]
#[allow(dead_code)]
struct RulesetAttr {
    handled_access_fs: u64,
    handled_access_net: u64,
}

/// `struct landlock_path_beneath_attr`: packed, 12 bytes.
#[repr(C, packed)]
#[allow(dead_code)]
struct PathBeneath {
    allowed_access: u64,
    parent_fd: i32,
}

/// The Landlock ABI this kernel has; 0 when it has none.
pub(crate) fn abi() -> u32 {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: the version query takes no attribute.
        let r = unsafe {
            libc::syscall(
                nr::CREATE_RULESET,
                std::ptr::null::<RulesetAttr>(),
                0usize,
                CREATE_RULESET_VERSION,
            )
        };
        if r > 0 { r as u32 } else { 0 }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = CREATE_RULESET_VERSION;
        0
    }
}

/// A ruleset made in the parent, applied in each child before `exec`.
#[cfg(target_os = "linux")]
pub(crate) struct Restriction {
    ruleset: std::os::fd::OwnedFd,
    filter: Option<Vec<super::seccomp::Insn>>,
}

#[cfg(target_os = "linux")]
impl Restriction {
    pub fn new(policy: &super::Policy, abi: u32) -> std::io::Result<Restriction> {
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
        use std::os::unix::ffi::OsStrExt;
        let err = std::io::Error::last_os_error;
        let filter = if policy.network {
            None
        } else {
            let Some(arch) = super::seccomp::Arch::current() else {
                return Err(std::io::Error::other(
                    "cannot turn the network off without bubblewrap",
                ));
            };
            Some(super::seccomp::program(arch))
        };
        let fs = handled_fs(abi);
        let attr = RulesetAttr {
            handled_access_fs: fs,
            handled_access_net: handled_net(abi, policy.network),
        };
        let size = if abi >= 4 {
            std::mem::size_of::<RulesetAttr>()
        } else {
            std::mem::size_of::<u64>()
        };
        // SAFETY: `attr` is a valid ruleset attribute of `size` bytes.
        let fd =
            unsafe { libc::syscall(nr::CREATE_RULESET, &attr as *const RulesetAttr, size, 0u32) };
        if fd < 0 {
            return Err(err());
        }
        // SAFETY: the kernel gave us this descriptor (it is close-on-exec).
        let ruleset = unsafe { OwnedFd::from_raw_fd(fd as i32) };
        let beneath = |dir: &std::path::Path, allowed: u64| -> std::io::Result<()> {
            let c = std::ffi::CString::new(dir.as_os_str().as_bytes())
                .map_err(|_| std::io::Error::other("a path with a NUL"))?;
            // SAFETY: a NUL-terminated path.
            let pfd = unsafe { libc::open(c.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
            if pfd < 0 {
                // A root that is gone grants nothing.
                return Ok(());
            }
            // SAFETY: ours to close.
            let pfd = unsafe { OwnedFd::from_raw_fd(pfd) };
            let rule = PathBeneath {
                allowed_access: allowed,
                parent_fd: pfd.as_raw_fd(),
            };
            // SAFETY: a valid rule for a ruleset we hold.
            let r = unsafe {
                libc::syscall(
                    nr::ADD_RULE,
                    ruleset.as_raw_fd(),
                    RULE_PATH_BENEATH,
                    &rule as *const PathBeneath,
                    0u32,
                )
            };
            if r < 0 { Err(err()) } else { Ok(()) }
        };
        for root in &policy.roots {
            beneath(root, fs)?;
        }
        // `> /dev/null` opens with O_TRUNC; device ioctls (TIOCSTI) stay refused.
        beneath(
            std::path::Path::new("/dev"),
            fs & (FS_WRITE_FILE | FS_TRUNCATE),
        )?;
        // POSIX semaphores and shared memory (Python's multiprocessing) live here, shared
        // like /tmp; bubblewrap gives each command its own.
        beneath(std::path::Path::new("/dev/shm"), fs)?;
        // The test hole a policy cannot hold (`super::with_hole` makes the others).
        if super::loosened() == Some("write_outside_refused") {
            beneath(std::path::Path::new("/"), fs)?;
        }
        Ok(Restriction { ruleset, filter })
    }

    /// In the child, between `fork` and `exec`: no new privileges, the ruleset, then the
    /// filter. Only raw system calls on what the parent made.
    pub fn apply(&self) -> std::io::Result<()> {
        use std::os::fd::AsRawFd;
        // SAFETY: plain prctl and system calls; nothing is allocated.
        unsafe {
            if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::syscall(nr::RESTRICT_SELF, self.ruleset.as_raw_fd(), 0u32) != 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        if let Some(f) = &self.filter {
            super::seccomp::install(f)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_handled_write_class_grows_with_the_abi() {
        let v1 = handled_fs(1);
        assert_eq!(
            v1 & (1 << 0 | 1 << 2 | 1 << 3),
            0,
            "execute and reads stay open"
        );
        assert_eq!(v1 & FS_REFER, 0);
        assert_ne!(handled_fs(2) & FS_REFER, 0);
        assert_ne!(handled_fs(3) & FS_TRUNCATE, 0);
        assert_eq!(handled_fs(4) & FS_IOCTL_DEV, 0);
        assert_ne!(handled_fs(5) & FS_IOCTL_DEV, 0);
        assert_eq!(handled_net(3, false), 0, "no TCP rules before ABI 4");
        assert_eq!(handled_net(4, false), NET_BIND_TCP | NET_CONNECT_TCP);
        assert_eq!(handled_net(6, true), 0);
    }

    #[test]
    fn the_structs_have_the_kernels_layout() {
        assert_eq!(std::mem::size_of::<PathBeneath>(), 12);
        assert_eq!(std::mem::size_of::<RulesetAttr>(), 16);
    }
}
