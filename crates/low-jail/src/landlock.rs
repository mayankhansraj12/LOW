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
//! seccomp filter ([`crate::seccomp`]) refuses every socket but `AF_UNIX`.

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
pub fn handled_fs(abi: u32) -> u64 {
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
pub fn handled_net(abi: u32, network: bool) -> u64 {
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
pub fn abi() -> u32 {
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
pub struct Restriction {
    ruleset: std::os::fd::OwnedFd,
    filter: Option<Vec<crate::seccomp::Insn>>,
}

#[cfg(target_os = "linux")]
impl Restriction {
    pub fn new(policy: &crate::Policy, abi: u32) -> std::io::Result<Restriction> {
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
        use std::os::unix::ffi::OsStrExt;
        let err = std::io::Error::last_os_error;
        let filter = if policy.network {
            None
        } else {
            let Some(arch) = crate::seccomp::Arch::current() else {
                return Err(std::io::Error::other(
                    "cannot turn the network off without bubblewrap",
                ));
            };
            Some(crate::seccomp::program(arch))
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
        // The test hole a policy cannot hold (`low_core`'s `with_hole` makes the others).
        if crate::loosened() == Some("write_outside_refused") {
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
            crate::seccomp::install(f)?;
        }
        Ok(())
    }
}

/// The attached-file readers' own lock (plan-windows-shell 2.2, lane A7), far stricter than
/// the commands' ruleset above, which it leaves alone.
///
/// The reader child applies it to itself, after it has read its job and before it opens
/// the file: by then LOW's program and its libraries are loaded, so nothing needs to be
/// executed or read but the job's own two paths.
///
/// - **Landlock** handles reads and execute as well as writes: the child may read `src`,
///   read and write in `out`, read `/dev/null` and `/dev/urandom`, and nothing else. No
///   program may be started (no path allows execute). TCP bind and connect are handled
///   with no port allowed (ABI 4), and from ABI 6 abstract unix sockets and signals are
///   scoped to the child.
/// - **seccomp** ([`program`]) refuses `socket()` for every family (`AF_UNIX` too),
///   `io_uring_setup`, `execve`, `execveat` and `ptrace` with `EPERM`, on every thread
///   (`SECCOMP_FILTER_FLAG_TSYNC`).
///
/// Landlock binds the calling thread and the threads it starts later; the child calls it
/// while it has one thread (`main` calls the reader first).
pub mod reader {
    use super::{FS_MAKE_DIR, FS_MAKE_REG, FS_REFER, FS_REMOVE_DIR, FS_REMOVE_FILE};
    use super::{FS_TRUNCATE, FS_WRITE_FILE, NET_BIND_TCP, NET_CONNECT_TCP};
    use crate::seccomp::{Arch, Insn};

    // LANDLOCK_ACCESS_FS_* that the commands' ruleset leaves open.
    const FS_EXECUTE: u64 = 1 << 0;
    const FS_READ_FILE: u64 = 1 << 2;
    const FS_READ_DIR: u64 = 1 << 3;

    // LANDLOCK_SCOPE_* (ABI 6).
    const SCOPE_ABSTRACT_UNIX_SOCKET: u64 = 1 << 0;
    const SCOPE_SIGNAL: u64 = 1 << 1;

    /// Every file access this ABI can refuse: the write class, reads and execute.
    pub fn handled_fs(abi: u32) -> u64 {
        super::handled_fs(abi) | FS_EXECUTE | FS_READ_FILE | FS_READ_DIR
    }

    /// The job's folder: read it, and make, change, move and remove files and folders in
    /// it. No execute, no devices, sockets, pipes or symbolic links.
    pub fn out_access(abi: u32) -> u64 {
        handled_fs(abi)
            & (FS_READ_FILE
                | FS_READ_DIR
                | FS_WRITE_FILE
                | FS_REMOVE_DIR
                | FS_REMOVE_FILE
                | FS_MAKE_DIR
                | FS_MAKE_REG
                | FS_REFER
                | FS_TRUNCATE)
    }

    /// The one file the job reads (or, were it a folder, the folder): read only.
    pub fn src_access(is_dir: bool) -> u64 {
        if is_dir {
            FS_READ_FILE | FS_READ_DIR
        } else {
            FS_READ_FILE
        }
    }

    /// TCP refused, when the ABI knows it.
    pub fn handled_net(abi: u32) -> u64 {
        if abi >= 4 {
            NET_BIND_TCP | NET_CONNECT_TCP
        } else {
            0
        }
    }

    /// Abstract unix sockets and signals kept inside, when the ABI knows them.
    pub fn scoped(abi: u32) -> u64 {
        if abi >= 6 {
            SCOPE_ABSTRACT_UNIX_SOCKET | SCOPE_SIGNAL
        } else {
            0
        }
    }

    /// `struct landlock_ruleset_attr` with `scoped`; the size given to the kernel says
    /// how much of it the ABI reads.
    #[repr(C)]
    #[allow(dead_code)]
    struct Attr {
        handled_access_fs: u64,
        handled_access_net: u64,
        scoped: u64,
    }

    fn attr_size(abi: u32) -> usize {
        match abi {
            0..=3 => 8,
            4 | 5 => 16,
            _ => 24,
        }
    }

    /// The system calls the filter refuses, by architecture: `socket`, `io_uring_setup`,
    /// `execve`, `execveat`, `ptrace`.
    pub fn refused(arch: Arch) -> [u32; 5] {
        match arch {
            Arch::X86_64 => [41, 425, 59, 322, 101],
            Arch::Aarch64 => [198, 425, 221, 281, 117],
        }
    }

    const LD_W_ABS: u16 = 0x20;
    const JEQ_K: u16 = 0x15;
    const JSET_K: u16 = 0x45;
    const RET_K: u16 = 0x06;
    const RET_KILL_PROCESS: u32 = 0x8000_0000;
    const RET_ERRNO_EPERM: u32 = 0x0005_0001;
    const RET_ALLOW: u32 = 0x7fff_0000;
    const X32_BIT: u32 = 0x4000_0000;

    fn insn(code: u16, jt: u8, jf: u8, k: u32) -> Insn {
        Insn { code, jt, jf, k }
    }

    /// The readers' seccomp filter for `arch`:
    ///
    /// ```text
    /// ld arch;  jne AUDIT_ARCH → kill
    /// ld nr;    jset X32 → EPERM                (x86_64)
    ///           jeq each refused call → EPERM
    ///           allow
    /// EPERM
    /// ```
    pub fn program(arch: Arch) -> Vec<Insn> {
        let audit = match arch {
            Arch::X86_64 => 0xC000_003E,
            Arch::Aarch64 => 0xC000_00B7,
        };
        let mut p = vec![
            insn(LD_W_ABS, 0, 0, 4),
            insn(JEQ_K, 1, 0, audit),
            insn(RET_K, 0, 0, RET_KILL_PROCESS),
            insn(LD_W_ABS, 0, 0, 0),
        ];
        if arch == Arch::X86_64 {
            p.push(insn(JSET_K, 0, 1, X32_BIT));
            p.push(insn(RET_K, 0, 0, RET_ERRNO_EPERM));
        }
        let calls = refused(arch);
        let n = calls.len();
        for (i, nr) in calls.into_iter().enumerate() {
            // Past the remaining checks and the allow, to the refusal.
            p.push(insn(JEQ_K, (n - i) as u8, 0, nr));
        }
        p.push(insn(RET_K, 0, 0, RET_ALLOW));
        p.push(insn(RET_K, 0, 0, RET_ERRNO_EPERM));
        p
    }

    /// What [`lock`] put on the child.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Locked {
        /// The Landlock ABI applied; 0: none.
        pub abi: u32,
        /// The seccomp filter is on.
        pub seccomp: bool,
    }

    /// Lock this process to reading `src` and working in `out`: Landlock when `landlock`,
    /// the filter when `seccomp`. A part asked for that cannot be applied is an error, and
    /// the child must then stop: the parent runs the job again without the lock.
    #[cfg(target_os = "linux")]
    pub fn lock(
        src: &std::path::Path,
        out: &std::path::Path,
        landlock: bool,
        seccomp: bool,
    ) -> std::io::Result<Locked> {
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
        use std::os::unix::ffi::OsStrExt;
        let err = std::io::Error::last_os_error;
        // SAFETY: a plain prctl.
        if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } != 0 {
            return Err(err());
        }
        let mut locked = Locked {
            abi: 0,
            seccomp: false,
        };
        if landlock {
            let abi = super::abi();
            if abi == 0 {
                return Err(std::io::Error::other("this kernel has no Landlock"));
            }
            let attr = Attr {
                handled_access_fs: handled_fs(abi),
                handled_access_net: handled_net(abi),
                scoped: scoped(abi),
            };
            // SAFETY: `attr` is a valid ruleset attribute, at least `attr_size` bytes.
            let fd = unsafe {
                libc::syscall(
                    super::nr::CREATE_RULESET,
                    &attr as *const Attr,
                    attr_size(abi),
                    0u32,
                )
            };
            if fd < 0 {
                return Err(err());
            }
            // SAFETY: the kernel gave us this descriptor.
            let ruleset = unsafe { OwnedFd::from_raw_fd(fd as i32) };
            let allow =
                |path: &std::path::Path, access: u64, needed: bool| -> std::io::Result<()> {
                    let c = std::ffi::CString::new(path.as_os_str().as_bytes())
                        .map_err(|_| std::io::Error::other("a path with a NUL"))?;
                    // SAFETY: a NUL-terminated path.
                    let pfd = unsafe { libc::open(c.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
                    if pfd < 0 {
                        return if needed { Err(err()) } else { Ok(()) };
                    }
                    // SAFETY: ours to close.
                    let pfd = unsafe { OwnedFd::from_raw_fd(pfd) };
                    let rule = super::PathBeneath {
                        allowed_access: access,
                        parent_fd: pfd.as_raw_fd(),
                    };
                    // SAFETY: a valid rule for a ruleset we hold.
                    let r = unsafe {
                        libc::syscall(
                            super::nr::ADD_RULE,
                            ruleset.as_raw_fd(),
                            super::RULE_PATH_BENEATH,
                            &rule as *const super::PathBeneath,
                            0u32,
                        )
                    };
                    if r < 0 { Err(err()) } else { Ok(()) }
                };
            allow(src, src_access(src.is_dir()), true)?;
            allow(out, out_access(abi), true)?;
            for dev in ["/dev/null", "/dev/urandom"] {
                allow(std::path::Path::new(dev), FS_READ_FILE, false)?;
            }
            // SAFETY: a ruleset we hold; no_new_privs is set.
            if unsafe { libc::syscall(super::nr::RESTRICT_SELF, ruleset.as_raw_fd(), 0u32) } != 0 {
                return Err(err());
            }
            locked.abi = abi;
        }
        if seccomp {
            let Some(arch) = Arch::current() else {
                return Err(std::io::Error::other(
                    "no seccomp filter for this architecture",
                ));
            };
            let prog = program(arch);
            #[repr(C)]
            struct Fprog {
                len: u16,
                filter: *const Insn,
            }
            let f = Fprog {
                len: prog.len() as u16,
                filter: prog.as_ptr(),
            };
            // SAFETY: `f` points at `prog`, alive across the call; the kernel copies it.
            let r = unsafe {
                libc::syscall(
                    libc::SYS_seccomp,
                    libc::SECCOMP_SET_MODE_FILTER,
                    libc::SECCOMP_FILTER_FLAG_TSYNC,
                    &f as *const Fprog,
                )
            };
            match r {
                0 => locked.seccomp = true,
                r if r > 0 => {
                    return Err(std::io::Error::other(format!(
                        "thread {r} could not take the seccomp filter"
                    )));
                }
                _ => return Err(err()),
            }
        }
        Ok(locked)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Run `prog` on (arch, nr, arg0), as the kernel would.
        fn run(prog: &[Insn], arch: u32, nr: u32) -> u32 {
            let (mut acc, mut pc) = (0u32, 0usize);
            loop {
                let i = prog[pc];
                match i.code {
                    LD_W_ABS => {
                        acc = if i.k == 4 { arch } else { nr };
                        pc += 1;
                    }
                    JEQ_K => pc += 1 + if acc == i.k { i.jt } else { i.jf } as usize,
                    JSET_K => pc += 1 + if acc & i.k != 0 { i.jt } else { i.jf } as usize,
                    RET_K => return i.k,
                    c => panic!("code {c:#x}"),
                }
            }
        }

        #[test]
        fn the_filter_refuses_sockets_programs_and_tracing_only() {
            for (arch, audit) in [(Arch::X86_64, 0xC000_003E), (Arch::Aarch64, 0xC000_00B7)] {
                let p = program(arch);
                for nr in refused(arch) {
                    assert_eq!(run(&p, audit, nr), RET_ERRNO_EPERM, "{arch:?} {nr}");
                }
                // read, write, mmap, openat, clone, exit_group on either.
                for nr in [0, 1, 9, 56, 63, 64, 222, 231, 257] {
                    if !refused(arch).contains(&nr) {
                        assert_eq!(run(&p, audit, nr), RET_ALLOW, "{arch:?} {nr}");
                    }
                }
                assert_eq!(run(&p, 0x4000_0003, 11), RET_KILL_PROCESS, "i386");
            }
            let x = program(Arch::X86_64);
            assert_eq!(run(&x, 0xC000_003E, X32_BIT | 59), RET_ERRNO_EPERM, "x32");
        }

        #[test]
        fn the_ruleset_handles_reads_and_execute_and_grants_only_the_job() {
            for abi in 1..=7 {
                let h = handled_fs(abi);
                assert_eq!(
                    h & super::super::handled_fs(abi),
                    super::super::handled_fs(abi)
                );
                assert_ne!(h & FS_EXECUTE, 0);
                assert_ne!(h & FS_READ_FILE, 0);
                assert_ne!(h & FS_READ_DIR, 0);
                let out = out_access(abi);
                assert_eq!(out & FS_EXECUTE, 0, "nothing in out runs");
                assert_eq!(out & !h, 0, "only handled rights");
                assert_ne!(out & FS_MAKE_REG, 0);
                assert_eq!(out & super::super::FS_MAKE_SYM, 0);
            }
            assert_eq!(src_access(false), FS_READ_FILE);
            assert_eq!(handled_net(3), 0);
            assert_ne!(handled_net(4), 0);
            assert_eq!(scoped(5), 0);
            assert_eq!(scoped(6), 3);
            assert_eq!((attr_size(3), attr_size(4), attr_size(6)), (8, 16, 24));
            assert_eq!(std::mem::size_of::<Attr>(), 24);
        }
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
