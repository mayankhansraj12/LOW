//! LOW's own spawner: `CreateProcessW` with an extended startup info, which std and tokio
//! cannot express. Its child gets three fresh anonymous pipes (`CreatePipe`) as stdin,
//! stdout and stderr and inherits nothing else (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`); it
//! may be started in an AppContainer (`PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES`, no
//! capabilities), unable to start programs of its own
//! (`PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY`), and in a [`Job`] before it runs (it is
//! created suspended, assigned, then resumed). It has no console (`DETACHED_PROCESS`): its
//! three handles are pipes, and a console would be a second process in its job.
//!
//! std's own spawn cannot be used for such a child: it opens `NUL` for stdio it does not
//! pipe, which an AppContainer cannot (spike Q11), and it has no way to pass the
//! attributes. The restricted token's `CreateProcessAsUserW` (lane A3) is to join here.

use super::job::Job;
use super::sid::Sid;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::SECURITY_CAPABILITIES;
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DETACHED_PROCESS,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, ResumeThread,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, STARTUPINFOW, TerminateProcess,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

/// `PROCESS_CREATION_CHILD_PROCESS_RESTRICTED` (winbase.h; in `windows-sys` it is under
/// `Win32_System_WindowsProgramming`, a feature taken for this one constant otherwise).
const CHILD_PROCESS_RESTRICTED: u32 = 0x01;

/// What to start, and how.
pub struct Options<'a> {
    /// The program, by its full path (no search).
    pub exe: &'a Path,
    /// Its arguments, quoted for `CommandLineToArgvW` and the C runtime.
    pub args: &'a [String],
    /// Its whole environment.
    pub env: &'a [(OsString, OsString)],
    /// Its working directory; `None`: LOW's.
    pub dir: Option<&'a Path>,
    /// Start it in this AppContainer, with no capabilities.
    pub container: Option<&'a Sid>,
    /// It may not start programs (the child-process mitigation policy).
    pub no_children: bool,
    /// Put it in this job before it runs.
    pub job: Option<&'a Job>,
}

/// A process LOW started, by handle. Cheap to clone (the handle is shared).
#[derive(Clone, Debug)]
pub struct Process(std::sync::Arc<OwnedHandle>);

impl Process {
    /// Wait up to `timeout` (`None`: as long as it takes) for it to end. `Ok(None)`: still
    /// running; `Ok(Some(code))`: its exit code (an `NTSTATUS` such as `0xC0000142` when
    /// the system ended it).
    pub fn wait(&self, timeout: Option<Duration>) -> std::io::Result<Option<u32>> {
        let ms = timeout.map_or(INFINITE, |t| {
            u32::try_from(t.as_millis()).unwrap_or(INFINITE - 1)
        });
        let h = self.0.as_raw_handle() as HANDLE;
        // SAFETY: our process handle, open while `self` is.
        match unsafe { WaitForSingleObject(h, ms) } {
            WAIT_OBJECT_0 => {}
            WAIT_TIMEOUT => return Ok(None),
            _ => return Err(std::io::Error::last_os_error()),
        }
        let mut code = 0u32;
        // SAFETY: as above; `code` is ours.
        if unsafe { GetExitCodeProcess(h, &mut code) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Some(code))
    }

    /// End it with `code`.
    pub fn kill(&self, code: u32) -> std::io::Result<()> {
        // SAFETY: our process handle.
        if unsafe { TerminateProcess(self.0.as_raw_handle() as HANDLE, code) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
}

/// The parent's ends of the child's three pipes.
#[derive(Debug)]
pub struct Pipes {
    /// Write the child's input here; drop it to close.
    pub stdin: File,
    pub stdout: File,
    pub stderr: File,
}

/// A started child: its process and its pipes.
#[derive(Debug)]
pub struct Child {
    pub process: Process,
    pub pipes: Pipes,
}

/// Start `o.exe` with three fresh pipes, as [`Options`] says.
pub fn spawn(o: &Options<'_>) -> std::io::Result<Child> {
    let exe = super::wide(plain(o.exe))?;
    let mut line = command_line(o.exe.as_os_str(), o.args)?;
    let env = env_block(o.env)?;
    let dir = o.dir.map(|d| super::wide(plain(d))).transpose()?;

    let (stdin_child, stdin) = pipe()?;
    let (stdout, stdout_child) = pipe()?;
    let (stderr, stderr_child) = pipe()?;
    let inherited: [HANDLE; 3] = [
        stdin_child.as_raw_handle() as HANDLE,
        stdout_child.as_raw_handle() as HANDLE,
        stderr_child.as_raw_handle() as HANDLE,
    ];

    let caps = o.container.map(|sid| SECURITY_CAPABILITIES {
        AppContainerSid: sid.as_psid(),
        Capabilities: std::ptr::null_mut(),
        CapabilityCount: 0,
        Reserved: 0,
    });
    let policy: u32 = CHILD_PROCESS_RESTRICTED;
    let mut attrs = Attributes::new(1 + usize::from(caps.is_some()) + usize::from(o.no_children))?;
    // SAFETY (all three): each value outlives `attrs`' use by `CreateProcessW` below.
    unsafe {
        attrs.set(
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
            inherited.as_ptr().cast(),
            std::mem::size_of_val(&inherited),
        )?;
        if let Some(caps) = &caps {
            attrs.set(
                PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
                (caps as *const SECURITY_CAPABILITIES).cast(),
                std::mem::size_of::<SECURITY_CAPABILITIES>(),
            )?;
        }
        if o.no_children {
            attrs.set(
                PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY,
                (&raw const policy).cast(),
                std::mem::size_of::<u32>(),
            )?;
        }
    }

    let si = STARTUPINFOEXW {
        StartupInfo: STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOEXW>() as u32,
            dwFlags: STARTF_USESTDHANDLES,
            hStdInput: inherited[0],
            hStdOutput: inherited[1],
            hStdError: inherited[2],
            ..Default::default()
        },
        lpAttributeList: attrs.list(),
    };
    let mut pi = PROCESS_INFORMATION::default();
    // The child's ends are inheritable only around `CreateProcessW`, and only they are
    // inherited (the handle list). Another thread's spawn in that moment could take them
    // too; the reader of the pipes copes (it stops waiting for EOF once the child ends).
    for h in inherited {
        // SAFETY: our pipe handles.
        if unsafe { SetHandleInformation(h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    // SAFETY: NUL-terminated strings, a mutable command line, a double-NUL UTF-16
    // environment, and a startup info whose attribute list and handles are alive.
    let ok = unsafe {
        CreateProcessW(
            exe.as_ptr(),
            line.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
            CREATE_SUSPENDED
                | CREATE_UNICODE_ENVIRONMENT
                | EXTENDED_STARTUPINFO_PRESENT
                | DETACHED_PROCESS,
            env.as_ptr().cast(),
            dir.as_ref().map_or(std::ptr::null(), |d| d.as_ptr()),
            &si.StartupInfo,
            &mut pi,
        )
    };
    let started = if ok == 0 {
        let e = std::io::Error::last_os_error();
        Err(std::io::Error::new(
            e.kind(),
            format!("CreateProcessW: {e}"),
        ))
    } else {
        Ok(())
    };
    // Closed in this process whatever happened: the child holds its own copies.
    drop((stdin_child, stdout_child, stderr_child));
    drop(attrs);
    started?;
    // SAFETY: fresh handles from `CreateProcessW`, owned from here.
    let (process, thread) = unsafe {
        (
            Process(std::sync::Arc::new(OwnedHandle::from_raw_handle(
                pi.hProcess as _,
            ))),
            OwnedHandle::from_raw_handle(pi.hThread as _),
        )
    };
    if let Some(job) = o.job {
        // SAFETY: the process handle is open.
        if let Err(e) = unsafe { job.assign(process.0.as_raw_handle() as HANDLE) } {
            let _ = process.kill(1);
            return Err(e);
        }
    }
    // SAFETY: the suspended main thread's handle.
    if unsafe { ResumeThread(thread.as_raw_handle() as HANDLE) } == u32::MAX {
        let e = std::io::Error::last_os_error();
        let e = std::io::Error::new(e.kind(), format!("ResumeThread: {e}"));
        let _ = process.kill(1);
        return Err(e);
    }
    Ok(Child {
        process,
        pipes: Pipes {
            stdin: File::from(stdin),
            stdout: File::from(stdout),
            stderr: File::from(stderr),
        },
    })
}

/// An anonymous pipe, neither end inheritable: (read, write).
fn pipe() -> std::io::Result<(OwnedHandle, OwnedHandle)> {
    let mut r: HANDLE = std::ptr::null_mut();
    let mut w: HANDLE = std::ptr::null_mut();
    // SAFETY: out pointers are ours; no attributes (not inheritable), default size.
    if unsafe { CreatePipe(&mut r, &mut w, std::ptr::null(), 0) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: two fresh handles, owned from here.
    Ok(unsafe {
        (
            OwnedHandle::from_raw_handle(r as _),
            OwnedHandle::from_raw_handle(w as _),
        )
    })
}

/// A process-and-thread attribute list, deleted on drop.
struct Attributes {
    buf: Vec<usize>,
    live: bool,
}

impl Attributes {
    fn new(count: usize) -> std::io::Result<Attributes> {
        let mut size = 0usize;
        // SAFETY: the size query: no list, an out size.
        unsafe {
            InitializeProcThreadAttributeList(std::ptr::null_mut(), count as u32, 0, &mut size);
        }
        if size == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut a = Attributes {
            buf: vec![0usize; size.div_ceil(std::mem::size_of::<usize>())],
            live: false,
        };
        // SAFETY: a buffer of at least `size` bytes, aligned for pointers.
        if unsafe { InitializeProcThreadAttributeList(a.list(), count as u32, 0, &mut size) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        a.live = true;
        Ok(a)
    }

    fn list(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.buf.as_mut_ptr().cast()
    }

    /// # Safety
    ///
    /// `value` must point to `size` bytes that stay valid while the list is used.
    unsafe fn set(
        &mut self,
        attribute: u32,
        value: *const std::ffi::c_void,
        size: usize,
    ) -> std::io::Result<()> {
        let list = self.list();
        // SAFETY: an initialised list; the caller keeps `value` alive.
        let ok = unsafe {
            UpdateProcThreadAttribute(
                list,
                0,
                attribute as usize,
                value,
                size,
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        if self.live {
            let list = self.list();
            // SAFETY: initialised above, deleted once.
            unsafe { DeleteProcThreadAttributeList(list) };
        }
    }
}

/// `\\?\C:\x` as `C:\x`: `CreateProcessW` and the working directory want the plain form.
/// Other verbatim paths (`\\?\UNC\…`, long ones) are kept.
fn plain(p: &Path) -> &OsStr {
    let s = p.as_os_str();
    if let Some(rest) = s.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        let b = rest.as_bytes();
        let drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\';
        if drive && rest.len() < 248 {
            return OsStr::new(rest);
        }
    }
    s
}

/// The command line: the program quoted, then each argument quoted as the C runtime
/// and `CommandLineToArgvW` read it back.
fn command_line(exe: &OsStr, args: &[String]) -> std::io::Result<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;
    let mut v: Vec<u16> = Vec::new();
    let exe = plain(std::path::Path::new(exe));
    v.push(u16::from(b'"'));
    v.extend(exe.encode_wide());
    v.push(u16::from(b'"'));
    for a in args {
        v.push(u16::from(b' '));
        quote(a, &mut v);
    }
    if v.contains(&0) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "a NUL inside an argument",
        ));
    }
    v.push(0);
    Ok(v)
}

/// One argument, quoted when it needs it: backslashes are doubled before a quote (and
/// before the closing one), and quotes are escaped.
fn quote(arg: &str, v: &mut Vec<u16>) {
    let plain = !arg.is_empty() && !arg.contains([' ', '\t', '\n', '\u{b}', '"']);
    if plain {
        v.extend(arg.encode_utf16());
        return;
    }
    v.push(u16::from(b'"'));
    let mut slashes = 0usize;
    for c in arg.encode_utf16() {
        if c == u16::from(b'\\') {
            slashes += 1;
            continue;
        }
        let n = if c == u16::from(b'"') {
            slashes * 2 + 1
        } else {
            slashes
        };
        v.extend(std::iter::repeat_n(u16::from(b'\\'), n));
        v.push(c);
        slashes = 0;
    }
    v.extend(std::iter::repeat_n(u16::from(b'\\'), slashes * 2));
    v.push(u16::from(b'"'));
}

/// `K=V\0…\0\0`, sorted by name without case as Windows keeps it; a name met twice (in
/// any case) keeps its first value.
fn env_block(env: &[(OsString, OsString)]) -> std::io::Result<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;
    let mut vars: Vec<(String, &OsString, &OsString)> = Vec::new();
    for (k, v) in env {
        let key = k.to_string_lossy().to_uppercase();
        if k.is_empty() || k.to_string_lossy().contains('=') {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "a bad environment variable name",
            ));
        }
        if !vars.iter().any(|(seen, _, _)| *seen == key) {
            vars.push((key, k, v));
        }
    }
    vars.sort_by(|a, b| a.0.cmp(&b.0));
    let mut block = Vec::new();
    for (_, k, v) in vars {
        let start = block.len();
        block.extend(k.encode_wide());
        block.push(u16::from(b'='));
        block.extend(v.encode_wide());
        if block[start..].contains(&0) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "a NUL inside an environment variable",
            ));
        }
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    Ok(block)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(args: &[&str]) -> String {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let v = command_line(OsStr::new(r"C:\Program Files\LOW\low.exe"), &args).unwrap();
        String::from_utf16(&v[..v.len() - 1]).unwrap()
    }

    #[test]
    fn arguments_are_quoted_as_the_c_runtime_reads_them() {
        assert_eq!(line(&[]), r#""C:\Program Files\LOW\low.exe""#);
        assert_eq!(
            line(&["a", "b c", "", r#"say "hi""#, r"C:\dir\", r"x\\y"]),
            r#""C:\Program Files\LOW\low.exe" a "b c" "" "say \"hi\"" C:\dir\ x\\y"#
        );
        assert_eq!(
            line(&[r"C:\a b\"]),
            r#""C:\Program Files\LOW\low.exe" "C:\a b\\""#
        );
    }

    #[test]
    fn the_environment_is_sorted_and_named_once() {
        let env = [
            ("windir".into(), r"C:\Windows".into()),
            ("SystemRoot".into(), r"C:\Windows".into()),
            ("SYSTEMROOT".into(), "other".into()),
        ];
        let b = env_block(&env).unwrap();
        let s = String::from_utf16(&b).unwrap();
        assert_eq!(s, "SystemRoot=C:\\Windows\0windir=C:\\Windows\0\0");
        assert_eq!(env_block(&[]).unwrap(), vec![0, 0]);
    }

    #[test]
    fn verbatim_drive_paths_are_made_plain() {
        assert_eq!(plain(Path::new(r"\\?\C:\x\y")), OsStr::new(r"C:\x\y"));
        assert_eq!(
            plain(Path::new(r"\\?\UNC\server\share")),
            OsStr::new(r"\\?\UNC\server\share")
        );
        assert_eq!(plain(Path::new(r"C:\x")), OsStr::new(r"C:\x"));
    }
}
