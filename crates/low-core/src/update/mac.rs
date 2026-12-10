//! LOW.app from the release's disk image. The image is attached read-only where nobody
//! sees it, the app is copied out with `ditto` beside the installed one (on the same
//! disk, so the swap is one rename), and the copy must pass: `codesign --verify --deep
//! --strict`, the release's version as `CFBundleShortVersionString`, the installed app's
//! bundle id and signing team, a macOS this computer runs, and its `low` helper answering
//! `--version`. The image is always detached. At exit the two bundles are swapped with
//! `renamex_np(RENAME_SWAP)`, and the old one is deleted.

use super::tools::{self, Runner, args, said};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// What macOS's App Management refusal means for the user.
pub const APP_MANAGEMENT: &str = "macOS did not let LOW replace itself. Allow LOW under System \
     Settings › Privacy & Security › App Management, then update again.";

/// Detaches the disk image when dropped, whatever happened.
struct Attached<'a> {
    runner: &'a dyn Runner,
    at: PathBuf,
}

impl Drop for Attached<'_> {
    fn drop(&mut self) {
        let at = self.at.clone().into_os_string();
        let ok = self
            .runner
            .run(
                Path::new(tools::HDIUTIL),
                &[OsString::from("detach"), at.clone()],
            )
            .is_ok_and(|o| o.status.success());
        if !ok {
            let _ = self.runner.run(
                Path::new(tools::HDIUTIL),
                &[OsString::from("detach"), at, OsString::from("-force")],
            );
        }
        let _ = std::fs::remove_dir(&self.at);
    }
}

/// Copy the app out of the disk image `dmg` beside `bundle` and check it is LOW
/// `version`; the new bundle's path (`<folder>/.LOW-update-<pid>-<n>/LOW.app`).
pub(crate) fn stage_dmg(
    runner: &dyn Runner,
    dmg: &Path,
    bundle: &Path,
    version: &str,
) -> Result<PathBuf, String> {
    let dmg_name = dmg.file_name().unwrap_or_default().to_string_lossy();
    let mount = dmg.with_file_name(format!(
        "mount-{}-{}",
        std::process::id(),
        fastrand::u32(..)
    ));
    std::fs::create_dir_all(&mount).map_err(|e| format!("cannot open {dmg_name}: {e}"))?;
    let out = runner
        .run(
            Path::new(tools::HDIUTIL),
            &args([
                OsString::from("attach"),
                "-nobrowse".into(),
                "-readonly".into(),
                "-noautoopen".into(),
                "-mountpoint".into(),
                mount.clone().into_os_string(),
                dmg.as_os_str().to_owned(),
            ]),
        )
        .map_err(|e| e.to_string());
    match out {
        Ok(o) if o.status.success() => {}
        Ok(o) => {
            let _ = std::fs::remove_dir(&mount);
            return Err(format!(
                "macOS could not open {dmg_name} ({}): nothing was changed",
                said(&o)
            ));
        }
        Err(e) => {
            let _ = std::fs::remove_dir(&mount);
            return Err(format!(
                "macOS could not open {dmg_name} ({e}): nothing was changed"
            ));
        }
    }
    let attached = Attached {
        runner,
        at: mount.clone(),
    };
    let app_name = bundle
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| "LOW.app".into());
    let source = find_app(&mount, &app_name)
        .ok_or_else(|| format!("{dmg_name} holds no app: nothing was changed"))?;
    let folder = bundle.parent().unwrap_or(Path::new("/"));
    let dir = folder.join(super::stage::beside_name(&fastrand::u32(..).to_string()));
    std::fs::create_dir(&dir).map_err(|e| {
        format!(
            "cannot write to {}: {e}. Nothing was changed",
            folder.display()
        )
    })?;
    let new = dir.join(&app_name);
    let checked = copy(runner, &source, &new).and_then(|()| check(runner, &new, bundle, version));
    drop(attached);
    if let Err(e) = checked {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e);
    }
    Ok(new)
}

/// The app in the mounted image: the one named as the installed app, or else the first.
fn find_app(mount: &Path, name: &std::ffi::OsStr) -> Option<PathBuf> {
    let named = mount.join(name);
    if named.join("Contents").is_dir() {
        return Some(named);
    }
    std::fs::read_dir(mount)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.extension().is_some_and(|e| e == "app")
                && std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
        })
}

fn copy(runner: &dyn Runner, from: &Path, to: &Path) -> Result<(), String> {
    match runner.run(
        Path::new(tools::DITTO),
        &[from.as_os_str().to_owned(), to.as_os_str().to_owned()],
    ) {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!(
            "cannot copy the new LOW ({}): nothing was changed",
            said(&o)
        )),
        Err(e) => Err(format!(
            "cannot copy the new LOW ({e}): nothing was changed"
        )),
    }
}

/// Whether `new` is a LOW.app to replace `old` with, at `version`.
pub(crate) fn check(
    runner: &dyn Runner,
    new: &Path,
    old: &Path,
    version: &str,
) -> Result<(), String> {
    let refused = |why: String| Err(format!("{why}: nothing was changed"));
    match runner.run(
        Path::new(tools::CODESIGN),
        &args([
            OsString::from("--verify"),
            "--deep".into(),
            "--strict".into(),
            new.as_os_str().to_owned(),
        ]),
    ) {
        Ok(o) if o.status.success() => {}
        Ok(o) => {
            return refused(format!(
                "the new LOW's signature is not valid ({})",
                said(&o)
            ));
        }
        Err(e) => return refused(format!("cannot check the new LOW's signature ({e})")),
    }
    let got = plist_value(runner, new, "CFBundleShortVersionString");
    let same_version = got
        .as_deref()
        .is_some_and(|v| !super::newer(v, version) && !super::newer(version, v));
    if !same_version {
        return refused(format!(
            "the new LOW says it is {}, not {version}",
            got.as_deref().unwrap_or("no version")
        ));
    }
    let id = plist_value(runner, new, "CFBundleIdentifier");
    let want = plist_value(runner, old, "CFBundleIdentifier");
    if want.is_some() && id != want {
        return refused(format!(
            "the new LOW is another app ({})",
            id.as_deref().unwrap_or("no bundle id")
        ));
    }
    if let Some(want) = team(runner, old)
        && team(runner, new).as_deref() != Some(want.as_str())
    {
        return refused("the new LOW is signed by someone else".into());
    }
    if let (Some(min), Some(os)) = (
        plist_value(runner, new, "LSMinimumSystemVersion"),
        os_version(),
    ) && super::newer(&min, &os)
    {
        return Err(format!(
            "LOW {version} needs macOS {min} or later; this Mac has {os}. LOW stays as it is"
        ));
    }
    let helper = new.join("Contents/Helpers/low");
    if helper.exists() {
        super::stage::runs(&helper)?;
    }
    Ok(())
}

/// A string of `bundle`'s Info.plist.
fn plist_value(runner: &dyn Runner, bundle: &Path, key: &str) -> Option<String> {
    let path = bundle.join("Contents/Info.plist");
    let bytes = std::fs::read(&path).ok()?;
    let text = if bytes.starts_with(b"bplist") {
        let out = runner
            .run(
                Path::new(tools::PLUTIL),
                &args([
                    OsString::from("-convert"),
                    "xml1".into(),
                    "-o".into(),
                    "-".into(),
                    path.into_os_string(),
                ]),
            )
            .ok()?;
        String::from_utf8_lossy(&out.stdout).into_owned()
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    xml_string(&text, key)
}

/// `<key>key</key><string>value</string>` in an XML property list.
fn xml_string(xml: &str, key: &str) -> Option<String> {
    let at = xml.find(&format!("<key>{key}</key>"))?;
    let rest = &xml[at..];
    let rest = &rest[rest.find("</key>")? + "</key>".len()..];
    let rest = rest.trim_start().strip_prefix("<string>")?;
    let value = &rest[..rest.find("</string>")?];
    Some(
        value
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&")
            .trim()
            .to_string(),
    )
}

/// The team a bundle is signed by; `None` when ad hoc or unsigned.
fn team(runner: &dyn Runner, bundle: &Path) -> Option<String> {
    let out = runner
        .run(
            Path::new(tools::CODESIGN),
            &args([
                OsString::from("-dv"),
                "--verbose=2".into(),
                bundle.as_os_str().to_owned(),
            ]),
        )
        .ok()?;
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    text.lines()
        .find_map(|l| l.trim().strip_prefix("TeamIdentifier="))
        .map(str::trim)
        .filter(|t| !t.is_empty() && *t != "not set")
        .map(str::to_string)
}

/// This Mac's macOS version (`15.1`).
fn os_version() -> Option<String> {
    let mut buf = [0u8; 64];
    let mut len = buf.len();
    // SAFETY: the name is NUL-terminated and `buf`/`len` describe a valid buffer.
    let r = unsafe {
        libc::sysctlbyname(
            c"kern.osproductversion".as_ptr(),
            buf.as_mut_ptr().cast(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if r != 0 {
        return None;
    }
    let end = buf[..len.min(buf.len())]
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(len.min(buf.len()));
    let v = String::from_utf8_lossy(&buf[..end]).trim().to_string();
    (!v.is_empty()).then_some(v)
}

/// Put the bundle at `new` in place of `bundle`: one atomic swap, or two renames that
/// are undone on failure. The old app and the staging folder are deleted.
pub(crate) fn swap(new: &Path, bundle: &Path) -> Result<(), String> {
    use std::os::unix::ffi::OsStrExt;
    let dir = new.parent().map(Path::to_path_buf);
    let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).ok();
    let (Some(from), Some(to)) = (c(new), c(bundle)) else {
        return Err("the app's path cannot be used".into());
    };
    // SAFETY: both are valid NUL-terminated paths.
    let r = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) };
    let words = |e: std::io::Error| {
        if matches!(e.raw_os_error(), Some(libc::EPERM) | Some(libc::EACCES)) {
            APP_MANAGEMENT.to_string()
        } else {
            format!(
                "cannot replace {}: {e}. LOW stays as it is",
                bundle.display()
            )
        }
    };
    if r != 0 {
        let e = std::io::Error::last_os_error();
        if matches!(e.raw_os_error(), Some(libc::EPERM) | Some(libc::EACCES)) {
            return Err(words(e));
        }
        // No swap on this disk: move the old one aside, then the new one in.
        let old = dir.as_deref().unwrap_or(Path::new("/")).join("old.app");
        std::fs::rename(bundle, &old).map_err(words)?;
        if let Err(e) = std::fs::rename(new, bundle) {
            let _ = std::fs::rename(&old, bundle);
            return Err(words(e));
        }
    }
    // The staging folder now holds the old app.
    if let Some(dir) = dir {
        let _ = std::fs::remove_dir_all(dir);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_plist_strings_are_read() {
        let xml = "<?xml version=\"1.0\"?>\n<plist><dict>\n\t<key>CFBundleIdentifier</key>\n\
                   \t<string>io.github.x.low</string>\n\t<key>CFBundleShortVersionString</key>\
                   <string> 1.2.3 </string><key>N</key><string>A &amp; B</string></dict></plist>";
        assert_eq!(
            xml_string(xml, "CFBundleIdentifier").as_deref(),
            Some("io.github.x.low")
        );
        assert_eq!(
            xml_string(xml, "CFBundleShortVersionString").as_deref(),
            Some("1.2.3")
        );
        assert_eq!(xml_string(xml, "N").as_deref(), Some("A & B"));
        assert_eq!(xml_string(xml, "Missing"), None);
        assert!(os_version().is_some_and(|v| super::super::is_version(&v)));
    }
}
