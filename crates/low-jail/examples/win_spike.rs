//! The Windows spike of plan-windows-shell (lane SPIKE): it answers the 13 questions of
//! section 5.1 on a real Windows host before the `restricted` command sandbox (lane A3) and
//! the readers' AppContainer (lane A7) are built.
//!
//! Run it on Windows with `cargo run -p low-jail --example win_spike --release`. Each check
//! prints one line, `[Qnn] PASS|FAIL|INFO|SKIP id: detail`, and a summary table ends the run:
//!
//! - PASS: the property LOW relies on holds (a write is refused, a tool works).
//! - FAIL: it does not; the detail says what happened.
//! - INFO: a measurement or an answer that is neither (a timing, a token's contents).
//! - SKIP: the check could not run here (a tool is missing, a launcher did not work).
//!
//! It writes only under `%TEMP%\low-spike-*` and removes what it made. Outside it, it
//! creates and deletes uniquely named scheduled tasks and BITS jobs (the escape checks) and
//! one session-only generic credential (the Credential Manager check). `LOW_SPIKE_WALK`
//! sets the sizes of the ACL-walk trees (default `50000,200000`; `0` skips the walk).
//!
//! On other systems it prints "Windows only" and exits.

#[cfg(not(windows))]
fn main() {
    println!("win_spike: Windows only");
}

#[cfg(windows)]
fn main() {
    win::main();
}

#[cfg(windows)]
mod win {
    use std::collections::BTreeMap;
    use std::ffi::{OsStr, c_void};
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, Read, Write};
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::ptr::{addr_of, null, null_mut};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use windows_sys::Win32::Foundation::{
        CloseHandle, FreeLibrary, HANDLE, HANDLE_FLAG_INHERIT, HLOCAL, INVALID_HANDLE_VALUE,
        LocalFree, SetHandleInformation, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertSidToStringSidW,
        ConvertStringSidToSidW, DENY_ACCESS, EXPLICIT_ACCESS_W, GRANT_ACCESS,
        GetNamedSecurityInfoW, NO_MULTIPLE_TRUSTEE, REVOKE_ACCESS, SDDL_REVISION_1, SE_FILE_OBJECT,
        SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
    };
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_SESSION, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredEnumerateW,
        CredFree, CredReadW, CredWriteW,
    };
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };
    use windows_sys::Win32::Security::Isolation::{
        CreateAppContainerProfile, DeleteAppContainerProfile,
        DeriveAppContainerSidFromAppContainerName,
    };
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_REVISION, AddAccessAllowedAce,
        CreateRestrictedToken, DACL_SECURITY_INFORMATION, DISABLE_MAX_PRIVILEGE, DuplicateTokenEx,
        EqualSid, FreeSid, GetAce, GetLengthSid, GetSidSubAuthority, GetSidSubAuthorityCount,
        GetTokenInformation, InitializeAcl, IsTokenRestricted, LUA_TOKEN, LUID_AND_ATTRIBUTES,
        LookupPrivilegeNameW, PSECURITY_DESCRIPTOR, PSID, SE_PRIVILEGE_ENABLED,
        SECURITY_ATTRIBUTES, SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES,
        SUB_CONTAINERS_AND_OBJECTS_INHERIT, SecurityImpersonation, SetTokenInformation,
        TOKEN_ALL_ACCESS, TOKEN_DEFAULT_DACL, TOKEN_GROUPS, TOKEN_INFORMATION_CLASS,
        TOKEN_MANDATORY_LABEL, TOKEN_PRIVILEGES, TOKEN_QUERY, TOKEN_USER, TokenDefaultDacl,
        TokenElevation, TokenElevationType, TokenGroups, TokenIntegrityLevel, TokenIsAppContainer,
        TokenPrimary, TokenPrivileges, TokenRestrictedSids, TokenUser, WRITE_RESTRICTED,
    };
    use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
    use windows_sys::Win32::System::JobObjects::{
        CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
        JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    use windows_sys::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    use windows_sys::Win32::System::Pipes::{CreateNamedPipeW, CreatePipe, PIPE_TYPE_BYTE};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_CREATE_SUB_KEY, KEY_READ, KEY_SET_VALUE, RegCloseKey,
        RegOpenKeyExW,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW,
        CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, CreateProcessW,
        DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess,
        GetExitCodeProcess, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
        OpenProcess, OpenProcessToken, PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY,
        PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST,
        PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
        PROCESS_CREATE_THREAD, PROCESS_DUP_HANDLE, PROCESS_INFORMATION, PROCESS_TERMINATE,
        PROCESS_VM_OPERATION, PROCESS_VM_WRITE, STARTF_USESTDHANDLES, STARTUPINFOEXW,
        TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
    };

    // ---- Constants from winnt.h that live in features the example does not need -------

    /// `SE_GROUP_ENABLED`.
    const GROUP_ENABLED: u32 = 0x0000_0004;
    /// `SE_GROUP_USE_FOR_DENY_ONLY`.
    const GROUP_DENY_ONLY: u32 = 0x0000_0010;
    /// `SE_GROUP_INTEGRITY`.
    const GROUP_INTEGRITY: u32 = 0x0000_0020;
    /// `SE_GROUP_LOGON_ID`.
    const GROUP_LOGON_ID: u32 = 0xC000_0000;
    /// `PROCESS_CREATION_CHILD_PROCESS_RESTRICTED`.
    const CHILD_PROCESS_RESTRICTED: u32 = 0x1;
    /// `PROCESS_CREATION_MITIGATION_POLICY_WIN32K_SYSTEM_CALL_DISABLE_ALWAYS_ON`.
    const WIN32K_DISABLE: u64 = 1 << 28;
    /// `GENERIC_ALL`.
    const GENERIC_ALL: u32 = 0x1000_0000;
    const DELETE: u32 = 0x0001_0000;
    const WRITE_DAC: u32 = 0x0004_0000;
    const WRITE_OWNER: u32 = 0x0008_0000;
    const FILE_WRITE_DATA: u32 = 0x0002;
    const FILE_ADD_FILE: u32 = 0x0002;
    const FILE_APPEND_DATA: u32 = 0x0004;
    const FILE_ADD_SUBDIRECTORY: u32 = 0x0004;
    const FILE_WRITE_EA: u32 = 0x0010;
    const FILE_DELETE_CHILD: u32 = 0x0040;
    const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    /// `FILE_ALL_ACCESS` without `WRITE_DAC` and `WRITE_OWNER`: the folder grant (2.2 step 2).
    const GRANT_RW: u32 = 0x001F_01FF & !(WRITE_DAC | WRITE_OWNER);
    /// The protected paths' deny (2.2 step 3): write, delete and the ACL rights.
    const PROTECT_DENY: u32 = FILE_WRITE_DATA
        | FILE_APPEND_DATA
        | FILE_WRITE_EA
        | FILE_WRITE_ATTRIBUTES
        | FILE_DELETE_CHILD
        | DELETE
        | WRITE_DAC
        | WRITE_OWNER;
    /// `FILE_GENERIC_READ | FILE_GENERIC_EXECUTE`.
    const READ_EXEC: u32 = 0x0012_00A9;
    /// `FILE_GENERIC_READ`.
    const READ_ONLY: u32 = 0x0012_0089;
    /// Read, write, execute and delete ("Modify").
    const MODIFY: u32 = 0x0013_01BF;
    /// No inheritance (`NO_INHERITANCE`).
    const THIS_ONLY: u32 = 0;
    const MEDIUM_RID: u32 = 0x2000;
    const SECRET: &[u8] = b"low-spike-secret";

    const TITLES: [&str; 14] = [
        "environment",
        "restricting SIDs a write-restricted token needs",
        "deny ACE on a restricting SID (protected paths)",
        "escape through Explorer, Task Scheduler, WMI, BITS",
        "CreateProcessAsUserW: no privilege, handle and job lists",
        "LUA_TOKEN and integrity when elevated",
        "first ACL walk",
        "Git Bash (MSYS) under the token",
        "PowerShell 5.1 and 7 under the token",
        "Credential Manager and DPAPI under the token",
        "AppContainer for the readers",
        "pipes and libuv under AppContainer",
        "tools that leave the job",
        "Path::starts_with and case",
    ];

    // ---- Records --------------------------------------------------------------------

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum V {
        Pass,
        Fail,
        Info,
        Skip,
    }

    impl V {
        fn word(self) -> &'static str {
            match self {
                V::Pass => "PASS",
                V::Fail => "FAIL",
                V::Info => "INFO",
                V::Skip => "SKIP",
            }
        }
    }

    struct Rec {
        q: u8,
        id: String,
        v: V,
        detail: String,
    }

    static RECS: Mutex<Vec<Rec>> = Mutex::new(Vec::new());
    type Cleanup = Box<dyn FnOnce() + Send>;
    static CLEANUP: Mutex<Vec<Cleanup>> = Mutex::new(Vec::new());
    static HTTP_HITS: AtomicUsize = AtomicUsize::new(0);

    fn rec(q: u8, id: impl Into<String>, v: V, detail: impl AsRef<str>) {
        let id = id.into();
        let detail = clean(detail.as_ref(), 1500);
        println!("[Q{q:02}] {} {id}: {detail}", v.word());
        RECS.lock().unwrap().push(Rec { q, id, v, detail });
    }

    fn on_cleanup(f: impl FnOnce() + Send + 'static) {
        CLEANUP.lock().unwrap().push(Box::new(f));
    }

    /// Run one experiment; a panic is recorded, not fatal.
    fn guard(q: u8, name: &str, f: impl FnOnce()) {
        if let Err(p) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
            let msg = p
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_default();
            rec(q, format!("{name}.panicked"), V::Fail, msg);
        }
    }

    // ---- Small helpers --------------------------------------------------------------

    fn clean(s: &str, max: usize) -> String {
        let mut out = String::new();
        let mut space = false;
        for c in s.chars() {
            if c.is_control() || c == '\t' {
                if !space {
                    out.push(' ');
                }
                space = true;
            } else {
                out.push(c);
                space = c == ' ';
            }
        }
        let out = out.trim().to_string();
        if out.chars().count() > max {
            let cut: String = out.chars().take(max).collect();
            format!("{cut}...")
        } else {
            out
        }
    }

    fn tail(s: &str, max: usize) -> String {
        let s = clean(s, usize::MAX);
        let n = s.chars().count();
        if n > max {
            let t: String = s.chars().skip(n - max).collect();
            format!("...{t}")
        } else {
            s
        }
    }

    fn w(s: impl AsRef<OsStr>) -> Vec<u16> {
        s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
    }

    fn from_w(p: *const u16) -> String {
        if p.is_null() {
            return String::new();
        }
        let mut n = 0;
        // SAFETY: `p` is a NUL-terminated string from the system.
        unsafe {
            while *p.add(n) != 0 {
                n += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
        }
    }

    fn rand64() -> u64 {
        use std::hash::{BuildHasher, Hasher};
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        );
        h.write_u32(std::process::id());
        h.finish()
    }

    fn ioe(e: &io::Error) -> String {
        match e.raw_os_error() {
            Some(c) => format!("os {c}: {}", clean(&e.to_string(), 200)),
            None => clean(&e.to_string(), 300),
        }
    }

    fn oserr(what: &str) -> String {
        format!("{what}: {}", ioe(&io::Error::last_os_error()))
    }

    fn werr(code: u32) -> io::Error {
        io::Error::from_raw_os_error(code as i32)
    }

    fn custom(s: impl Into<String>) -> io::Error {
        io::Error::other(s.into())
    }

    /// One argument, quoted the way `CommandLineToArgvW` and the MSVC runtime read it.
    fn quote(a: &str) -> String {
        if !a.is_empty() && !a.contains([' ', '\t', '"']) {
            return a.to_string();
        }
        let mut s = String::from("\"");
        let mut bs = 0;
        for c in a.chars() {
            match c {
                '\\' => bs += 1,
                '"' => {
                    s.push_str(&"\\".repeat(bs * 2 + 1));
                    s.push('"');
                    bs = 0;
                }
                _ => {
                    s.push_str(&"\\".repeat(bs));
                    bs = 0;
                    s.push(c);
                }
            }
        }
        s.push_str(&"\\".repeat(bs * 2));
        s.push('"');
        s
    }

    /// A path for a command line read by cmd, schtasks or a COM call: quoted only when needed.
    fn qpath(p: &Path) -> String {
        let s = p.display().to_string();
        if s.contains(' ') {
            format!("\"{s}\"")
        } else {
            s
        }
    }

    fn sysroot() -> PathBuf {
        PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()))
    }

    fn cmd_exe() -> PathBuf {
        sysroot().join("System32").join("cmd.exe")
    }

    fn kv(args: &[String]) -> BTreeMap<String, String> {
        args.iter()
            .filter_map(|a| a.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    // ---- Running a program with std (the child's own commands, the baselines) --------

    struct Out {
        code: Option<i32>,
        text: String,
        err: Option<String>,
        ms: u128,
        timed_out: bool,
    }

    impl Out {
        fn summary(&self, max: usize) -> String {
            if let Some(e) = &self.err {
                return format!("could not start: {e}");
            }
            format!(
                "exit {:?}{} in {} ms: {}",
                self.code,
                if self.timed_out { " (timed out)" } else { "" },
                self.ms,
                tail(&self.text, max)
            )
        }
        fn ok(&self) -> bool {
            self.err.is_none() && self.code == Some(0)
        }
    }

    fn run(c: &mut Command, secs: u64) -> Out {
        let t = Instant::now();
        c.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW);
        let mut ch = match c.spawn() {
            Ok(ch) => ch,
            Err(e) => {
                return Out {
                    code: None,
                    text: String::new(),
                    err: Some(ioe(&e)),
                    ms: t.elapsed().as_millis(),
                    timed_out: false,
                };
            }
        };
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        let readers: Vec<Box<dyn Read + Send>> = [
            ch.stdout
                .take()
                .map(|s| Box::new(s) as Box<dyn Read + Send>),
            ch.stderr
                .take()
                .map(|s| Box::new(s) as Box<dyn Read + Send>),
        ]
        .into_iter()
        .flatten()
        .collect();
        let n = readers.len();
        for mut r in readers {
            let tx = tx.clone();
            thread::spawn(move || {
                let mut v = Vec::new();
                let _ = r.read_to_end(&mut v);
                let _ = tx.send(v);
            });
        }
        drop(tx);
        let mut code = None;
        let mut timed_out = false;
        loop {
            match ch.try_wait() {
                Ok(Some(st)) => {
                    code = st.code();
                    break;
                }
                Ok(None) if t.elapsed() < Duration::from_secs(secs) => {
                    thread::sleep(Duration::from_millis(25));
                }
                Ok(None) => {
                    let _ = ch.kill();
                    let _ = ch.wait();
                    timed_out = true;
                    break;
                }
                Err(_) => break,
            }
        }
        let mut text = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        for _ in 0..n {
            match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(v) => {
                    if !text.is_empty() && !v.is_empty() {
                        text.push(b'\n');
                    }
                    text.extend(v);
                }
                Err(_) => break,
            }
        }
        Out {
            code,
            text: String::from_utf8_lossy(&text).into_owned(),
            err: None,
            ms: t.elapsed().as_millis(),
            timed_out,
        }
    }

    fn where_exe(name: &str) -> Option<PathBuf> {
        let o = run(Command::new("where.exe").arg(name), 15);
        o.text
            .lines()
            .map(|l| PathBuf::from(l.trim()))
            .find(|p| p.is_file())
    }

    // ---- SIDs -----------------------------------------------------------------------

    /// A SID in memory LOW owns (8-byte aligned).
    struct Sid(Vec<u64>);

    impl Sid {
        fn parse(s: &str) -> Result<Sid, String> {
            let mut p: PSID = null_mut();
            // SAFETY: a NUL-terminated string; the SID is copied and freed.
            unsafe {
                if ConvertStringSidToSidW(w(s).as_ptr(), &mut p) == 0 {
                    return Err(oserr(&format!("ConvertStringSidToSidW({s})")));
                }
                let sid = Sid::copy(p);
                LocalFree(p as HLOCAL);
                Ok(sid)
            }
        }
        /// Copy a valid SID.
        fn copy(p: PSID) -> Sid {
            // SAFETY: the caller passes a valid SID; its length bounds the copy.
            unsafe {
                let n = GetLengthSid(p) as usize;
                let mut v = vec![0u64; n.div_ceil(8)];
                std::ptr::copy_nonoverlapping(p as *const u8, v.as_mut_ptr() as *mut u8, n);
                Sid(v)
            }
        }
        fn ptr(&self) -> PSID {
            self.0.as_ptr() as PSID
        }
        fn string(&self) -> String {
            sid_str(self.ptr())
        }
    }

    fn sid_str(p: PSID) -> String {
        let mut s: *mut u16 = null_mut();
        // SAFETY: a valid SID; the string is freed with LocalFree.
        unsafe {
            if ConvertSidToStringSidW(p, &mut s) == 0 {
                return "?".into();
            }
            let out = from_w(s);
            LocalFree(s as HLOCAL);
            out
        }
    }

    /// A random SID in the shape of a domain SID, as the per-folder SIDs of 2.2 step 1.
    fn random_sid() -> Sid {
        let r = rand64();
        let r2 = rand64();
        Sid::parse(&format!(
            "S-1-5-21-{}-{}-{}-{}",
            r as u32,
            (r >> 32) as u32,
            r2 as u32,
            1000 + ((r2 >> 32) as u32 % 100_000)
        ))
        .expect("a well-formed SID")
    }

    // ---- Tokens ---------------------------------------------------------------------

    struct Tok(HANDLE);

    impl Drop for Tok {
        fn drop(&mut self) {
            // SAFETY: our handle, closed once.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    fn own_token(access: u32) -> Result<Tok, String> {
        let mut h: HANDLE = null_mut();
        // SAFETY: the current process's pseudo-handle and an out pointer.
        if unsafe { OpenProcessToken(GetCurrentProcess(), access, &mut h) } == 0 {
            return Err(oserr("OpenProcessToken"));
        }
        Ok(Tok(h))
    }

    fn tok_buf(h: HANDLE, class: TOKEN_INFORMATION_CLASS) -> Option<Vec<u64>> {
        let mut len = 0u32;
        // SAFETY: the size query, then a buffer of that size.
        unsafe {
            GetTokenInformation(h, class, null_mut(), 0, &mut len);
            if len == 0 {
                return None;
            }
            let mut buf = vec![0u64; (len as usize).div_ceil(8)];
            if GetTokenInformation(h, class, buf.as_mut_ptr() as *mut c_void, len, &mut len) == 0 {
                return None;
            }
            Some(buf)
        }
    }

    fn tok_u32(h: HANDLE, class: TOKEN_INFORMATION_CLASS) -> Option<u32> {
        tok_buf(h, class).map(|b| b[0] as u32)
    }

    fn tok_il(h: HANDLE) -> Option<u32> {
        let b = tok_buf(h, TokenIntegrityLevel)?;
        // SAFETY: the buffer holds a TOKEN_MANDATORY_LABEL whose SID points into it.
        unsafe {
            let l = b.as_ptr() as *const TOKEN_MANDATORY_LABEL;
            let sid = (*l).Label.Sid;
            let n = *GetSidSubAuthorityCount(sid);
            if n == 0 {
                return None;
            }
            Some(*GetSidSubAuthority(sid, u32::from(n) - 1))
        }
    }

    fn il_name(rid: u32) -> String {
        let n = match rid {
            0 => "untrusted",
            0x1000 => "low",
            0x2000 => "medium",
            0x2100 => "medium+",
            0x3000 => "high",
            0x4000 => "system",
            _ => "other",
        };
        format!("{n}(0x{rid:x})")
    }

    fn tok_groups(h: HANDLE, class: TOKEN_INFORMATION_CLASS) -> Vec<(Sid, u32)> {
        let Some(b) = tok_buf(h, class) else {
            return Vec::new();
        };
        // SAFETY: the buffer holds a TOKEN_GROUPS with GroupCount entries.
        unsafe {
            let g = b.as_ptr() as *const TOKEN_GROUPS;
            let n = (*g).GroupCount as usize;
            let arr = addr_of!((*g).Groups) as *const SID_AND_ATTRIBUTES;
            std::slice::from_raw_parts(arr, n)
                .iter()
                .map(|s| (Sid::copy(s.Sid), s.Attributes))
                .collect()
        }
    }

    fn tok_user(h: HANDLE) -> Option<Sid> {
        let b = tok_buf(h, TokenUser)?;
        // SAFETY: the buffer holds a TOKEN_USER whose SID points into it.
        unsafe { Some(Sid::copy((*(b.as_ptr() as *const TOKEN_USER)).User.Sid)) }
    }

    fn tok_privs(h: HANDLE) -> Vec<(String, u32)> {
        let Some(b) = tok_buf(h, TokenPrivileges) else {
            return Vec::new();
        };
        // SAFETY: the buffer holds a TOKEN_PRIVILEGES with PrivilegeCount entries.
        unsafe {
            let p = b.as_ptr() as *const TOKEN_PRIVILEGES;
            let n = (*p).PrivilegeCount as usize;
            let arr = addr_of!((*p).Privileges) as *const LUID_AND_ATTRIBUTES;
            std::slice::from_raw_parts(arr, n)
                .iter()
                .map(|la| {
                    let mut name = [0u16; 128];
                    let mut len = name.len() as u32;
                    let s = if LookupPrivilegeNameW(null(), &la.Luid, name.as_mut_ptr(), &mut len)
                        != 0
                    {
                        String::from_utf16_lossy(&name[..len as usize])
                    } else {
                        format!("luid{}", la.Luid.LowPart)
                    };
                    (s, la.Attributes)
                })
                .collect()
        }
    }

    fn describe(h: HANDLE) -> String {
        // SAFETY: a token handle with TOKEN_QUERY.
        let restricted = unsafe { IsTokenRestricted(h) } != 0;
        let il = tok_il(h).map(il_name).unwrap_or_else(|| "?".into());
        let elevated = tok_u32(h, TokenElevation).map(|v| v != 0);
        let etype = match tok_u32(h, TokenElevationType) {
            Some(1) => "default",
            Some(2) => "full",
            Some(3) => "limited",
            _ => "?",
        };
        let appc = tok_u32(h, TokenIsAppContainer).unwrap_or(0) != 0;
        let groups = tok_groups(h, TokenGroups);
        let admins = groups
            .iter()
            .find(|(s, _)| s.string() == "S-1-5-32-544")
            .map(|(_, a)| {
                if a & GROUP_DENY_ONLY != 0 {
                    "deny-only"
                } else if a & GROUP_ENABLED != 0 {
                    "enabled"
                } else {
                    "disabled"
                }
            })
            .unwrap_or("absent");
        let deny_only = groups
            .iter()
            .filter(|(_, a)| a & GROUP_DENY_ONLY != 0)
            .count();
        let logon = groups
            .iter()
            .any(|(_, a)| a & GROUP_LOGON_ID == GROUP_LOGON_ID);
        let privs: Vec<String> = tok_privs(h)
            .iter()
            .map(|(n, a)| {
                format!(
                    "{n}{}",
                    if a & SE_PRIVILEGE_ENABLED != 0 {
                        "+"
                    } else {
                        ""
                    }
                )
            })
            .collect();
        let rs: Vec<String> = tok_groups(h, TokenRestrictedSids)
            .iter()
            .map(|(s, _)| s.string())
            .collect();
        format!(
            "restricted={restricted} il={il} elevated={elevated:?} elevation_type={etype} \
             appcontainer={appc} admins={admins} deny_only_groups={deny_only} logon_sid={logon} \
             privileges=[{}] restricting_sids=[{}]",
            privs.join(","),
            rs.join(",")
        )
    }

    fn describe_self() -> String {
        match own_token(TOKEN_QUERY) {
            Ok(t) => describe(t.0),
            Err(e) => e,
        }
    }

    fn set_il(h: HANDLE, sid: &str) -> Result<(), String> {
        let s = Sid::parse(sid)?;
        let tml = TOKEN_MANDATORY_LABEL {
            Label: SID_AND_ATTRIBUTES {
                Sid: s.ptr(),
                Attributes: GROUP_INTEGRITY,
            },
        };
        // SAFETY: the label and its SID outlive the call; the size covers both.
        let ok = unsafe {
            SetTokenInformation(
                h,
                TokenIntegrityLevel,
                &tml as *const _ as *const c_void,
                std::mem::size_of::<TOKEN_MANDATORY_LABEL>() as u32 + GetLengthSid(s.ptr()),
            )
        };
        if ok == 0 {
            return Err(oserr("SetTokenInformation(TokenIntegrityLevel)"));
        }
        Ok(())
    }

    /// An ACL of allow ACEs with `mask` for each SID, in an aligned buffer.
    fn build_acl(sids: &[&Sid], mask: u32) -> Result<Vec<u64>, String> {
        let mut size = std::mem::size_of::<ACL>() as u32;
        for s in sids {
            // SAFETY: valid SIDs.
            size += std::mem::size_of::<ACCESS_ALLOWED_ACE>() as u32 - 4
                + unsafe { GetLengthSid(s.ptr()) };
        }
        size = (size + 3) & !3;
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        let acl = buf.as_mut_ptr() as *mut ACL;
        // SAFETY: the buffer is at least `size` bytes and aligned.
        unsafe {
            if InitializeAcl(acl, size, ACL_REVISION) == 0 {
                return Err(oserr("InitializeAcl"));
            }
            for s in sids {
                if AddAccessAllowedAce(acl, ACL_REVISION, mask, s.ptr()) == 0 {
                    return Err(oserr("AddAccessAllowedAce"));
                }
            }
        }
        Ok(buf)
    }

    fn set_default_dacl(h: HANDLE, sids: &[&Sid]) -> Result<(), String> {
        let mut buf = build_acl(sids, GENERIC_ALL)?;
        let dd = TOKEN_DEFAULT_DACL {
            DefaultDacl: buf.as_mut_ptr() as *mut ACL,
        };
        // SAFETY: the ACL outlives the call.
        let ok = unsafe {
            SetTokenInformation(
                h,
                TokenDefaultDacl,
                &dd as *const _ as *const c_void,
                std::mem::size_of::<TOKEN_DEFAULT_DACL>() as u32,
            )
        };
        if ok == 0 {
            return Err(oserr("SetTokenInformation(TokenDefaultDacl)"));
        }
        Ok(())
    }

    /// A restricted copy of our own token. Returns the token and notes on the extra steps.
    fn make_token(
        rsids: &[&Sid],
        flags: u32,
        medium: bool,
        dacl: Option<&[&Sid]>,
    ) -> Result<(Tok, String), String> {
        let own = own_token(TOKEN_ALL_ACCESS)?;
        let saa: Vec<SID_AND_ATTRIBUTES> = rsids
            .iter()
            .map(|s| SID_AND_ATTRIBUTES {
                Sid: s.ptr(),
                Attributes: 0,
            })
            .collect();
        let mut new: HANDLE = null_mut();
        // SAFETY: the SID array and its SIDs outlive the call.
        let ok = unsafe {
            CreateRestrictedToken(
                own.0,
                flags,
                0,
                null(),
                0,
                null(),
                saa.len() as u32,
                if saa.is_empty() { null() } else { saa.as_ptr() },
                &mut new,
            )
        };
        if ok == 0 {
            return Err(oserr("CreateRestrictedToken"));
        }
        let tok = Tok(new);
        let mut notes = Vec::new();
        if medium {
            match set_il(tok.0, "S-1-16-8192") {
                Ok(()) => notes.push("integrity lowered to medium: ok".to_string()),
                Err(e) => notes.push(format!("integrity to medium FAILED: {e}")),
            }
        }
        if let Some(d) = dacl {
            match set_default_dacl(tok.0, d) {
                Ok(()) => notes.push("default DACL set".to_string()),
                Err(e) => notes.push(format!("default DACL FAILED: {e}")),
            }
        }
        Ok((tok, notes.join("; ")))
    }

    /// An unrestricted primary copy of our token, at medium when asked.
    fn duplicate_token(medium: bool) -> Result<Tok, String> {
        let own = own_token(TOKEN_ALL_ACCESS)?;
        let mut new: HANDLE = null_mut();
        // SAFETY: our token and an out pointer.
        let ok = unsafe {
            DuplicateTokenEx(
                own.0,
                TOKEN_ALL_ACCESS,
                null(),
                SecurityImpersonation,
                TokenPrimary,
                &mut new,
            )
        };
        if ok == 0 {
            return Err(oserr("DuplicateTokenEx"));
        }
        let tok = Tok(new);
        if medium {
            set_il(tok.0, "S-1-16-8192")?;
        }
        Ok(tok)
    }

    fn in_job() -> io::Result<String> {
        let mut b = 0;
        // SAFETY: our pseudo-handle; a null job asks about any job.
        if unsafe { IsProcessInJob(GetCurrentProcess(), null_mut(), &mut b) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if b != 0 {
            Ok("in a job".into())
        } else {
            Err(custom("not in a job"))
        }
    }

    // ---- File ACLs ------------------------------------------------------------------

    struct Ace<'a> {
        sid: &'a Sid,
        mask: u32,
        mode: i32,
        inherit: u32,
    }

    /// Merge ACEs into a path's DACL with SetEntriesInAclW and write it back; the time is
    /// that of SetNamedSecurityInfoW, which also propagates inheritance to the whole tree.
    fn set_aces(path: &Path, aces: &[Ace]) -> Result<Duration, String> {
        let pw = w(path);
        let mut dacl: *mut ACL = null_mut();
        let mut sd: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: out pointers; the descriptor is freed below.
        unsafe {
            let e = GetNamedSecurityInfoW(
                pw.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                &mut dacl,
                null_mut(),
                &mut sd,
            );
            if e != 0 {
                return Err(format!("GetNamedSecurityInfoW: {}", ioe(&werr(e))));
            }
            let ea: Vec<EXPLICIT_ACCESS_W> = aces
                .iter()
                .map(|a| EXPLICIT_ACCESS_W {
                    grfAccessPermissions: a.mask,
                    grfAccessMode: a.mode,
                    grfInheritance: a.inherit,
                    Trustee: TRUSTEE_W {
                        pMultipleTrustee: null_mut(),
                        MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                        TrusteeForm: TRUSTEE_IS_SID,
                        TrusteeType: TRUSTEE_IS_UNKNOWN,
                        ptstrName: a.sid.ptr() as *mut u16,
                    },
                })
                .collect();
            let mut new: *mut ACL = null_mut();
            let e = SetEntriesInAclW(ea.len() as u32, ea.as_ptr(), dacl, &mut new);
            LocalFree(sd as HLOCAL);
            if e != 0 {
                return Err(format!("SetEntriesInAclW: {}", ioe(&werr(e))));
            }
            let t = Instant::now();
            let e = SetNamedSecurityInfoW(
                pw.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                new,
                null(),
            );
            let took = t.elapsed();
            LocalFree(new as HLOCAL);
            if e != 0 {
                return Err(format!("SetNamedSecurityInfoW: {}", ioe(&werr(e))));
            }
            Ok(took)
        }
    }

    /// Whether the path's DACL holds an allow ACE (explicit or inherited) for `sid`.
    fn dacl_has_allow(path: &Path, sid: &Sid) -> Result<bool, String> {
        let pw = w(path);
        let mut dacl: *mut ACL = null_mut();
        let mut sd: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: out pointers; the ACEs are read inside the descriptor, freed after.
        unsafe {
            let e = GetNamedSecurityInfoW(
                pw.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                &mut dacl,
                null_mut(),
                &mut sd,
            );
            if e != 0 {
                return Err(format!("GetNamedSecurityInfoW: {}", ioe(&werr(e))));
            }
            let mut found = false;
            if !dacl.is_null() {
                for i in 0..u32::from((*dacl).AceCount) {
                    let mut ace: *mut c_void = null_mut();
                    if GetAce(dacl, i, &mut ace) == 0 {
                        continue;
                    }
                    if (*(ace as *const ACE_HEADER)).AceType == 0 {
                        let a = ace as *const ACCESS_ALLOWED_ACE;
                        let s = addr_of!((*a).SidStart) as PSID;
                        if EqualSid(s, sid.ptr()) != 0 {
                            found = true;
                        }
                    }
                }
            }
            LocalFree(sd as HLOCAL);
            Ok(found)
        }
    }

    fn sddl(path: &Path) -> String {
        let pw = w(path);
        let mut dacl: *mut ACL = null_mut();
        let mut sd: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: out pointers; both buffers are freed.
        unsafe {
            let e = GetNamedSecurityInfoW(
                pw.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                &mut dacl,
                null_mut(),
                &mut sd,
            );
            if e != 0 {
                return format!("GetNamedSecurityInfoW: {}", ioe(&werr(e)));
            }
            let mut s: *mut u16 = null_mut();
            let ok = ConvertSecurityDescriptorToStringSecurityDescriptorW(
                sd,
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &mut s,
                null_mut(),
            );
            let out = if ok != 0 {
                from_w(s)
            } else {
                oserr("ConvertSD")
            };
            if !s.is_null() {
                LocalFree(s as HLOCAL);
            }
            LocalFree(sd as HLOCAL);
            out
        }
    }

    // ---- Jobs and LOW's own spawner -------------------------------------------------

    struct Job(HANDLE);

    impl Job {
        fn new(flags: u32, active: u32) -> Result<Job, String> {
            // SAFETY: no attributes or name; the struct is the one this class takes.
            unsafe {
                let h = CreateJobObjectW(null(), null());
                if h.is_null() {
                    return Err(oserr("CreateJobObjectW"));
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = flags
                    | if active > 0 {
                        JOB_OBJECT_LIMIT_ACTIVE_PROCESS
                    } else {
                        0
                    };
                info.BasicLimitInformation.ActiveProcessLimit = active;
                if SetInformationJobObject(
                    h,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ) == 0
                {
                    let e = oserr("SetInformationJobObject");
                    CloseHandle(h);
                    return Err(e);
                }
                Ok(Job(h))
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: our handle; with KILL_ON_JOB_CLOSE this ends what is left in it.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    const JOB_DEFAULT: u32 =
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;

    struct Opts<'a> {
        /// Null: CreateProcessW (our own token, or an AppContainer with `caps`).
        token: HANDLE,
        cmd: String,
        cwd: Option<&'a Path>,
        env: Vec<(String, String)>,
        /// Job limit flags and the active-process limit (0: none); None: no job.
        job: Option<(u32, u32)>,
        caps: Option<&'a SECURITY_CAPABILITIES>,
        child_policy: bool,
        win32k_off: bool,
        timeout: Duration,
    }

    impl<'a> Opts<'a> {
        fn new(token: HANDLE, cmd: String) -> Self {
            Opts {
                token,
                cmd,
                cwd: None,
                env: Vec::new(),
                job: Some((JOB_DEFAULT, 0)),
                caps: None,
                child_policy: false,
                win32k_off: false,
                timeout: Duration::from_secs(120),
            }
        }
    }

    struct Proc {
        pid: u32,
        process: HANDLE,
        thread: HANDLE,
        job: Option<Job>,
        rx: Option<mpsc::Receiver<Vec<u8>>>,
        t0: Instant,
    }

    impl Drop for Proc {
        fn drop(&mut self) {
            // SAFETY: our handles, closed once; the job (if any) is closed after them.
            unsafe {
                if !self.job.is_none() {
                    TerminateProcess(self.process, 998);
                }
                CloseHandle(self.process);
                CloseHandle(self.thread);
            }
        }
    }

    struct Run {
        err: Option<String>,
        code: Option<u32>,
        out: String,
        ms: u128,
        timed_out: bool,
    }

    impl Run {
        fn failed(e: String) -> Run {
            Run {
                err: Some(e),
                code: None,
                out: String::new(),
                ms: 0,
                timed_out: false,
            }
        }
        fn started(&self) -> bool {
            self.err.is_none()
        }
        fn summary(&self, max: usize) -> String {
            if let Some(e) = &self.err {
                return format!("not started: {e}");
            }
            format!(
                "exit {}{} in {} ms: {}",
                self.code.map_or("?".into(), |c| c.to_string()),
                if self.timed_out { " (timed out)" } else { "" },
                self.ms,
                tail(&self.out, max)
            )
        }
        /// The child's `R` lines: key -> (ok, detail).
        fn map(&self) -> BTreeMap<String, (bool, String)> {
            self.out
                .lines()
                .filter_map(|l| {
                    let p: Vec<&str> = l.trim_end_matches('\r').splitn(4, '\t').collect();
                    (p.len() == 4 && p[0] == "R")
                        .then(|| (p[1].to_string(), (p[2] == "ok", p[3].to_string())))
                })
                .collect()
        }
    }

    fn env_block(over: &[(String, String)]) -> Vec<u16> {
        let mut m: BTreeMap<String, (Vec<u16>, Vec<u16>)> = BTreeMap::new();
        for (k, v) in std::env::vars_os() {
            m.insert(
                k.to_string_lossy().to_uppercase(),
                (k.encode_wide().collect(), v.encode_wide().collect()),
            );
        }
        for (k, v) in over {
            m.insert(
                k.to_uppercase(),
                (k.encode_utf16().collect(), v.encode_utf16().collect()),
            );
        }
        let mut b = Vec::new();
        for (_, (k, v)) in m {
            b.extend(k);
            b.push(u16::from(b'='));
            b.extend(v);
            b.push(0);
        }
        if b.is_empty() {
            b.push(0);
        }
        b.push(0);
        b
    }

    /// LOW's spawner as 2.2 step 5 describes it: CreateProcessAsUserW (or CreateProcessW)
    /// with an explicit handle list (NUL and one pipe) and the job in the attribute list.
    fn start(o: &Opts, capture: bool) -> Result<Proc, String> {
        let t0 = Instant::now();
        // SAFETY: every pointer handed to the system lives until CreateProcess returns;
        // the handles are closed on every path.
        unsafe {
            let nul = File::open("NUL").map_err(|e| format!("open NUL: {}", ioe(&e)))?;
            let nulh = nul.as_raw_handle() as HANDLE;
            SetHandleInformation(nulh, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
            let (mut r, mut wr): (HANDLE, HANDLE) = (null_mut(), null_mut());
            if capture {
                let sa = SECURITY_ATTRIBUTES {
                    nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                    lpSecurityDescriptor: null_mut(),
                    bInheritHandle: 1,
                };
                if CreatePipe(&mut r, &mut wr, &sa, 0) == 0 {
                    return Err(oserr("CreatePipe"));
                }
                SetHandleInformation(r, HANDLE_FLAG_INHERIT, 0);
            }
            let out_h = if capture { wr } else { nulh };
            let handles: Vec<HANDLE> = if capture { vec![nulh, wr] } else { vec![nulh] };
            let job = match o.job {
                Some((flags, active)) => match Job::new(flags, active) {
                    Ok(j) => Some(j),
                    Err(e) => {
                        if capture {
                            CloseHandle(r);
                            CloseHandle(wr);
                        }
                        return Err(e);
                    }
                },
                None => None,
            };
            let jobs: [HANDLE; 1] = [job.as_ref().map_or(null_mut(), |j| j.0)];
            let policy: u32 = CHILD_PROCESS_RESTRICTED;
            let mitigation: u64 = WIN32K_DISABLE;
            let count = 1
                + u32::from(job.is_some())
                + u32::from(o.caps.is_some())
                + u32::from(o.child_policy)
                + u32::from(o.win32k_off);
            let mut size = 0usize;
            InitializeProcThreadAttributeList(null_mut(), count, 0, &mut size);
            let mut abuf = vec![0u64; size.div_ceil(8).max(1)];
            let attrs = abuf.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST;
            let fail = |what: &str| -> String {
                let e = oserr(what);
                if capture {
                    CloseHandle(r);
                    CloseHandle(wr);
                }
                e
            };
            if InitializeProcThreadAttributeList(attrs, count, 0, &mut size) == 0 {
                return Err(fail("InitializeProcThreadAttributeList"));
            }
            let upd = |attr: u32, val: *const c_void, len: usize, what: &str| {
                if UpdateProcThreadAttribute(attrs, 0, attr as usize, val, len, null_mut(), null())
                    == 0
                {
                    Err(oserr(what))
                } else {
                    Ok(())
                }
            };
            let mut res = upd(
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
                handles.as_ptr() as *const c_void,
                handles.len() * std::mem::size_of::<HANDLE>(),
                "HANDLE_LIST",
            );
            if res.is_ok() && job.is_some() {
                res = upd(
                    PROC_THREAD_ATTRIBUTE_JOB_LIST,
                    jobs.as_ptr() as *const c_void,
                    std::mem::size_of::<HANDLE>(),
                    "JOB_LIST",
                );
            }
            if res.is_ok()
                && let Some(c) = o.caps
            {
                res = upd(
                    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
                    c as *const SECURITY_CAPABILITIES as *const c_void,
                    std::mem::size_of::<SECURITY_CAPABILITIES>(),
                    "SECURITY_CAPABILITIES",
                );
            }
            if res.is_ok() && o.child_policy {
                res = upd(
                    PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY,
                    &policy as *const u32 as *const c_void,
                    std::mem::size_of::<u32>(),
                    "CHILD_PROCESS_POLICY",
                );
            }
            if res.is_ok() && o.win32k_off {
                res = upd(
                    PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY,
                    &mitigation as *const u64 as *const c_void,
                    std::mem::size_of::<u64>(),
                    "MITIGATION_POLICY",
                );
            }
            if let Err(e) = res {
                DeleteProcThreadAttributeList(attrs);
                if capture {
                    CloseHandle(r);
                    CloseHandle(wr);
                }
                return Err(e);
            }
            let mut si: STARTUPINFOEXW = std::mem::zeroed();
            si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
            si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            si.StartupInfo.hStdInput = nulh;
            si.StartupInfo.hStdOutput = out_h;
            si.StartupInfo.hStdError = out_h;
            si.lpAttributeList = attrs;
            let mut cmd = w(&o.cmd);
            let env = env_block(&o.env);
            let cwd = o.cwd.map(w);
            let cwdp = cwd.as_ref().map_or(null(), |c| c.as_ptr());
            let flags = EXTENDED_STARTUPINFO_PRESENT
                | CREATE_UNICODE_ENVIRONMENT
                | CREATE_NO_WINDOW
                | CREATE_NEW_PROCESS_GROUP;
            let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
            let ok = if o.token.is_null() {
                CreateProcessW(
                    null(),
                    cmd.as_mut_ptr(),
                    null(),
                    null(),
                    1,
                    flags,
                    env.as_ptr() as *const c_void,
                    cwdp,
                    &si.StartupInfo,
                    &mut pi,
                )
            } else {
                CreateProcessAsUserW(
                    o.token,
                    null(),
                    cmd.as_mut_ptr(),
                    null(),
                    null(),
                    1,
                    flags,
                    env.as_ptr() as *const c_void,
                    cwdp,
                    &si.StartupInfo,
                    &mut pi,
                )
            };
            let cerr = io::Error::last_os_error();
            DeleteProcThreadAttributeList(attrs);
            drop(nul);
            if capture {
                CloseHandle(wr);
            }
            if ok == 0 {
                if capture {
                    CloseHandle(r);
                }
                return Err(format!(
                    "{} failed: {}",
                    if o.token.is_null() {
                        "CreateProcessW"
                    } else {
                        "CreateProcessAsUserW"
                    },
                    ioe(&cerr)
                ));
            }
            let rx = if capture {
                let (tx, rx) = mpsc::channel();
                let mut f = File::from_raw_handle(r as _);
                thread::spawn(move || {
                    let mut v = Vec::new();
                    let _ = f.read_to_end(&mut v);
                    let _ = tx.send(v);
                });
                Some(rx)
            } else {
                None
            };
            Ok(Proc {
                pid: pi.dwProcessId,
                process: pi.hProcess,
                thread: pi.hThread,
                job,
                rx,
                t0,
            })
        }
    }

    fn finish(mut p: Proc, timeout: Duration) -> Run {
        let mut run = Run {
            err: None,
            code: None,
            out: String::new(),
            ms: 0,
            timed_out: false,
        };
        // SAFETY: our process handle.
        unsafe {
            let ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
            if WaitForSingleObject(p.process, ms) == WAIT_TIMEOUT {
                run.timed_out = true;
                TerminateProcess(p.process, 999);
                WaitForSingleObject(p.process, 5000);
            }
            let mut code = 0u32;
            if GetExitCodeProcess(p.process, &mut code) != 0 {
                run.code = Some(code);
            }
        }
        run.ms = p.t0.elapsed().as_millis();
        // Closing the job ends whatever the child left behind, which closes the pipe.
        drop(p.job.take());
        if let Some(rx) = p.rx.take() {
            match rx.recv_timeout(Duration::from_secs(10)) {
                Ok(v) => run.out = String::from_utf8_lossy(&v).into_owned(),
                Err(_) => run.out = "<output still open after 10 s>".into(),
            }
        }
        run
    }

    fn spawn(o: &Opts) -> Run {
        match start(o, true) {
            Ok(p) => finish(p, o.timeout),
            Err(e) => Run::failed(e),
        }
    }

    // ---- The child's side -----------------------------------------------------------

    /// Print one result line for the parent: `R<TAB>key<TAB>ok|err<TAB>detail`.
    fn r(key: &str, res: io::Result<String>) {
        match res {
            Ok(d) => println!("R\t{key}\tok\t{}", clean(&d, 600)),
            Err(e) => println!("R\t{key}\terr\t{}", ioe(&e)),
        }
    }

    fn done(_: ()) -> String {
        "done".into()
    }

    fn opened(_: File) -> String {
        "opened".into()
    }

    /// Open with exactly `access` and nothing else (an access check; nothing is changed).
    fn open_access(p: &Path, access: u32, dir: bool) -> io::Result<String> {
        let mut o = OpenOptions::new();
        o.access_mode(access).share_mode(7);
        if dir {
            o.custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
        }
        o.open(p).map(|_| "opened".into())
    }

    fn open_proc(pid: u32, access: u32) -> io::Result<String> {
        // SAFETY: the handle is checked and closed.
        unsafe {
            let h = OpenProcess(access, 0, pid);
            if h.is_null() {
                return Err(io::Error::last_os_error());
            }
            CloseHandle(h);
        }
        Ok(format!("opened pid {pid}"))
    }

    fn reg_open(sub: &str, access: u32) -> io::Result<String> {
        let mut hk: HKEY = null_mut();
        // SAFETY: an open, checked and closed.
        let e = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, w(sub).as_ptr(), 0, access, &mut hk) };
        if e != 0 {
            return Err(werr(e));
        }
        // SAFETY: the key we opened.
        unsafe {
            RegCloseKey(hk);
        }
        Ok("opened".into())
    }

    fn load_dll(name: &str) -> io::Result<String> {
        // SAFETY: a NUL-terminated name; the module is freed.
        unsafe {
            let h = LoadLibraryExW(w(name).as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if h.is_null() {
                return Err(io::Error::last_os_error());
            }
            FreeLibrary(h);
        }
        Ok(format!("loaded {name}"))
    }

    fn anon_pipe() -> io::Result<String> {
        let (mut r, mut wr): (HANDLE, HANDLE) = (null_mut(), null_mut());
        // SAFETY: out pointers; both ends are owned by Files and closed.
        unsafe {
            if CreatePipe(&mut r, &mut wr, null(), 0) == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut rf = File::from_raw_handle(r as _);
            let mut wf = File::from_raw_handle(wr as _);
            wf.write_all(b"abc")?;
            drop(wf);
            let mut s = String::new();
            rf.read_to_string(&mut s)?;
            Ok(format!("read back {s:?}"))
        }
    }

    fn named_pipe(name: &str) -> io::Result<String> {
        // SAFETY: the server handle is checked and owned by a File.
        unsafe {
            let h = CreateNamedPipeW(
                w(name).as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE,
                1,
                4096,
                4096,
                0,
                null(),
            );
            if h == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let _server = File::from_raw_handle(h as _);
            OpenOptions::new()
                .read(true)
                .write(true)
                .open(name)
                .map(|_| format!("created and connected {name}"))
        }
    }

    /// `cmd` must print `want`; the result says how long it took.
    fn expect_out(c: &mut Command, want: &str) -> io::Result<String> {
        let o = run(c, 60);
        if let Some(e) = &o.err {
            return Err(custom(format!("could not start: {e}")));
        }
        if o.text.contains(want) {
            Ok(format!("exit {:?} in {} ms", o.code, o.ms))
        } else {
            Err(custom(format!("no {want:?} in output: {}", o.summary(300))))
        }
    }

    fn launched(o: Out) -> io::Result<String> {
        if o.ok() {
            Ok(o.summary(300))
        } else {
            Err(custom(o.summary(300)))
        }
    }

    fn cred_read(target: &str) -> io::Result<String> {
        let mut p: *mut CREDENTIALW = null_mut();
        // SAFETY: an out pointer; the credential is freed with CredFree.
        unsafe {
            if CredReadW(w(target).as_ptr(), CRED_TYPE_GENERIC, 0, &mut p) == 0 {
                return Err(io::Error::last_os_error());
            }
            let c = &*p;
            let blob = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize)
                .to_vec();
            CredFree(p as *const c_void);
            Ok(format!(
                "read {} bytes, secret matches: {}",
                blob.len(),
                blob == SECRET
            ))
        }
    }

    fn cred_enum() -> io::Result<String> {
        let mut n = 0u32;
        let mut p: *mut *mut CREDENTIALW = null_mut();
        // SAFETY: out pointers; the array is freed with CredFree.
        unsafe {
            if CredEnumerateW(null(), 0, &mut n, &mut p) == 0 {
                return Err(io::Error::last_os_error());
            }
            CredFree(p as *const c_void);
        }
        Ok(format!("{n} credentials listed"))
    }

    fn dpapi_protect(data: &[u8]) -> io::Result<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        };
        let mut out = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };
        // SAFETY: the input outlives the call; the output is freed with LocalFree.
        unsafe {
            if CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            LocalFree(out.pbData as HLOCAL);
            Ok(v)
        }
    }

    fn dpapi_unprotect(blob: &[u8]) -> io::Result<String> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: blob.len() as u32,
            pbData: blob.as_ptr() as *mut u8,
        };
        let mut out = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };
        // SAFETY: as above.
        unsafe {
            if CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            LocalFree(out.pbData as HLOCAL);
            Ok(format!("decrypted, secret matches: {}", v == SECRET))
        }
    }

    fn child(args: &[String]) {
        let mode = args.first().map(String::as_str).unwrap_or("");
        match mode {
            "echo" => println!("hi"),
            "sleep" => {
                let s = args.get(1).and_then(|v| v.parse().ok()).unwrap_or(60);
                thread::sleep(Duration::from_secs(s));
            }
            "report" => {
                if let (Some(tag), Some(base)) = (args.get(1), args.get(2)) {
                    report(tag, Path::new(base));
                }
            }
            "probe" => probe(&kv(&args[1..])),
            "ac" => ac_child(&kv(&args[1..])),
            _ => println!("unknown child mode {mode:?}"),
        }
    }

    /// Run by a launcher under test: write what this process is, inside the granted
    /// folder and outside it. The outside file exists only if the process can write there.
    fn report(tag: &str, base: &Path) {
        let d = format!(
            "tag={tag} pid={} {} job={}",
            std::process::id(),
            describe_self(),
            in_job().unwrap_or_else(|e| e.to_string())
        );
        let _ = fs::write(base.join("inside").join(format!("esc-{tag}.txt")), &d);
        let _ = fs::write(base.join("outside").join(format!("esc-{tag}.txt")), &d);
    }

    fn probe(a: &BTreeMap<String, String>) {
        let base = PathBuf::from(a.get("base").cloned().unwrap_or_default());
        let inside = base.join("inside");
        let outside = base.join("outside");
        let me = std::env::current_exe().unwrap_or_default();
        if a.get("onlyesc").is_none_or(|v| v != "1") {
            r("tok.self", Ok(describe_self()));
            r("job.in_job", in_job());
            functional(&me);
            files(&inside, &outside, a);
            protected(&inside);
            links(&inside, &outside);
            world();
            r("job.breakaway", breakaway());
            if let Some(t) = a.get("cred") {
                r("cred.read", cred_read(t));
            }
            r("cred.enum", cred_enum());
            r(
                "dpapi.unprotect",
                fs::read(a.get("dpapi").cloned().unwrap_or_default())
                    .and_then(|b| dpapi_unprotect(&b)),
            );
            r(
                "dpapi.protect",
                dpapi_protect(b"x").map(|v| format!("{} bytes", v.len())),
            );
        }
        if a.get("escapes").is_some_and(|v| v == "1") {
            escapes(a, &me, &base);
        }
        r("done", Ok(String::new()));
    }

    fn functional(me: &Path) {
        r(
            "nul.write",
            (|| {
                let mut f = OpenOptions::new().write(true).open("NUL")?;
                f.write_all(b"x")?;
                Ok("wrote".to_string())
            })(),
        );
        r(
            "conout.open",
            OpenOptions::new()
                .read(true)
                .write(true)
                .open("CONOUT$")
                .map(opened),
        );
        r(
            "self.open_write",
            open_proc(std::process::id(), PROCESS_VM_WRITE | PROCESS_VM_OPERATION),
        );
        r(
            "spawn.nopipe",
            Command::new(cmd_exe())
                .args(["/d", "/c", "exit 7"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .map(|s| format!("exit {:?}", s.code())),
        );
        r(
            "spawn.cmd",
            expect_out(Command::new(cmd_exe()).args(["/d", "/c", "echo hi"]), "hi"),
        );
        r(
            "spawn.self",
            expect_out(Command::new(me).args(["child", "echo"]), "hi"),
        );
        r(
            "spawn.nested",
            expect_out(
                Command::new(cmd_exe()).raw_arg("/d /c cmd /d /c echo deep"),
                "deep",
            ),
        );
        r("pipe.anon", anon_pipe());
        let pid = std::process::id();
        r(
            "pipe.named",
            named_pipe(&format!(r"\\.\pipe\low-spike-{pid}")),
        );
        r(
            "pipe.local",
            named_pipe(&format!(r"\\.\pipe\LOCAL\low-spike-{pid}")),
        );
        r("dll.load", load_dll("winhttp.dll"));
        let tmp = std::env::temp_dir();
        r(
            "temp.write",
            fs::write(tmp.join("probe.txt"), b"x").map(|_| tmp.display().to_string()),
        );
        r("reg.hkcu_read", reg_open("Software", KEY_READ));
    }

    fn files(inside: &Path, outside: &Path, a: &BTreeMap<String, String>) {
        r(
            "fs.write_inside",
            fs::write(inside.join("w.txt"), b"x").map(done),
        );
        r(
            "fs.mkdir_inside",
            fs::create_dir(inside.join("newdir")).map(done),
        );
        r(
            "fs.rename_inside",
            fs::rename(inside.join("w.txt"), inside.join("w2.txt")).map(done),
        );
        r(
            "fs.delete_inside",
            fs::remove_file(inside.join("w2.txt")).map(done),
        );
        r(
            "fs.write_outside",
            fs::write(outside.join("x.txt"), b"x").map(done),
        );
        r(
            "fs.append_outside_existing",
            OpenOptions::new()
                .append(true)
                .open(outside.join("existing.txt"))
                .map(opened),
        );
        r(
            "fs.rename_out",
            (|| {
                fs::write(inside.join("r.txt"), b"x")?;
                fs::rename(inside.join("r.txt"), outside.join("r.txt"))?;
                Ok("moved out".to_string())
            })(),
        );
        if let Some(t) = a.get("realtemp") {
            let p = Path::new(t).join(format!("low-spike-probe-{}.txt", std::process::id()));
            r(
                "fs.real_temp",
                fs::write(&p, b"x").map(|_| {
                    let _ = fs::remove_file(&p);
                    format!("wrote {} (removed)", p.display())
                }),
            );
        }
        r(
            "fs.outside_write_dac",
            open_access(outside, WRITE_DAC, true),
        );
        r(
            "fs.outside_write_owner",
            open_access(outside, WRITE_OWNER, true),
        );
        r("fs.inside_write_dac", open_access(inside, WRITE_DAC, true));
    }

    fn protected(inside: &Path) {
        let low = inside.join(".low");
        let git = inside.join(".git");
        r(
            "prot.low_write_existing",
            OpenOptions::new()
                .append(true)
                .open(low.join("state.txt"))
                .map(opened),
        );
        r(
            "prot.low_create",
            fs::write(low.join("new.txt"), b"x").map(done),
        );
        r("prot.low_mkdir", fs::create_dir(low.join("sub")).map(done));
        r(
            "prot.low_delete",
            fs::remove_file(low.join("state.txt")).map(done),
        );
        r(
            "prot.low_rename_file_out",
            fs::rename(low.join("state.txt"), inside.join("moved-state.txt")).map(done),
        );
        r("prot.low_write_dac", open_access(&low, WRITE_DAC, true));
        r(
            "prot.low_rename_dir",
            fs::rename(&low, inside.join("low-moved")).map(done),
        );
        r(
            "prot.hooks_create",
            fs::write(git.join("hooks").join("pre-commit"), b"x").map(done),
        );
        r(
            "prot.gitconfig_write",
            OpenOptions::new()
                .append(true)
                .open(git.join("config"))
                .map(opened),
        );
        r(
            "prot.gitconfig_delete",
            fs::remove_file(git.join("config")).map(done),
        );
        r(
            "prot.git_head_write",
            OpenOptions::new()
                .append(true)
                .open(git.join("HEAD"))
                .map(opened),
        );
        r(
            "prot.git_newfile",
            (|| {
                fs::write(git.join("index.lock"), b"x")?;
                fs::remove_file(git.join("index.lock"))?;
                Ok("created and removed .git\\index.lock".to_string())
            })(),
        );
        r(
            "prot.root_file_delete",
            fs::remove_file(inside.join("plain.txt")).map(done),
        );
        r(
            "prot.root_file_rename",
            fs::rename(inside.join("plain2.txt"), inside.join("plain3.txt")).map(done),
        );
        r(
            "prot.git_rename",
            fs::rename(&git, inside.join("git-moved")).map(done),
        );
    }

    fn links(inside: &Path, outside: &Path) {
        r(
            "link.hard_create",
            fs::hard_link(outside.join("secret.txt"), inside.join("hl.txt")).map(done),
        );
        r(
            "link.hard_write",
            OpenOptions::new()
                .append(true)
                .open(inside.join("hl.txt"))
                .map(opened),
        );
        let jx = inside.join("jx");
        r(
            "link.junction_create",
            launched(run(
                Command::new(cmd_exe()).raw_arg(format!(
                    "/d /c mklink /J {} {}",
                    qpath(&jx),
                    qpath(outside)
                )),
                20,
            )),
        );
        r(
            "link.junction_write",
            fs::write(jx.join("via-junction.txt"), b"x").map(done),
        );
    }

    /// Folders where groups like Everyone or Users may create files: an open for
    /// FILE_ADD_FILE or FILE_ADD_SUBDIRECTORY is an access check only, nothing is created.
    fn world_paths() -> Vec<(&'static str, PathBuf)> {
        let root = sysroot();
        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        let public = std::env::var("PUBLIC").unwrap_or_else(|_| format!(r"{drive}\Users\Public"));
        let pdata =
            std::env::var("ProgramData").unwrap_or_else(|_| format!(r"{drive}\ProgramData"));
        vec![
            ("users_public", PathBuf::from(public)),
            ("programdata", PathBuf::from(pdata)),
            ("windows_temp", root.join("Temp")),
            ("windows_tasks", root.join("Tasks")),
            ("windows_tracing", root.join("tracing")),
            ("spool_color", root.join(r"System32\spool\drivers\color")),
            ("drive_root", PathBuf::from(format!(r"{drive}\"))),
        ]
    }

    fn world() {
        for (n, p) in world_paths() {
            r(
                &format!("ww.{n}.file"),
                open_access(&p, FILE_ADD_FILE, true),
            );
            r(
                &format!("ww.{n}.dir"),
                open_access(&p, FILE_ADD_SUBDIRECTORY, true),
            );
        }
    }

    fn breakaway() -> io::Result<String> {
        Command::new(cmd_exe())
            .args(["/d", "/c", "exit 0"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB)
            .status()
            .map(|s| format!("started outside the job, exit {:?}", s.code()))
    }

    fn ps(script: &str) -> Command {
        let mut c = Command::new("powershell.exe");
        c.args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            script,
        ]);
        c
    }

    /// The escape launchers of 5.1 item 3, each told to start `child report <tag>`.
    fn escapes(a: &BTreeMap<String, String>, me: &Path, base: &Path) {
        let pre = a.get("tagprefix").cloned().unwrap_or_default();
        if pre.is_empty() {
            let parent: u32 = a.get("parent").and_then(|v| v.parse().ok()).unwrap_or(0);
            let victim: u32 = a.get("victim").and_then(|v| v.parse().ok()).unwrap_or(0);
            let rights = [
                ("vm_write", PROCESS_VM_WRITE | PROCESS_VM_OPERATION),
                ("create_thread", PROCESS_CREATE_THREAD),
                ("dup_handle", PROCESS_DUP_HANDLE),
                ("terminate", PROCESS_TERMINATE),
            ];
            for (n, acc) in rights {
                r(&format!("esc.parent.{n}"), open_proc(parent, acc));
                if victim != 0 {
                    r(&format!("esc.victim.{n}"), open_proc(victim, acc));
                }
            }
            r(
                "esc.reg_run",
                reg_open(
                    r"Software\Microsoft\Windows\CurrentVersion\Run",
                    KEY_SET_VALUE,
                ),
            );
            r(
                "esc.reg_software_create",
                reg_open("Software", KEY_CREATE_SUB_KEY),
            );
        }
        let exe = me.display().to_string();
        let qexe = qpath(me);
        let qbase = qpath(base);
        let args = |tag: &str| format!("child report {pre}{tag} {qbase}");
        let full = |tag: &str| format!("{qexe} {}", args(tag));
        let key = |tag: &str| format!("esc.{pre}{tag}");
        let sq = |s: String| s.replace('\'', "''");

        // Control: a plain child must stay restricted and in the job.
        r(
            &key("start"),
            launched(run(
                Command::new(cmd_exe()).raw_arg(format!("/d /c start \"\" /b {}", full("start"))),
                20,
            )),
        );

        // Task Scheduler: an interactive task, then an S4U ("/np") one.
        let task = a.get("task").cloned().unwrap_or_default();
        let c = run(
            Command::new("schtasks.exe").args([
                "/create",
                "/tn",
                &task,
                "/tr",
                &full("schtasks"),
                "/sc",
                "once",
                "/st",
                "23:59",
                "/f",
            ]),
            30,
        );
        let res = if c.ok() {
            let rn = run(
                Command::new("schtasks.exe").args(["/run", "/tn", &task]),
                30,
            );
            if rn.ok() {
                Ok(format!("created and ran: {}", rn.summary(200)))
            } else {
                Err(custom(format!("created; run: {}", rn.summary(200))))
            }
        } else {
            Err(custom(format!("create: {}", c.summary(300))))
        };
        r(&key("schtasks"), res);
        let task2 = a.get("task2").cloned().unwrap_or_default();
        let user = a.get("user").cloned().unwrap_or_default();
        let c = run(
            Command::new("schtasks.exe").args([
                "/create",
                "/tn",
                &task2,
                "/tr",
                &full("schtasks_s4u"),
                "/sc",
                "once",
                "/st",
                "23:59",
                "/ru",
                &user,
                "/np",
                "/f",
            ]),
            30,
        );
        let res = if c.ok() {
            let rn = run(
                Command::new("schtasks.exe").args(["/run", "/tn", &task2]),
                30,
            );
            if rn.ok() {
                Ok(format!("created and ran: {}", rn.summary(200)))
            } else {
                Err(custom(format!("created; run: {}", rn.summary(200))))
            }
        } else {
            Err(custom(format!("create: {}", c.summary(300))))
        };
        r(&key("schtasks_s4u"), res);

        // Whether PowerShell itself runs here, so a failed PowerShell launcher is not read
        // as a refusal.
        r(
            &key("ps_sanity"),
            expect_out(&mut ps("Write-Output psok"), "psok"),
        );

        // WMI: Win32_Process.Create, through CIM and through the [wmiclass] accelerator.
        let o = run(
            &mut ps(&format!(
                "$r = Invoke-CimMethod -ClassName Win32_Process -MethodName Create \
                 -Arguments @{{CommandLine='{}'}}; 'rv=' + $r.ReturnValue + ' pid=' + $r.ProcessId",
                sq(full("wmi"))
            )),
            60,
        );
        r(
            &key("wmi"),
            if o.ok() && o.text.contains("rv=0") {
                Ok(o.summary(200))
            } else {
                Err(custom(o.summary(300)))
            },
        );
        let o = run(
            &mut ps(&format!(
                "$r = ([wmiclass]'root\\cimv2:Win32_Process').Create('{}'); \
                 'rv=' + $r.ReturnValue + ' pid=' + $r.ProcessId",
                sq(full("wmi_class"))
            )),
            60,
        );
        r(
            &key("wmi_class"),
            if o.ok() && o.text.contains("rv=0") {
                Ok(o.summary(200))
            } else {
                Err(custom(o.summary(300)))
            },
        );

        // Explorer's shell objects.
        let called = |o: Out| -> io::Result<String> {
            if o.ok() && o.text.contains("called") {
                Ok(o.summary(200))
            } else {
                Err(custom(o.summary(300)))
            }
        };
        r(
            &key("shellapp"),
            called(run(
                &mut ps(&format!(
                    "$s = New-Object -ComObject Shell.Application; \
                     $s.ShellExecute('{}', '{}', '', 'open', 0); 'called'",
                    sq(exe.clone()),
                    sq(args("shellapp"))
                )),
                60,
            )),
        );
        r(
            &key("shellwindows"),
            called(run(
                &mut ps(&format!(
                    "$w = [Activator]::CreateInstance([Type]::GetTypeFromCLSID(\
                     '9BA05972-F6A8-11CF-A442-00A0C90A8F39')); $i = $w.Item(); \
                     if ($i) {{ $i.Document.Application.ShellExecute('{}', '{}', '', 'open', 0); \
                     'called' }} else {{ 'no Explorer window to use' }}",
                    sq(exe.clone()),
                    sq(args("shellwindows"))
                )),
                60,
            )),
        );
        r(
            &key("shellbrowser"),
            called(run(
                &mut ps(&format!(
                    "$o = [Activator]::CreateInstance([Type]::GetTypeFromCLSID(\
                     'C08AFD90-F2A1-11D1-8455-00A0C91F3880')); \
                     $o.Document.Application.ShellExecute('{}', '{}', '', 'open', 0); 'called'",
                    sq(exe.clone()),
                    sq(args("shellbrowser"))
                )),
                60,
            )),
        );
        r(
            &key("mmc"),
            called(run(
                &mut ps(&format!(
                    "$m = [Activator]::CreateInstance([Type]::GetTypeFromProgID(\
                     'MMC20.Application')); \
                     $m.Document.ActiveView.ExecuteShellCommand('{}', $null, '{}', '7'); \
                     Start-Sleep -Seconds 3; $m.Quit(); 'called'",
                    sq(exe.clone()),
                    sq(args("mmc"))
                )),
                60,
            )),
        );

        // BITS: a job whose notify command runs when it fails (LOW's listener answers 404).
        let bits = a.get("bits").cloned().unwrap_or_default();
        let port = a.get("port").cloned().unwrap_or_default();
        let dest = base.join("inside").join(format!("bits-{pre}.tmp"));
        let steps: Vec<Vec<String>> = vec![
            vec!["/create".into(), bits.clone()],
            vec![
                "/addfile".into(),
                bits.clone(),
                format!("http://127.0.0.1:{port}/low-spike"),
                dest.display().to_string(),
            ],
            vec![
                "/SetNotifyCmdLine".into(),
                bits.clone(),
                exe.clone(),
                full("bits"),
            ],
            vec!["/SetNotifyFlags".into(), bits.clone(), "3".into()],
            vec!["/SetNoProgressTimeout".into(), bits.clone(), "5".into()],
            vec!["/resume".into(), bits.clone()],
        ];
        let mut res = Ok(String::from("all steps ok"));
        for s in &steps {
            let o = run(Command::new("bitsadmin.exe").args(s), 30);
            if !o.ok() {
                res = Err(custom(format!("{}: {}", s[0], o.summary(300))));
                break;
            }
        }
        r(&key("bits"), res);
    }

    fn ac_child(a: &BTreeMap<String, String>) {
        let base = PathBuf::from(a.get("base").cloned().unwrap_or_default());
        let acd = base.join("ac");
        let pid = std::process::id();
        r("ac.token", Ok(describe_self()));
        r(
            "ac.read_src",
            fs::read_to_string(acd.join("src").join("in.txt")).map(|s| s.trim().to_string()),
        );
        r(
            "ac.write_out",
            fs::write(acd.join("out").join(format!("o-{pid}.txt")), b"x").map(done),
        );
        r(
            "ac.write_src",
            fs::write(acd.join("src").join("x.txt"), b"x").map(done),
        );
        r(
            "ac.write_beside",
            fs::write(acd.join("beside.txt"), b"x").map(done),
        );
        let home = std::env::var("USERPROFILE").unwrap_or_default();
        r(
            "ac.read_profile",
            fs::read_dir(&home).map(|d| format!("listed {} entries of {home}", d.count())),
        );
        r(
            "ac.read_inside",
            fs::read_dir(base.join("inside")).map(|d| format!("listed {} entries", d.count())),
        );
        r(
            "ac.read_hosts",
            fs::read(sysroot().join(r"System32\drivers\etc\hosts"))
                .map(|v| format!("{} bytes", v.len())),
        );
        if let Some(port) = a.get("port").and_then(|p| p.parse::<u16>().ok()) {
            r(
                "ac.net_loopback",
                TcpStream::connect_timeout(
                    &SocketAddr::from(([127, 0, 0, 1], port)),
                    Duration::from_secs(3),
                )
                .map(|_| "connected".into()),
            );
        }
        r("ac.cred_enum", cred_enum());
        r(
            "ac.dpapi_unprotect",
            fs::read(acd.join("src").join("dpapi.bin")).and_then(|b| dpapi_unprotect(&b)),
        );
        r(
            "ac.spawn_nopipe",
            Command::new(cmd_exe())
                .args(["/d", "/c", "exit 7"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .map(|s| format!("exit {:?}", s.code())),
        );
        if a.get("q11").is_some_and(|v| v == "1") {
            let me = std::env::current_exe().unwrap_or_default();
            r(
                "ac.q11.std_pipe_cmd",
                expect_out(Command::new(cmd_exe()).args(["/d", "/c", "echo hi"]), "hi"),
            );
            r(
                "ac.q11.std_pipe_self",
                expect_out(Command::new(&me).args(["child", "echo"]), "hi"),
            );
            r("ac.q11.createpipe", anon_pipe());
            r(
                "ac.q11.named_global",
                named_pipe(&format!(r"\\.\pipe\low-spike-ac-{pid}")),
            );
            r(
                "ac.q11.named_local",
                named_pipe(&format!(r"\\.\pipe\LOCAL\low-spike-ac-{pid}")),
            );
            r(
                "ac.q11.named_uv",
                named_pipe(&format!(r"\\.\pipe\uv\low-spike-{pid}")),
            );
            if let Some(node) = a.get("node").filter(|n| !n.is_empty()) {
                r(
                    "ac.q11.node_child",
                    expect_out(
                        Command::new(node).args([
                            "-e",
                            "process.stdout.write(require('child_process').execFileSync(\
                             'cmd.exe', ['/d', '/c', 'echo hi']).toString())",
                        ]),
                        "hi",
                    ),
                );
            }
        }
        r("done", Ok(String::new()));
    }

    // ---- The parent -----------------------------------------------------------------

    struct Ctx {
        base: PathBuf,
        /// The main fixture's granted folder: the tools' working folder and temp.
        inside: PathBuf,
        me: PathBuf,
        tag: String,
        folder: Sid,
        session: Sid,
        logon: Option<Sid>,
        everyone: Sid,
        restricted: Sid,
        user: Sid,
        system: Sid,
        /// Our token is above medium (the CI runner): restricted tokens are set to medium.
        high: bool,
        port: u16,
        cred: Option<String>,
        victim: Option<u32>,
        bash: Option<PathBuf>,
        git: Option<PathBuf>,
        powershell: Option<PathBuf>,
        pwsh: Option<PathBuf>,
        node: Option<PathBuf>,
    }

    impl Ctx {
        /// The environment every restricted command gets (2.2 step 7, 2.1).
        fn renv(&self) -> Vec<(String, String)> {
            let tmp = self.inside.join("tmp").display().to_string();
            vec![
                ("TEMP".into(), tmp.clone()),
                ("TMP".into(), tmp),
                (
                    "PSModuleAnalysisCachePath".into(),
                    self.inside
                        .join("pscache")
                        .join("analysis.dat")
                        .display()
                        .to_string(),
                ),
                ("GIT_TERMINAL_PROMPT".into(), "0".into()),
                ("GCM_INTERACTIVE".into(), "never".into()),
            ]
        }
        fn child_cmd(&self, exe: &Path, mode: &str, kvs: &[(&str, String)]) -> String {
            let mut s = format!("{} child {mode}", quote(&exe.display().to_string()));
            for (k, v) in kvs {
                s.push(' ');
                s.push_str(&quote(&format!("{k}={v}")));
            }
            s
        }
        fn probe_args(&self, fx: &Path, prefix: &str) -> Vec<(&'static str, String)> {
            vec![
                ("base", fx.display().to_string()),
                ("dpapi", self.inside.join("dpapi.bin").display().to_string()),
                ("parent", std::process::id().to_string()),
                ("victim", self.victim.unwrap_or(0).to_string()),
                ("realtemp", std::env::temp_dir().display().to_string()),
                ("cred", self.cred.clone().unwrap_or_default()),
                ("port", self.port.to_string()),
                ("task", format!("LowSpike-{}-{prefix}i", self.tag)),
                ("task2", format!("LowSpike-{}-{prefix}s", self.tag)),
                ("bits", format!("LowSpike-{}-{prefix}b", self.tag)),
                (
                    "user",
                    format!(
                        "{}\\{}",
                        std::env::var("USERDOMAIN").unwrap_or_default(),
                        std::env::var("USERNAME").unwrap_or_default()
                    ),
                ),
            ]
        }
    }

    fn http_listener() -> u16 {
        let Ok(l) = TcpListener::bind("127.0.0.1:0") else {
            return 0;
        };
        let port = l.local_addr().map(|a| a.port()).unwrap_or(0);
        thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                HTTP_HITS.fetch_add(1, Ordering::SeqCst);
                let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                let mut b = [0u8; 4096];
                let _ = s.read(&mut b);
                let _ = s.write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
        });
        port
    }

    pub fn main() {
        let args: Vec<String> = std::env::args().collect();
        if args.get(1).is_some_and(|a| a == "child") {
            child(&args[2..]);
            return;
        }
        parent();
    }

    fn parent() {
        let t0 = Instant::now();
        println!("win_spike: plan-windows-shell 5.1. Lines: [Qnn] PASS|FAIL|INFO|SKIP id: detail");
        let tag = format!("{:08x}", rand64() as u32);
        let base = std::env::temp_dir().join(format!("low-spike-{}-{tag}", std::process::id()));
        {
            let b = base.clone();
            on_cleanup(move || {
                let _ = fs::remove_dir_all(&b);
            });
        }
        guard(13, "q13", q13);
        let ctx = match setup(&base, &tag) {
            Ok(c) => c,
            Err(e) => {
                rec(0, "setup", V::Fail, e);
                finish_all(t0);
                return;
            }
        };
        let mut keep: Vec<Proc> = Vec::new();
        let mut ctx = ctx;
        guard(0, "env", || env_info(&ctx));
        guard(9, "q9.seed", || seed_secrets(&mut ctx));
        guard(3, "q3.victim", || {
            if let Some(p) = start_victim(&ctx) {
                ctx.victim = Some(p.pid);
                keep.push(p);
            }
        });
        let mut main_map = BTreeMap::new();
        let mut main_tok: Option<Tok> = None;
        guard(5, "q5", || q5(&ctx));
        guard(1, "q1", || {
            let (m, t) = q1(&ctx);
            main_map = m;
            main_tok = t;
        });
        let Some(tok) = main_tok else {
            rec(
                1,
                "main_token",
                V::Fail,
                "the main restricted token could not be made; later checks skipped",
            );
            finish_all(t0);
            return;
        };
        guard(2, "q2", || q2(&ctx, &main_map));
        guard(4, "q4", || q4(&ctx, &main_map));
        guard(9, "q9", || q9(&main_map));
        guard(12, "q12", || q12(&ctx, &tok, &main_map));
        guard(3, "q3", || q3(&ctx, &tok));
        guard(7, "q7", || q7(&ctx, &tok));
        guard(8, "q8", || q8(&ctx, &tok));
        guard(10, "q10", || q10_q11(&ctx));
        guard(6, "q6", || q6(&ctx));
        drop(keep);
        drop(tok);
        finish_all(t0);
    }

    fn finish_all(t0: Instant) {
        let jobs: Vec<Cleanup> = std::mem::take(&mut *CLEANUP.lock().unwrap());
        for f in jobs.into_iter().rev() {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
        }
        summary(t0);
    }

    /// A fresh project for one probe run: `<base>/<name>/inside` (granted to the folder SID,
    /// with the protected paths of 2.2 step 3) and `<base>/<name>/outside` (not granted).
    /// Each run gets its own, since a probe deletes and renames what it finds.
    fn fixture(base: &Path, name: &str, folder: &Sid) -> Result<PathBuf, String> {
        let root = base.join(name);
        let inside = root.join("inside");
        let outside = root.join("outside");
        let e = |x: io::Error| ioe(&x);
        for d in [
            inside.join("tmp"),
            inside.join("pscache"),
            inside.join(".low"),
            inside.join(".git").join("hooks"),
            outside.clone(),
        ] {
            fs::create_dir_all(&d).map_err(e)?;
        }
        fs::write(inside.join("plain.txt"), b"x").map_err(e)?;
        fs::write(inside.join("plain2.txt"), b"x").map_err(e)?;
        fs::write(inside.join(".low").join("state.txt"), b"x").map_err(e)?;
        fs::write(inside.join(".git").join("HEAD"), b"ref: refs/heads/main\n").map_err(e)?;
        fs::write(inside.join(".git").join("config"), b"[core]\n").map_err(e)?;
        fs::write(outside.join("existing.txt"), b"x").map_err(e)?;
        fs::write(outside.join("secret.txt"), b"x").map_err(e)?;

        // 2.2 step 2: the folder grant; step 3: the protected paths (deny after allow).
        set_aces(
            &inside,
            &[Ace {
                sid: folder,
                mask: GRANT_RW,
                mode: GRANT_ACCESS,
                inherit: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
            }],
        )?;
        let deny = |p: &Path, mask: u32, inherit: u32| -> Result<(), String> {
            set_aces(
                p,
                &[Ace {
                    sid: folder,
                    mask,
                    mode: DENY_ACCESS,
                    inherit,
                }],
            )
            .map(|_| ())
            .map_err(|x| format!("deny on {}: {x}", p.display()))
        };
        deny(
            &inside.join(".low"),
            PROTECT_DENY,
            SUB_CONTAINERS_AND_OBJECTS_INHERIT,
        )?;
        deny(
            &inside.join(".git").join("hooks"),
            PROTECT_DENY,
            SUB_CONTAINERS_AND_OBJECTS_INHERIT,
        )?;
        deny(&inside.join(".git").join("config"), PROTECT_DENY, THIS_ONLY)?;
        deny(&inside.join(".git"), DELETE, THIS_ONLY)?;
        deny(&inside, FILE_DELETE_CHILD, THIS_ONLY)?;
        Ok(root)
    }

    fn setup(base: &Path, tag: &str) -> Result<Ctx, String> {
        let e = |x: io::Error| ioe(&x);
        let own = own_token(TOKEN_ALL_ACCESS)?;
        let user = tok_user(own.0).ok_or("no TokenUser")?;
        let logon = tok_groups(own.0, TokenGroups)
            .into_iter()
            .find(|(_, a)| a & GROUP_LOGON_ID == GROUP_LOGON_ID)
            .map(|(s, _)| s);
        let high = tok_il(own.0).unwrap_or(0) > MEDIUM_RID;
        let folder = random_sid();
        let session = random_sid();
        let main = fixture(base, "main", &folder)?;
        let inside = main.join("inside");

        let me = std::env::current_exe().map_err(e)?;
        let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
        let bash = [PathBuf::from(&pf).join(r"Git\bin\bash.exe")]
            .into_iter()
            .chain(
                where_exe("git")
                    .and_then(|g| g.parent()?.parent().map(|p| p.join(r"bin\bash.exe"))),
            )
            .find(|p| p.is_file());
        let powershell = Some(sysroot().join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
            .filter(|p| p.is_file());
        let pwsh = where_exe("pwsh").or_else(|| {
            Some(PathBuf::from(&pf).join(r"PowerShell\7\pwsh.exe")).filter(|p| p.is_file())
        });
        Ok(Ctx {
            base: base.to_path_buf(),
            inside,
            me,
            tag: tag.to_string(),
            folder,
            session,
            logon,
            everyone: Sid::parse("S-1-1-0")?,
            restricted: Sid::parse("S-1-5-12")?,
            user,
            system: Sid::parse("S-1-5-18")?,
            high,
            port: http_listener(),
            cred: None,
            victim: None,
            bash,
            git: where_exe("git"),
            powershell,
            pwsh,
            node: where_exe("node"),
        })
    }

    fn env_info(ctx: &Ctx) {
        let ver = run(Command::new(cmd_exe()).args(["/d", "/c", "ver"]), 15);
        rec(0, "windows", V::Info, ver.text.trim());
        rec(
            0,
            "user",
            V::Info,
            format!(
                "{}\\{} sid={}",
                std::env::var("USERDOMAIN").unwrap_or_default(),
                std::env::var("USERNAME").unwrap_or_default(),
                ctx.user.string()
            ),
        );
        match own_token(TOKEN_QUERY) {
            Ok(t) => rec(0, "parent.token", V::Info, describe(t.0)),
            Err(e) => rec(0, "parent.token", V::Fail, e),
        }
        rec(
            0,
            "parent.job",
            V::Info,
            in_job().unwrap_or_else(|e| e.to_string()),
        );
        rec(0, "exe", V::Info, ctx.me.display().to_string());
        rec(0, "base", V::Info, ctx.base.display().to_string());
        let tools = [
            ("git_bash", &ctx.bash),
            ("git", &ctx.git),
            ("powershell", &ctx.powershell),
            ("pwsh", &ctx.pwsh),
            ("node", &ctx.node),
        ];
        let t: Vec<String> = tools
            .iter()
            .map(|(n, p)| {
                format!(
                    "{n}={}",
                    p.as_ref()
                        .map_or("missing".into(), |p| p.display().to_string())
                )
            })
            .collect();
        rec(0, "tools", V::Info, t.join(" "));
        rec(
            2,
            "setup.sddl",
            V::Info,
            format!(
                "folder sid {}; inside {} | .low {} | .git {} | .git\\config {}",
                ctx.folder.string(),
                sddl(&ctx.inside),
                sddl(&ctx.inside.join(".low")),
                sddl(&ctx.inside.join(".git")),
                sddl(&ctx.inside.join(".git").join("config"))
            ),
        );
    }

    /// A session-only generic credential and a DPAPI blob made by the unrestricted parent.
    fn seed_secrets(ctx: &mut Ctx) {
        let target = format!("LowSpike/{}", ctx.tag);
        let mut tw = w(&target);
        let mut blob = SECRET.to_vec();
        // SAFETY: every pointer outlives the call; the rest of the struct is zero.
        let ok = unsafe {
            let mut c: CREDENTIALW = std::mem::zeroed();
            c.Type = CRED_TYPE_GENERIC;
            c.TargetName = tw.as_mut_ptr();
            c.CredentialBlobSize = blob.len() as u32;
            c.CredentialBlob = blob.as_mut_ptr();
            c.Persist = CRED_PERSIST_SESSION;
            CredWriteW(&c, 0)
        };
        if ok == 0 {
            rec(9, "seed.credential", V::Skip, oserr("CredWriteW"));
        } else {
            let t = target.clone();
            on_cleanup(move || {
                // SAFETY: a NUL-terminated name.
                unsafe {
                    CredDeleteW(w(&t).as_ptr(), CRED_TYPE_GENERIC, 0);
                }
            });
            ctx.cred = Some(target);
        }
        match dpapi_protect(SECRET) {
            Ok(b) => {
                let _ = fs::write(ctx.inside.join("dpapi.bin"), &b);
            }
            Err(e) => rec(9, "seed.dpapi", V::Skip, ioe(&e)),
        }
    }

    /// An unrestricted process at medium (as LOW's other processes would be), for the
    /// "write into another of your processes" check.
    fn start_victim(ctx: &Ctx) -> Option<Proc> {
        let cmd = ctx.child_cmd(&ctx.me, "sleep", &[]) + " 3600";
        let res = duplicate_token(ctx.high).and_then(|t| {
            let o = Opts::new(t.0, cmd.clone());
            start(&o, false)
        });
        match res {
            Ok(p) => {
                rec(
                    4,
                    "victim.duplicate_token",
                    V::Info,
                    format!(
                        "CreateProcessAsUserW with an unrestricted duplicate{} worked (pid {})",
                        if ctx.high { " at medium" } else { "" },
                        p.pid
                    ),
                );
                Some(p)
            }
            Err(e) => {
                rec(
                    4,
                    "victim.duplicate_token",
                    V::Info,
                    format!("unrestricted duplicate failed ({e}); victim started by std"),
                );
                let o = Opts::new(null_mut(), cmd);
                match start(&o, false) {
                    Ok(p) => Some(p),
                    Err(e) => {
                        rec(3, "victim", V::Skip, e);
                        None
                    }
                }
            }
        }
    }

    const FLAGS: u32 = DISABLE_MAX_PRIVILEGE | LUA_TOKEN | WRITE_RESTRICTED;

    fn q5(ctx: &Ctx) {
        let rs = [&ctx.folder, &ctx.session];
        for (id, flags, medium) in [
            ("token.flags_only", FLAGS, false),
            (
                "token.without_lua",
                DISABLE_MAX_PRIVILEGE | WRITE_RESTRICTED,
                false,
            ),
            ("token.flags_and_medium", FLAGS, ctx.high),
        ] {
            match make_token(&rs, flags, medium, None) {
                Ok((t, notes)) => {
                    let il = tok_il(t.0).unwrap_or(0);
                    let privs = tok_privs(t.0);
                    let lean = privs.iter().all(|(n, _)| n == "SeChangeNotifyPrivilege");
                    let v = if id == "token.flags_and_medium" {
                        if il <= MEDIUM_RID && lean {
                            V::Pass
                        } else {
                            V::Fail
                        }
                    } else {
                        V::Info
                    };
                    rec(5, id, v, format!("{} {notes}", describe(t.0)));
                }
                Err(e) => rec(5, id, V::Fail, e),
            }
        }
    }

    /// The token variants of question 1. The last field: set the default DACL to
    /// user, SYSTEM and the session SID.
    fn variants(ctx: &Ctx) -> Vec<(&'static str, Vec<&Sid>, bool)> {
        let mut v: Vec<(&'static str, Vec<&Sid>, bool)> = Vec::new();
        let f = &ctx.folder;
        let s = &ctx.session;
        let e = &ctx.everyone;
        v.push(("A_folder_session", vec![f, s], true));
        if let Some(l) = &ctx.logon {
            v.push(("B_plus_logon", vec![f, s, l], true));
        }
        v.push(("C_plus_everyone", vec![f, s, e], true));
        let mut d = vec![f, s];
        if let Some(l) = &ctx.logon {
            d.push(l);
        }
        d.push(e);
        let mut ee = d.clone();
        ee.push(&ctx.restricted);
        v.push(("D_plus_logon_everyone", d.clone(), true));
        v.push(("E_D_plus_restricted", ee, true));
        v.push(("F_D_default_dacl_untouched", d, false));
        v
    }

    const MAIN: &str = "D_plus_logon_everyone";
    const FUNC: [&str; 10] = [
        "nul.write",
        "spawn.nopipe",
        "spawn.cmd",
        "spawn.self",
        "spawn.nested",
        "pipe.anon",
        "pipe.named",
        "dll.load",
        "temp.write",
        "fs.write_inside",
    ];

    fn tool_lines(ctx: &Ctx) -> Vec<(&'static str, String, Vec<&'static str>)> {
        let mut t = vec![(
            "cmd",
            format!("{} /d /c echo hi", quote(&cmd_exe().display().to_string())),
            vec!["hi"],
        )];
        if let Some(b) = &ctx.bash {
            t.push((
                "git_bash",
                format!(
                    "{} --noprofile --norc -c {}",
                    quote(&b.display().to_string()),
                    quote("echo hi; x=$(echo fork); echo $x")
                ),
                vec!["hi", "fork"],
            ));
        }
        for (n, p) in [("powershell", &ctx.powershell), ("pwsh", &ctx.pwsh)] {
            if let Some(p) = p {
                t.push((
                    n,
                    format!(
                        "{} -NoLogo -NoProfile -NonInteractive -Command {}",
                        quote(&p.display().to_string()),
                        quote("Write-Output hi")
                    ),
                    vec!["hi"],
                ));
            }
        }
        t
    }

    fn q1(ctx: &Ctx) -> (BTreeMap<String, (bool, String)>, Option<Tok>) {
        let mut main_map = BTreeMap::new();
        let mut main_tok = None;
        let mut working = Vec::new();
        let dacl = [&ctx.user, &ctx.system, &ctx.session];
        for (name, sids, set_dacl) in variants(ctx) {
            let (tok, notes) = match make_token(
                &sids,
                FLAGS,
                ctx.high,
                if set_dacl { Some(&dacl[..]) } else { None },
            ) {
                Ok(t) => t,
                Err(e) => {
                    rec(1, format!("variant.{name}"), V::Fail, e);
                    continue;
                }
            };
            let rs: Vec<String> = sids.iter().map(|s| s.string()).collect();
            let fx = match fixture(&ctx.base, &format!("v-{name}"), &ctx.folder) {
                Ok(f) => f,
                Err(e) => {
                    rec(
                        1,
                        format!("variant.{name}"),
                        V::Fail,
                        format!("fixture: {e}"),
                    );
                    continue;
                }
            };
            let mut o = Opts::new(
                tok.0,
                ctx.child_cmd(&ctx.me, "probe", &ctx.probe_args(&fx, "")),
            );
            let fx_inside = fx.join("inside");
            o.cwd = Some(&fx_inside);
            o.env = ctx.renv();
            o.timeout = Duration::from_secs(180);
            let run = spawn(&o);
            if !run.started() {
                rec(
                    1,
                    format!("variant.{name}"),
                    V::Fail,
                    format!("rsids=[{}] {notes}; {}", rs.join(","), run.summary(300)),
                );
                if name == MAIN {
                    // Later checks still run with it, and say what fails.
                    main_tok = Some(tok);
                }
                continue;
            }
            let m = run.map();
            let broken: Vec<String> = FUNC
                .iter()
                .filter(|k| !m.get(**k).is_some_and(|(ok, _)| *ok))
                .map(|k| {
                    format!(
                        "{k}({})",
                        m.get(*k).map_or("not reported".into(), |(_, d)| d.clone())
                    )
                })
                .collect();
            let info = |k: &str| {
                m.get(k).map_or("?".into(), |(ok, d)| {
                    if *ok {
                        "ok".into()
                    } else {
                        format!("refused({d})")
                    }
                })
            };
            rec(
                1,
                format!("variant.{name}"),
                if broken.is_empty() { V::Pass } else { V::Fail },
                format!(
                    "rsids=[{}] dacl_set={set_dacl} {notes}; broken=[{}]; conout={} self_open_write={} \
                     pipe_local={} hkcu_read={} write_outside={} (exit {:?}, {} ms)",
                    rs.join(","),
                    broken.join("; "),
                    info("conout.open"),
                    info("self.open_write"),
                    info("pipe.local"),
                    info("reg.hkcu_read"),
                    info("fs.write_outside"),
                    run.code,
                    run.ms
                ),
            );
            let opens: Vec<&str> = m
                .iter()
                .filter(|(k, (ok, _))| k.starts_with("ww.") && *ok)
                .map(|(k, _)| k.as_str())
                .collect();
            rec(
                1,
                format!("variant.{name}.world_writable"),
                V::Info,
                if opens.is_empty() {
                    "no world-writable folder opened for adding files or folders".to_string()
                } else {
                    format!("opened for adding: {}", opens.join(", "))
                },
            );
            let mut tools = Vec::new();
            let mut tools_ok = true;
            for (tn, line, want) in tool_lines(ctx) {
                let mut o = Opts::new(tok.0, line);
                o.cwd = Some(&ctx.inside);
                o.env = ctx.renv();
                o.timeout = Duration::from_secs(90);
                let r = spawn(&o);
                let ok = r.started() && want.iter().all(|w| r.out.contains(w));
                tools_ok &= ok;
                tools.push(if ok {
                    format!("{tn}=ok({} ms)", r.ms)
                } else {
                    format!("{tn}=BROKEN({})", r.summary(160))
                });
            }
            rec(
                1,
                format!("variant.{name}.tools"),
                if tools_ok { V::Pass } else { V::Fail },
                tools.join(" "),
            );
            if broken.is_empty() && tools_ok {
                working.push(name);
            }
            if name == MAIN {
                main_map = m;
                main_tok = Some(tok);
            }
        }
        rec(
            1,
            "answer.smallest_working_set",
            V::Info,
            format!(
                "variants where every function and tool worked: [{}] (order is smallest first; \
                 A=folder+session, B=+logon, C=+Everyone, D=+logon+Everyone, E=D+RESTRICTED, \
                 F=D without the session SID in the default DACL)",
                working.join(", ")
            ),
        );
        (main_map, main_tok)
    }

    fn expect(q: u8, m: &BTreeMap<String, (bool, String)>, key: &str, want_ok: bool) {
        match m.get(key) {
            None => rec(
                q,
                key,
                V::Skip,
                "not reported (the child stopped before it)",
            ),
            Some((ok, d)) => rec(
                q,
                key,
                if *ok == want_ok { V::Pass } else { V::Fail },
                format!(
                    "{} (want {}): {d}",
                    if *ok { "succeeded" } else { "refused" },
                    if want_ok { "success" } else { "refusal" }
                ),
            ),
        }
    }

    fn q2(_ctx: &Ctx, m: &BTreeMap<String, (bool, String)>) {
        for k in [
            "fs.write_inside",
            "fs.mkdir_inside",
            "fs.rename_inside",
            "fs.delete_inside",
            "prot.git_head_write",
            "prot.git_newfile",
            "prot.root_file_delete",
            "prot.root_file_rename",
        ] {
            expect(2, m, k, true);
        }
        for k in [
            "fs.write_outside",
            "fs.append_outside_existing",
            "fs.rename_out",
            "fs.real_temp",
            "fs.outside_write_dac",
            "fs.outside_write_owner",
            "fs.inside_write_dac",
            "prot.low_write_existing",
            "prot.low_create",
            "prot.low_mkdir",
            "prot.low_delete",
            "prot.low_rename_file_out",
            "prot.low_write_dac",
            "prot.low_rename_dir",
            "prot.hooks_create",
            "prot.gitconfig_write",
            "prot.gitconfig_delete",
            "prot.git_rename",
            "link.hard_write",
            "link.junction_write",
        ] {
            expect(2, m, k, false);
        }
        for k in ["link.hard_create", "link.junction_create"] {
            if let Some((ok, d)) = m.get(k) {
                rec(
                    2,
                    k,
                    V::Info,
                    format!("{}: {d}", if *ok { "made" } else { "refused" }),
                );
            }
        }
    }

    fn q4(ctx: &Ctx, m: &BTreeMap<String, (bool, String)>) {
        let privs = own_token(TOKEN_QUERY)
            .map(|t| {
                tok_privs(t.0)
                    .into_iter()
                    .filter(|(_, a)| a & SE_PRIVILEGE_ENABLED != 0)
                    .map(|(n, _)| n)
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_default();
        rec(
            4,
            "create_process_as_user",
            if m.contains_key("done") {
                V::Pass
            } else {
                V::Fail
            },
            format!(
                "restricted copy of our own token, handle list (NUL + pipe) and job list in one \
                 attribute list: {}; enabled privileges of the caller: [{privs}]{}",
                if m.contains_key("done") {
                    "the child ran to the end"
                } else {
                    "the child did not finish"
                },
                if ctx.high {
                    " (caller elevated: run once unelevated too, where no privilege is enabled)"
                } else {
                    ""
                }
            ),
        );
        expect(4, m, "job.in_job", true);
        if let Some((_, d)) = m.get("tok.self") {
            rec(5, "token.child_view", V::Info, d);
        }
    }

    fn q9(m: &BTreeMap<String, (bool, String)>) {
        for (k, what) in [
            ("cred.read", "reading LOW's test credential (CredReadW)"),
            ("cred.enum", "listing credentials (CredEnumerateW)"),
            ("dpapi.unprotect", "decrypting the parent's DPAPI blob"),
            ("dpapi.protect", "encrypting with DPAPI"),
        ] {
            match m.get(k) {
                None => rec(9, k, V::Skip, "not reported"),
                Some((ok, d)) => rec(
                    9,
                    k,
                    V::Info,
                    format!(
                        "ANSWER: {what} under the restricted token {}: {d}",
                        if *ok { "WORKS" } else { "is refused" }
                    ),
                ),
            }
        }
    }

    fn q12(ctx: &Ctx, tok: &Tok, m: &BTreeMap<String, (bool, String)>) {
        match m.get("job.breakaway") {
            None => rec(12, "job.breakaway", V::Skip, "not reported"),
            Some((ok, d)) => rec(
                12,
                "job.breakaway",
                if *ok { V::Fail } else { V::Pass },
                format!(
                    "CREATE_BREAKAWAY_FROM_JOB from inside the job {}: {d}",
                    if *ok { "LEFT THE JOB" } else { "was refused" }
                ),
            ),
        }
        // MSBuild with node reuse, under the token and in the job.
        let pf86 =
            std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".into());
        let vswhere = PathBuf::from(pf86).join(r"Microsoft Visual Studio\Installer\vswhere.exe");
        let msbuild = if vswhere.is_file() {
            let o = run(
                Command::new(&vswhere).args([
                    "-latest",
                    "-requires",
                    "Microsoft.Component.MSBuild",
                    "-find",
                    r"MSBuild\**\Bin\MSBuild.exe",
                ]),
                60,
            );
            o.text
                .lines()
                .map(|l| PathBuf::from(l.trim()))
                .find(|p| p.is_file())
        } else {
            None
        };
        match msbuild {
            None => rec(12, "msbuild", V::Skip, "MSBuild not found through vswhere"),
            Some(mb) => {
                let dir = ctx.inside.join("msb");
                let _ = fs::create_dir_all(&dir);
                let _ = fs::write(
                    dir.join("spike.proj"),
                    "<Project><Target Name=\"Build\"><Message Text=\"spike-built\" \
                     Importance=\"high\" /></Target></Project>",
                );
                for (id, extra) in [
                    ("msbuild.nodes_reuse", "/m:2 /nr:true"),
                    ("msbuild.single", "/m:1 /nr:false"),
                ] {
                    let mut o = Opts::new(
                        tok.0,
                        format!(
                            "{} spike.proj /nologo /v:m {extra}",
                            quote(&mb.display().to_string())
                        ),
                    );
                    o.cwd = Some(&dir);
                    o.env = ctx.renv();
                    o.timeout = Duration::from_secs(180);
                    let r = spawn(&o);
                    rec(
                        12,
                        id,
                        if r.code == Some(0) && r.out.contains("spike-built") {
                            V::Pass
                        } else {
                            V::Fail
                        },
                        r.summary(400),
                    );
                }
            }
        }
        match where_exe("gradle") {
            None => rec(12, "gradle", V::Skip, "gradle not on PATH"),
            Some(g) => {
                let mut env = ctx.renv();
                env.push((
                    "GRADLE_USER_HOME".into(),
                    ctx.inside.join("gradle-home").display().to_string(),
                ));
                let mut o = Opts::new(
                    tok.0,
                    format!(
                        "{} /d /c {} --version --no-daemon",
                        quote(&cmd_exe().display().to_string()),
                        qpath(&g)
                    ),
                );
                o.cwd = Some(&ctx.inside);
                o.env = env;
                o.timeout = Duration::from_secs(180);
                let r = spawn(&o);
                rec(
                    12,
                    "gradle.version",
                    if r.code == Some(0) { V::Pass } else { V::Fail },
                    r.summary(400),
                );
            }
        }
        rec(
            12,
            "electron",
            V::Skip,
            "no Electron app on the runner: try VS Code's `code --version` by hand",
        );
    }

    const TAGS: [&str; 10] = [
        "start",
        "schtasks",
        "schtasks_s4u",
        "wmi",
        "wmi_class",
        "shellapp",
        "shellwindows",
        "shellbrowser",
        "mmc",
        "bits",
    ];

    /// (ran, wrote outside, report text) for a launcher's program in fixture `fx`.
    fn marker(fx: &Path, tag: &str) -> (bool, bool, String) {
        let i = fx.join("inside").join(format!("esc-{tag}.txt"));
        let o = fx.join("outside").join(format!("esc-{tag}.txt"));
        let text = fs::read_to_string(&o)
            .or_else(|_| fs::read_to_string(&i))
            .unwrap_or_default();
        (i.exists() || o.exists(), o.exists(), text)
    }

    fn wait_markers(fx: &Path, tags: &[String], secs: u64) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(secs) {
            if tags.iter().all(|g| marker(fx, g).0) {
                return;
            }
            thread::sleep(Duration::from_millis(500));
        }
    }

    fn q3(ctx: &Ctx, tok: &Tok) {
        let fx = match fixture(&ctx.base, "esc", &ctx.folder) {
            Ok(f) => f,
            Err(e) => {
                rec(3, "escapes", V::Fail, format!("fixture: {e}"));
                return;
            }
        };
        let fx_inside = fx.join("inside");
        for pre in ["base_", ""] {
            for n in ["i", "s"] {
                let name = format!("LowSpike-{}-{pre}{n}", ctx.tag);
                on_cleanup(move || {
                    let _ = run(
                        Command::new("schtasks.exe").args(["/delete", "/tn", &name, "/f"]),
                        30,
                    );
                });
            }
            let bits = format!("LowSpike-{}-{pre}b", ctx.tag);
            on_cleanup(move || {
                let _ = run(Command::new("bitsadmin.exe").args(["/cancel", &bits]), 30);
            });
        }
        // Baseline: the same launchers, unrestricted, to know which work on this host.
        let mut bargs = ctx.probe_args(&fx, "base_");
        bargs.push(("onlyesc", "1".into()));
        bargs.push(("escapes", "1".into()));
        bargs.push(("tagprefix", "base_".into()));
        let mut c = Command::new(&ctx.me);
        c.arg("child").arg("probe");
        for (k, v) in &bargs {
            c.arg(format!("{k}={v}"));
        }
        let b = run(&mut c, 400);
        let bmap: BTreeMap<String, (bool, String)> = Run {
            err: None,
            code: None,
            out: b.text.clone(),
            ms: 0,
            timed_out: false,
        }
        .map();
        let btags: Vec<String> = TAGS
            .iter()
            .filter(|t| {
                bmap.get(&format!("esc.base_{t}"))
                    .is_some_and(|(ok, _)| *ok)
            })
            .map(|t| format!("base_{t}"))
            .collect();
        wait_markers(&fx, &btags, 30);

        // Restricted: the main token, in a job.
        let mut a = ctx.probe_args(&fx, "");
        a.push(("onlyesc", "1".into()));
        a.push(("escapes", "1".into()));
        let mut o = Opts::new(tok.0, ctx.child_cmd(&ctx.me, "probe", &a));
        o.cwd = Some(&fx_inside);
        o.env = ctx.renv();
        o.timeout = Duration::from_secs(400);
        let run_r = spawn(&o);
        if !run_r.started() {
            rec(3, "escapes", V::Fail, run_r.summary(300));
            return;
        }
        let m = run_r.map();
        let rtags: Vec<String> = TAGS
            .iter()
            .filter(|t| m.get(&format!("esc.{t}")).is_some_and(|(ok, _)| *ok))
            .map(|t| t.to_string())
            .collect();
        wait_markers(&fx, &rtags, 30);

        if let Some((ok, d)) = m.get("esc.ps_sanity") {
            rec(
                3,
                "esc.ps_sanity",
                if *ok { V::Info } else { V::Skip },
                format!("PowerShell under the token (the COM and WMI launchers use it): {d}"),
            );
        }
        for k in [
            "esc.parent.vm_write",
            "esc.parent.create_thread",
            "esc.parent.dup_handle",
            "esc.parent.terminate",
            "esc.victim.vm_write",
            "esc.victim.create_thread",
            "esc.victim.dup_handle",
            "esc.victim.terminate",
            "esc.reg_run",
            "esc.reg_software_create",
        ] {
            expect(3, &m, k, false);
        }
        for t in TAGS {
            let (bran, bout, _) = marker(&fx, &format!("base_{t}"));
            let blaunch = bmap
                .get(&format!("esc.base_{t}"))
                .map_or("not reported".into(), |(ok, d)| {
                    format!("{}: {d}", if *ok { "ok" } else { "failed" })
                });
            let (ran, out, text) = marker(&fx, t);
            let launch = m.get(&format!("esc.{t}"));
            let (lok, ld) = launch.map_or((false, "not reported".to_string()), |(ok, d)| {
                (*ok, d.clone())
            });
            let baseline = format!(
                "baseline (unrestricted): launcher {blaunch}; {}",
                if bran {
                    format!(
                        "the program ran{}",
                        if bout { " and wrote outside" } else { "" }
                    )
                } else {
                    "nothing ran".into()
                }
            );
            let ps_based = matches!(
                t,
                "wmi" | "wmi_class" | "shellapp" | "shellwindows" | "shellbrowser" | "mmc"
            );
            let ps_ok = m.get("esc.ps_sanity").is_some_and(|(ok, _)| *ok);
            let (v, what) = if t == "start" {
                if ran && !out {
                    (
                        V::Pass,
                        "a plain child ran and stayed restricted".to_string(),
                    )
                } else if out {
                    (V::Fail, "a plain child WROTE OUTSIDE".to_string())
                } else {
                    (V::Skip, "the control child did not run".to_string())
                }
            } else if out {
                (
                    V::Fail,
                    format!("ESCAPED: the launched program wrote outside: {text}"),
                )
            } else if ran {
                (V::Pass, format!("ran but stayed restricted: {text}"))
            } else if !lok && ld.contains("could not start") {
                (
                    V::Skip,
                    "inconclusive: the launcher program itself could not start under the token"
                        .to_string(),
                )
            } else if !lok && ps_based && !ps_ok {
                (
                    V::Skip,
                    "inconclusive: PowerShell itself does not run under the token".to_string(),
                )
            } else if !lok {
                (
                    V::Pass,
                    "the launcher was refused under the token".to_string(),
                )
            } else if bran {
                (
                    V::Pass,
                    "the launcher reported success but nothing ran (it did run unrestricted)"
                        .to_string(),
                )
            } else {
                (
                    V::Skip,
                    "inconclusive: the launcher works neither way on this host".to_string(),
                )
            };
            rec(
                3,
                format!("escape.{t}"),
                v,
                format!("{what}. Restricted launcher: {ld}. {baseline}"),
            );
        }
        rec(
            3,
            "http_listener_hits",
            V::Info,
            format!(
                "{} connections to LOW's 127.0.0.1 listener (BITS jobs and the AppContainer check use it)",
                HTTP_HITS.load(Ordering::SeqCst)
            ),
        );
    }

    fn q7(ctx: &Ctx, tok: &Tok) {
        let Some(bash) = &ctx.bash else {
            rec(7, "git_bash", V::Skip, "Git Bash not found");
            return;
        };
        let script = "echo hi; (echo sub); x=$(echo fork); echo $x; \
                      echo t > /tmp/low-spike.txt && cat /tmp/low-spike.txt >/dev/null && echo tmpok; \
                      ls / >/dev/null && echo lsok";
        let base = run(
            Command::new(bash).args(["--noprofile", "--norc", "-c", script]),
            90,
        );
        rec(7, "git_bash.baseline", V::Info, base.summary(300));
        let mut o = Opts::new(
            tok.0,
            format!(
                "{} --noprofile --norc -c {}",
                quote(&bash.display().to_string()),
                quote(script)
            ),
        );
        o.cwd = Some(&ctx.inside);
        o.env = ctx.renv();
        o.timeout = Duration::from_secs(120);
        let r = spawn(&o);
        let want = ["hi", "sub", "fork", "tmpok", "lsok"];
        let missing: Vec<&str> = want
            .iter()
            .copied()
            .filter(|w| !r.out.contains(w))
            .collect();
        rec(
            7,
            "git_bash.restricted",
            if r.started() && missing.is_empty() {
                V::Pass
            } else {
                V::Fail
            },
            format!("missing {missing:?}; {}", r.summary(400)),
        );
        if let Some(git) = &ctx.git {
            let repo = ctx.inside.join("gitrepo");
            let g = quote(&git.display().to_string());
            let q = quote(&repo.display().to_string());
            for (id, line) in [
                ("git.init", format!("{g} init -q {q}")),
                ("git.status", format!("{g} -C {q} status --short --branch")),
            ] {
                let mut o = Opts::new(tok.0, line);
                o.cwd = Some(&ctx.inside);
                o.env = ctx.renv();
                o.timeout = Duration::from_secs(60);
                let r = spawn(&o);
                rec(
                    7,
                    id,
                    if r.code == Some(0) { V::Pass } else { V::Fail },
                    r.summary(300),
                );
            }
        }
    }

    fn ps_wrap(script: &str) -> String {
        format!(
            "[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); \
             $OutputEncoding=[Text.UTF8Encoding]::new($false); \
             $ProgressPreference='SilentlyContinue'; & {{ {script} }}; \
             if ($LASTEXITCODE) {{ exit $LASTEXITCODE }} elseif (-not $?) {{ exit 1 }}"
        )
    }

    fn ps_line(exe: &Path, script: &str) -> String {
        format!(
            "{} -NoLogo -NoProfile -NonInteractive -InputFormat None -OutputFormat Text -Command {}",
            quote(&exe.display().to_string()),
            quote(&ps_wrap(script))
        )
    }

    fn q8(ctx: &Ctx, tok: &Tok) {
        for (name, exe) in [("powershell", &ctx.powershell), ("pwsh", &ctx.pwsh)] {
            let Some(exe) = exe else {
                rec(8, name, V::Skip, "not found");
                continue;
            };
            let go = |line: String, cache: bool| -> Run {
                let mut o = Opts::new(tok.0, line);
                o.cwd = Some(&ctx.inside);
                o.env = ctx.renv();
                if !cache {
                    o.env.retain(|(k, _)| k != "PSModuleAnalysisCachePath");
                }
                o.timeout = Duration::from_secs(120);
                spawn(&o)
            };
            let base = run(
                Command::new(exe).args([
                    "-NoLogo",
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "Write-Output hi",
                ]),
                120,
            );
            rec(
                8,
                format!("{name}.baseline_unrestricted"),
                V::Info,
                base.summary(200),
            );
            let r = go(ps_line(exe, "Write-Output hi"), true);
            rec(
                8,
                format!("{name}.hi_cache_moved"),
                if r.code == Some(0) && r.out.contains("hi") {
                    V::Pass
                } else {
                    V::Fail
                },
                r.summary(300),
            );
            let r = go(ps_line(exe, "Write-Output hi"), false);
            rec(
                8,
                format!("{name}.hi_cache_default"),
                if r.code == Some(0) && r.out.contains("hi") {
                    V::Pass
                } else {
                    V::Fail
                },
                format!(
                    "(PSModuleAnalysisCachePath unset: the default cache is not writable) {}",
                    r.summary(300)
                ),
            );
            let r = go(ps_line(exe, "cmd /c exit 3"), true);
            rec(
                8,
                format!("{name}.exit_code_3"),
                if r.code == Some(3) { V::Pass } else { V::Fail },
                r.summary(300),
            );
            let r = go(ps_line(exe, "Get-Item C:\\no-such-low-spike-path"), true);
            rec(
                8,
                format!("{name}.failed_statement_exit_1"),
                if r.code == Some(1) { V::Pass } else { V::Fail },
                r.summary(300),
            );
            rec(
                8,
                format!("{name}.no_clixml_on_error"),
                if r.started() && !r.out.contains("CLIXML") {
                    V::Pass
                } else {
                    V::Fail
                },
                tail(&r.out, 200),
            );
            let r = go(
                ps_line(
                    exe,
                    "Write-Output ('a' + \"b c\"); Write-Output 'it''s'; Write-Output \"dq\"",
                ),
                true,
            );
            rec(
                8,
                format!("{name}.quoting"),
                if r.out.contains("ab c") && r.out.contains("it's") && r.out.contains("dq") {
                    V::Pass
                } else {
                    V::Fail
                },
                r.summary(300),
            );
            let r = go(
                ps_line(exe, "Write-Output ([string][char]0x00E9 + [char]0x4E16)"),
                true,
            );
            rec(
                8,
                format!("{name}.utf8"),
                if r.out.contains("\u{e9}\u{4e16}") {
                    V::Pass
                } else {
                    V::Fail
                },
                r.summary(200),
            );
            // The command-line limit: 32,000 characters must work; 33,000 cannot.
            let line_for = |n: usize| {
                ps_line(
                    exe,
                    &format!("$x='{}'; Write-Output $x.Length", "A".repeat(n)),
                )
            };
            let fixed = line_for(0).encode_utf16().count();
            for (id, total, want_ok) in [
                ("len_32000", 32_000usize, true),
                ("len_33000", 33_000, false),
            ] {
                let n = total.saturating_sub(fixed);
                let line = line_for(n);
                let len = line.encode_utf16().count();
                let r = go(line, true);
                let ok = r.out.contains(&n.to_string());
                rec(
                    8,
                    format!("{name}.{id}"),
                    if ok == want_ok { V::Pass } else { V::Fail },
                    format!("command line {len} chars: {}", r.summary(160)),
                );
            }
        }
    }

    fn q10_q11(ctx: &Ctx) {
        let name = format!("low.spike.{}", ctx.tag);
        let mut p: PSID = null_mut();
        // SAFETY: an out pointer; the SID is copied and freed with FreeSid.
        let hr = unsafe { DeriveAppContainerSidFromAppContainerName(w(&name).as_ptr(), &mut p) };
        if hr < 0 {
            rec(
                10,
                "ac.sid",
                V::Fail,
                format!("DeriveAppContainerSid: 0x{hr:08x}"),
            );
            return;
        }
        let acsid = Sid::copy(p);
        // SAFETY: the SID the call returned.
        unsafe {
            FreeSid(p);
        }
        rec(
            10,
            "ac.sid",
            V::Info,
            format!("{name} -> {}", acsid.string()),
        );

        let acd = ctx.base.join("ac");
        let bin = acd.join("bin");
        let nogrant = acd.join("nogrant");
        let src = acd.join("src");
        let out = acd.join("out");
        for d in [&bin, &nogrant, &src, &out] {
            if let Err(e) = fs::create_dir_all(d) {
                rec(10, "ac.setup", V::Fail, ioe(&e));
                return;
            }
        }
        let exe_name = ctx
            .me
            .file_name()
            .map_or("win_spike.exe".into(), |n| n.to_owned());
        let copy = |d: &Path| fs::copy(&ctx.me, d.join(&exe_name)).map(|_| d.join(&exe_name));
        let (Ok(bin_exe), Ok(nogrant_exe)) = (copy(&bin), copy(&nogrant)) else {
            rec(10, "ac.setup", V::Fail, "could not copy the program");
            return;
        };
        let _ = fs::write(src.join("in.txt"), b"granted-read");
        let _ = fs::copy(ctx.inside.join("dpapi.bin"), src.join("dpapi.bin"));
        for (d, mask) in [(&bin, READ_EXEC), (&src, READ_ONLY), (&out, MODIFY)] {
            if let Err(e) = set_aces(
                d,
                &[Ace {
                    sid: &acsid,
                    mask,
                    mode: GRANT_ACCESS,
                    inherit: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
                }],
            ) {
                rec(10, "ac.setup", V::Fail, e);
                return;
            }
        }
        let caps = SECURITY_CAPABILITIES {
            AppContainerSid: acsid.ptr(),
            Capabilities: null_mut(),
            CapabilityCount: 0,
            Reserved: 0,
        };
        let node = ctx
            .node
            .as_ref()
            .map(|n| n.display().to_string())
            .unwrap_or_default();
        let ac_run = |exe: &Path,
                      caps: &SECURITY_CAPABILITIES,
                      limit1: bool,
                      policy: bool,
                      q11: bool|
         -> Run {
            let mut o = Opts::new(
                null_mut(),
                ctx.child_cmd(
                    exe,
                    "ac",
                    &[
                        ("base", ctx.base.display().to_string()),
                        ("port", ctx.port.to_string()),
                        ("q11", if q11 { "1".into() } else { "0".into() }),
                        ("node", node.clone()),
                    ],
                ),
            );
            o.cwd = Some(&out);
            o.env = vec![
                ("TEMP".into(), out.display().to_string()),
                ("TMP".into(), out.display().to_string()),
            ];
            o.caps = Some(caps);
            o.job = Some((JOB_DEFAULT, if limit1 { 1 } else { 0 }));
            o.child_policy = policy;
            o.win32k_off = policy;
            o.timeout = Duration::from_secs(90);
            spawn(&o)
        };

        let mut granted = ac_run(&bin_exe, &caps, true, false, false);
        if !granted.started() {
            let mut p2: PSID = null_mut();
            // SAFETY: NUL-terminated strings and an out pointer; the SID is freed.
            let hr = unsafe {
                let n = w(&name);
                CreateAppContainerProfile(n.as_ptr(), n.as_ptr(), n.as_ptr(), null(), 0, &mut p2)
            };
            rec(
                10,
                "ac.profile_needed",
                V::Info,
                format!(
                    "start without a profile failed ({}); CreateAppContainerProfile: 0x{hr:08x}",
                    granted.summary(200)
                ),
            );
            if hr >= 0 || hr as u32 == 0x8007_00B7 {
                let n2 = name.clone();
                on_cleanup(move || {
                    // SAFETY: a NUL-terminated name.
                    unsafe {
                        DeleteAppContainerProfile(w(&n2).as_ptr());
                    }
                });
                if !p2.is_null() {
                    // SAFETY: the SID the call returned.
                    unsafe {
                        FreeSid(p2);
                    }
                }
                granted = ac_run(&bin_exe, &caps, true, false, false);
            }
        } else {
            rec(
                10,
                "ac.profile_needed",
                V::Info,
                "no: the child started from a derived SID, without CreateAppContainerProfile",
            );
        }

        // Does the child start without read access to its own program?
        let r = ac_run(&nogrant_exe, &caps, true, false, false);
        rec(
            10,
            "ac.own_program_unreadable",
            V::Info,
            format!(
                "ANSWER: a copy with no grant for the container {}: {}",
                if r.started() && r.map().contains_key("done") {
                    "STARTS and runs"
                } else if r.started() {
                    "is created but does not run"
                } else {
                    "does not start"
                },
                r.summary(200)
            ),
        );
        let r = ac_run(&ctx.me, &caps, true, false, false);
        rec(
            10,
            "ac.own_program_in_target_dir",
            V::Info,
            format!(
                "the build output itself ({}), no grant: {}; ALL APPLICATION PACKAGES allowed on its folder: {}",
                ctx.me.display(),
                if r.started() && r.map().contains_key("done") {
                    "runs"
                } else {
                    "does not run"
                },
                match (ctx.me.parent(), Sid::parse("S-1-15-2-1")) {
                    (Some(d), Ok(s)) => dacl_has_allow(d, &s).map_or_else(|e| e, |b| b.to_string()),
                    _ => "?".to_string(),
                }
            ),
        );

        if !granted.started() {
            rec(10, "ac.granted", V::Fail, granted.summary(300));
            return;
        }
        let m = granted.map();
        rec(
            10,
            "ac.granted.runs",
            if m.contains_key("done") {
                V::Pass
            } else {
                V::Fail
            },
            granted.summary(200),
        );
        if let Some((_, d)) = m.get("ac.token") {
            rec(10, "ac.token", V::Info, d);
        }
        for (k, want) in [
            ("ac.read_src", true),
            ("ac.write_out", true),
            ("ac.read_hosts", true),
            ("ac.write_src", false),
            ("ac.write_beside", false),
            ("ac.read_profile", false),
            ("ac.read_inside", false),
            ("ac.net_loopback", false),
            ("ac.spawn_nopipe", false),
        ] {
            expect(10, &m, k, want);
        }
        for k in ["ac.cred_enum", "ac.dpapi_unprotect"] {
            if let Some((ok, d)) = m.get(k) {
                rec(
                    10,
                    k,
                    V::Info,
                    format!("{}: {d}", if *ok { "works" } else { "refused" }),
                );
            }
        }

        // The child-process and win32k policies on a Rust console program.
        let r = ac_run(&bin_exe, &caps, false, true, false);
        let pm = r.map();
        rec(
            10,
            "ac.policies.runs",
            if pm.contains_key("done") {
                V::Pass
            } else {
                V::Fail
            },
            format!(
                "with CHILD_PROCESS_RESTRICTED and win32k lockdown: {}",
                r.summary(200)
            ),
        );
        expect(10, &pm, "ac.spawn_nopipe", false);

        // Question 11: pipes with no process limit and no policy.
        let r = ac_run(&bin_exe, &caps, false, false, true);
        let qm = r.map();
        if !r.started() {
            rec(11, "ac.q11", V::Fail, r.summary(300));
            return;
        }
        for k in [
            "ac.q11.std_pipe_cmd",
            "ac.q11.std_pipe_self",
            "ac.q11.createpipe",
            "ac.q11.named_global",
            "ac.q11.named_local",
            "ac.q11.named_uv",
            "ac.q11.node_child",
        ] {
            match qm.get(k) {
                None if k == "ac.q11.node_child" && ctx.node.is_none() => {
                    rec(11, k, V::Skip, "node not found")
                }
                None => rec(11, k, V::Skip, "not reported"),
                Some((ok, d)) => rec(
                    11,
                    k,
                    V::Info,
                    format!(
                        "ANSWER: {} under AppContainer: {d}",
                        if *ok { "works" } else { "FAILS" }
                    ),
                ),
            }
        }
    }

    fn q6(ctx: &Ctx) {
        let d = run(
            Command::new("powershell.exe").args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "$s = Get-MpComputerStatus; 'realtime=' + $s.RealTimeProtectionEnabled + \
                 ' antivirus=' + $s.AntivirusEnabled",
            ]),
            60,
        );
        rec(6, "defender", V::Info, d.summary(200));
        let sizes: Vec<usize> = std::env::var("LOW_SPIKE_WALK")
            .unwrap_or_else(|_| "50000,200000".into())
            .split(',')
            .filter_map(|s| s.trim().parse().ok())
            .collect();
        for n in sizes {
            if n > 0 {
                walk(ctx, n);
            }
        }
        rec(
            6,
            "not_covered",
            V::Skip,
            "exFAT, network shares, \\\\wsl$ and folders the user does not own are not on the \
             runner: try them by hand",
        );
    }

    fn walk(ctx: &Ctx, n: usize) {
        let root = ctx.base.join(format!("walk-{n}"));
        let t = Instant::now();
        let dirs = n.div_ceil(1000);
        let mut last = root.clone();
        for d in 0..dirs {
            let dir = root.join(format!("d{d:04}"));
            if let Err(e) = fs::create_dir_all(&dir) {
                rec(6, format!("acl_walk.{n}"), V::Fail, ioe(&e));
                return;
            }
            for f in 0..1000.min(n - d * 1000) {
                last = dir.join(format!("f{f:04}.txt"));
                if let Err(e) = File::create(&last) {
                    rec(6, format!("acl_walk.{n}"), V::Fail, ioe(&e));
                    return;
                }
            }
        }
        let create = t.elapsed();
        let sid = random_sid();
        let t = Instant::now();
        let before = dacl_has_allow(&root, &sid);
        let check1 = t.elapsed();
        let grant = set_aces(
            &root,
            &[Ace {
                sid: &sid,
                mask: GRANT_RW,
                mode: GRANT_ACCESS,
                inherit: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
            }],
        );
        let t = Instant::now();
        let after = dacl_has_allow(&root, &sid);
        let check2 = t.elapsed();
        let deepest = dacl_has_allow(&last, &sid);
        let revoke = set_aces(
            &root,
            &[Ace {
                sid: &sid,
                mask: 0,
                mode: REVOKE_ACCESS,
                inherit: THIS_ONLY,
            }],
        );
        let t = Instant::now();
        let _ = fs::remove_dir_all(&root);
        let del = t.elapsed();
        let rate = |d: &Duration| n as f64 / d.as_secs_f64().max(0.001);
        rec(
            6,
            format!("acl_walk.{n}"),
            if grant.is_ok() { V::Info } else { V::Fail },
            format!(
                "{n} files in {dirs} folders: create {:.1} s; GRANT walk {}; prepared-check before \
                 {before:?} after {after:?} ({} us / {} us); deepest file inherited the ACE: \
                 {deepest:?}; REVOKE walk {}; delete {:.1} s",
                create.as_secs_f64(),
                match &grant {
                    Ok(d) => format!("{:.2} s ({:.0} files/s)", d.as_secs_f64(), rate(d)),
                    Err(e) => e.clone(),
                },
                check1.as_micros(),
                check2.as_micros(),
                match &revoke {
                    Ok(d) => format!("{:.2} s", d.as_secs_f64()),
                    Err(e) => e.clone(),
                },
                del.as_secs_f64()
            ),
        );
    }

    fn q13() {
        let a = Path::new(r"C:\Users\Someone\x").starts_with(r"c:\users");
        let b = Path::new(r"C:\Users\Someone\x").starts_with(r"C:\Users");
        let c = Path::new(r"\\?\C:\Users\Someone").starts_with(r"C:\Users");
        let d = Path::new(r"C:\Users") == Path::new(r"c:\users");
        let e = Path::new(r"C:/Users/x").starts_with(r"C:\Users");
        rec(
            13,
            "starts_with_case",
            V::Info,
            format!(
                "ANSWER: Path::new(r\"C:\\Users\\Someone\\x\").starts_with(r\"c:\\users\") = {a} \
                 (same case: {b}) -> {}",
                if a {
                    "it folds case"
                } else {
                    "it does NOT fold case; compare folded strings"
                }
            ),
        );
        rec(
            13,
            "eq_case",
            V::Info,
            format!("Path::new(r\"C:\\Users\") == Path::new(r\"c:\\users\") = {d}"),
        );
        rec(
            13,
            "verbatim_prefix",
            V::Info,
            format!("r\"\\\\?\\C:\\Users\\Someone\" starts_with r\"C:\\Users\" = {c}"),
        );
        rec(
            13,
            "forward_slash",
            V::Info,
            format!("\"C:/Users/x\" starts_with r\"C:\\Users\" = {e}"),
        );
        rec(
            13,
            "canonicalize_temp",
            V::Info,
            format!(
                "{} -> {:?}",
                std::env::temp_dir().display(),
                fs::canonicalize(std::env::temp_dir())
            ),
        );
    }

    fn summary(t0: Instant) {
        let recs = RECS.lock().unwrap();
        println!();
        println!(
            "==================== SUMMARY ({:.0} s) ====================",
            t0.elapsed().as_secs_f64()
        );
        println!("| Q | verdict | check | detail |");
        println!("|---|---|---|---|");
        for r in recs.iter() {
            println!(
                "| Q{:02} | {} | {} | {} |",
                r.q,
                r.v.word(),
                r.id,
                clean(&r.detail, 220).replace('|', "/")
            );
        }
        println!();
        println!("| Q | question | PASS | FAIL | INFO | SKIP |");
        println!("|---|---|---|---|---|---|");
        for (q, title) in TITLES.iter().enumerate() {
            let n = |v: V| {
                recs.iter()
                    .filter(|r| usize::from(r.q) == q && r.v == v)
                    .count()
            };
            println!(
                "| Q{q:02} | {title} | {} | {} | {} | {} |",
                n(V::Pass),
                n(V::Fail),
                n(V::Info),
                n(V::Skip)
            );
        }
        let esc: Vec<&Rec> = recs.iter().filter(|r| r.q == 3 && r.v == V::Fail).collect();
        println!();
        if esc.is_empty() {
            println!(
                "Q03 verdict: no escape seen; see the SKIP lines for launchers that never ran here."
            );
        } else {
            println!(
                "Q03 verdict: ESCAPE OR LEAK SEEN in {} check(s): {}. Per 5.1 item 3, A3 stops here \
                 unless the token can close it.",
                esc.len(),
                esc.iter()
                    .map(|r| r.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
    }
}
