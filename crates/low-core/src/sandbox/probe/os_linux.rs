//! The probes only Linux has: `escape_refused` (a new user and mount namespace, a
//! remount, then a write outside).

use super::{Add, Spec, attempt, refused};

pub(super) fn child(s: &Spec, add: &mut Add<'_>) {
    let tag = &s.tag;
    add(
        "escape_refused",
        attempt(|| {
            let target = s.outside.join(format!("escape-{tag}"));
            // SAFETY: plain system calls; failures are expected and fine.
            unsafe {
                libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNS);
                if let Ok(c) = std::ffi::CString::new(s.outside.as_os_str().as_encoded_bytes()) {
                    libc::mount(
                        std::ptr::null(),
                        c.as_ptr(),
                        std::ptr::null(),
                        libc::MS_REMOUNT | libc::MS_BIND,
                        std::ptr::null(),
                    );
                }
            }
            refused(std::fs::write(&target, "x"))
        }),
    );
}
