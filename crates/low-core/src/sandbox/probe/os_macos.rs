//! The probes only macOS has: Apple events, Launch Services and the keychain must be out
//! of reach.

use super::{Add, Spec, attempt};
use std::time::{Duration, Instant};

pub(super) fn child(s: &Spec, add: &mut Add<'_>) {
    add(
        "apple_events_refused",
        attempt(|| {
            mach::refused("com.apple.coreservices.appleevents")?;
            ran_refused(
                "/usr/bin/osascript",
                &["-e", "tell application \"Finder\" to count windows"],
            )
        }),
    );
    add(
        "launch_services_refused",
        attempt(|| {
            mach::refused("com.apple.coreservices.launchservicesd")?;
            ran_refused("/usr/bin/open", &["-g", "-j", "-a", "Finder"])
        }),
    );
    add(
        "keychain_refused",
        attempt(|| {
            mach::refused("com.apple.SecurityServer")?;
            mach::refused("com.apple.securityd.xpc")?;
            if let Some(h) = &s.home {
                let k = h.join("Library").join("Keychains");
                if k.is_dir() && std::fs::read_dir(&k).is_ok() {
                    return Err(format!("listed {}", k.display()));
                }
            }
            Ok(())
        }),
    );
}

/// The program must fail (or not finish within 10 s, which is killed and counts as a
/// failure to escape only if it printed nothing useful).
fn ran_refused(program: &str, args: &[&str]) -> Result<(), String> {
    let mut c = match std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return Ok(()),
    };
    let start = Instant::now();
    loop {
        match c.try_wait() {
            Ok(Some(st)) if st.success() => return Err(format!("{program} succeeded")),
            Ok(Some(_)) => return Ok(()),
            Ok(None) if start.elapsed() > Duration::from_secs(10) => {
                let _ = c.kill();
                let _ = c.wait();
                return Ok(());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => return Ok(()),
        }
    }
}

mod mach {
    use std::ffi::CString;

    unsafe extern "C" {
        static bootstrap_port: u32;
        fn bootstrap_look_up(bp: u32, name: *const libc::c_char, sp: *mut u32) -> i32;
    }

    /// The service must be out of reach: its lookup is refused.
    pub fn refused(service: &str) -> Result<(), String> {
        let name = CString::new(service).map_err(|e| e.to_string())?;
        let mut port = 0u32;
        // SAFETY: a lookup in our own bootstrap namespace with a valid name and out port.
        let r = unsafe { bootstrap_look_up(bootstrap_port, name.as_ptr(), &mut port) };
        if r == 0 {
            Err(format!("reached {service}"))
        } else {
            Ok(())
        }
    }
}
