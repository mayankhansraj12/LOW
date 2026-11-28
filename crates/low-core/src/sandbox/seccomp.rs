//! The minimal seccomp filter of the Landlock path (plan 4.3, O2): Landlock cannot stop
//! UDP before ABI 10, nor raw sockets ever, so with the network off this filter makes
//! `socket()` fail with `EPERM` for every family but `AF_UNIX`, and `io_uring_setup` too
//! (io_uring could open sockets without `socket()`).
//!
//! Hand-written classic BPF, x86_64 and aarch64 only:
//!
//! ```text
//! ld arch;  jne AUDIT_ARCH → kill            (a foreign ABI could reach other numbers)
//! ld nr;    jset X32 → EPERM                 (x86_64: the x32 numbering)
//!           jeq socket → check the domain
//!           jeq io_uring_setup → EPERM
//!           allow
//! domain:   ld args[0];  jeq AF_UNIX → allow;  EPERM
//! ```
//!
//! The program is plain data, so its decisions are tested on any system (below, with a
//! small interpreter); only `install` is Linux's.

// Only Linux applies it; elsewhere the tests still check it.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

/// One classic BPF instruction (`struct sock_filter`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Insn {
    pub code: u16,
    pub jt: u8,
    pub jf: u8,
    pub k: u32,
}

const LD_W_ABS: u16 = 0x20; // BPF_LD | BPF_W | BPF_ABS
const JEQ_K: u16 = 0x15; // BPF_JMP | BPF_JEQ | BPF_K
const JSET_K: u16 = 0x45; // BPF_JMP | BPF_JSET | BPF_K
const RET_K: u16 = 0x06; // BPF_RET | BPF_K

const RET_KILL_PROCESS: u32 = 0x8000_0000;
const RET_ERRNO: u32 = 0x0005_0000;
const RET_ALLOW: u32 = 0x7fff_0000;
const EPERM: u32 = 1;
const AF_UNIX: u32 = 1;
const X32_BIT: u32 = 0x4000_0000;

/// `struct seccomp_data`: `nr` at 0, `arch` at 4, `args[0]` at 16 (its low half on these
/// little-endian architectures).
const OFF_NR: u32 = 0;
const OFF_ARCH: u32 = 4;
const OFF_ARG0: u32 = 16;

/// The architectures the filter knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Arch {
    X86_64,
    Aarch64,
}

impl Arch {
    pub fn current() -> Option<Arch> {
        if cfg!(target_arch = "x86_64") {
            Some(Arch::X86_64)
        } else if cfg!(target_arch = "aarch64") {
            Some(Arch::Aarch64)
        } else {
            None
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Arch::X86_64 => "x86_64",
            Arch::Aarch64 => "aarch64",
        }
    }

    fn audit(self) -> u32 {
        match self {
            Arch::X86_64 => 0xC000_003E,
            Arch::Aarch64 => 0xC000_00B7,
        }
    }

    fn socket(self) -> u32 {
        match self {
            Arch::X86_64 => 41,
            Arch::Aarch64 => 198,
        }
    }

    /// `io_uring_setup`: the same number on both.
    fn io_uring_setup(self) -> u32 {
        425
    }
}

fn ld(off: u32) -> Insn {
    Insn {
        code: LD_W_ABS,
        jt: 0,
        jf: 0,
        k: off,
    }
}
fn jeq(k: u32, jt: u8, jf: u8) -> Insn {
    Insn {
        code: JEQ_K,
        jt,
        jf,
        k,
    }
}
fn jset(k: u32, jt: u8, jf: u8) -> Insn {
    Insn {
        code: JSET_K,
        jt,
        jf,
        k,
    }
}
fn ret(k: u32) -> Insn {
    Insn {
        code: RET_K,
        jt: 0,
        jf: 0,
        k,
    }
}

/// The filter for `arch`.
pub(crate) fn program(arch: Arch) -> Vec<Insn> {
    let mut p = vec![
        ld(OFF_ARCH),
        jeq(arch.audit(), 1, 0),
        ret(RET_KILL_PROCESS),
        ld(OFF_NR),
    ];
    if arch == Arch::X86_64 {
        // x32: refuse the whole numbering.
        p.push(jset(X32_BIT, 0, 1));
        p.push(ret(RET_ERRNO | EPERM));
    }
    p.extend([
        jeq(arch.socket(), 2, 0),
        jeq(arch.io_uring_setup(), 4, 0),
        ret(RET_ALLOW),
        // socket(domain, …)
        ld(OFF_ARG0),
        jeq(AF_UNIX, 0, 1),
        ret(RET_ALLOW),
        ret(RET_ERRNO | EPERM),
    ]);
    p
}

/// Install `prog` for this thread and what it runs. no_new_privs must already be set.
/// Async-signal-safe: one `prctl` on memory the parent made.
#[cfg(target_os = "linux")]
pub(crate) fn install(prog: &[Insn]) -> std::io::Result<()> {
    #[repr(C)]
    struct Fprog {
        len: u16,
        filter: *const Insn,
    }
    let f = Fprog {
        len: prog.len() as u16,
        filter: prog.as_ptr(),
    };
    // SAFETY: `f` points at `prog`, which lives across the call; the kernel copies it.
    let r = unsafe {
        libc::prctl(
            libc::PR_SET_SECCOMP,
            libc::SECCOMP_MODE_FILTER as libc::c_ulong,
            &f as *const Fprog as libc::c_ulong,
            0 as libc::c_ulong,
            0 as libc::c_ulong,
        )
    };
    if r == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run `prog` on (arch, nr, arg0), as the kernel would.
    fn run(prog: &[Insn], arch: u32, nr: u32, arg0: u32) -> u32 {
        let mut acc = 0u32;
        let mut pc = 0usize;
        loop {
            let i = prog[pc];
            match i.code {
                LD_W_ABS => {
                    acc = match i.k {
                        OFF_NR => nr,
                        OFF_ARCH => arch,
                        OFF_ARG0 => arg0,
                        k => panic!("load at {k}"),
                    };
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
    fn only_unix_sockets_are_made_and_io_uring_is_refused() {
        for arch in [Arch::X86_64, Arch::Aarch64] {
            let p = program(arch);
            assert!(p.len() < 20);
            let a = arch.audit();
            let eperm = RET_ERRNO | EPERM;
            assert_eq!(
                run(&p, a, arch.socket(), AF_UNIX),
                RET_ALLOW,
                "{arch:?} AF_UNIX"
            );
            for domain in [2, 10, 16, 17] {
                // AF_INET, AF_INET6, AF_NETLINK, AF_PACKET
                assert_eq!(
                    run(&p, a, arch.socket(), domain),
                    eperm,
                    "{arch:?} {domain}"
                );
            }
            assert_eq!(run(&p, a, 425, 0), eperm, "io_uring_setup");
            assert_eq!(run(&p, a, 0, 0), RET_ALLOW, "read/io_setup");
            assert_eq!(
                run(&p, a, 63, 2),
                RET_ALLOW,
                "an unrelated call with AF_INET-like args"
            );
            assert_eq!(
                run(&p, 0x4000_0003, arch.socket(), AF_UNIX),
                RET_KILL_PROCESS,
                "i386"
            );
        }
        let x = program(Arch::X86_64);
        assert_eq!(
            run(&x, Arch::X86_64.audit(), X32_BIT | 41, AF_UNIX),
            RET_ERRNO | EPERM,
            "x32"
        );
        // aarch64 has no x32: its socket is 198, and 41 is something else.
        let a = program(Arch::Aarch64);
        assert_eq!(run(&a, Arch::Aarch64.audit(), 41, 2), RET_ALLOW);
    }

    #[test]
    fn the_instruction_is_the_kernels_layout() {
        assert_eq!(std::mem::size_of::<Insn>(), 8);
        assert_eq!(std::mem::align_of::<Insn>(), 4);
    }
}
