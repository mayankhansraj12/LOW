//! How this LOW was installed, and whether LOW can update it itself ([`how`]).
//!
//! LOW updates LOW.app (from the release's disk image), a `low` unpacked from a release
//! archive (with `low-app` beside it, when it is there), the Windows installer's folder,
//! and an AppImage; for LOW's .deb it downloads the package and says the command that
//! installs it. Homebrew's, cargo's, a system package manager's and a build from source
//! are left to what installed them. It also refuses, with what to do instead, a folder
//! it cannot write to, an app that macOS runs from a temporary copy or a read-only disk,
//! the `low` inside LOW.app when it runs in a terminal, and a computer LOW has no
//! release for.

use super::exit::Frontend;
use low_types::{InstallKind, InstallUpdate};
use std::path::{Path, PathBuf};

/// An installation LOW updates itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Install {
    pub kind: InstallKind,
    /// This program, with symlinks followed.
    pub exe: PathBuf,
    /// What an update replaces: the app bundle (LOW.app), the AppImage file, or the
    /// folder of the programs (an archive's, the Windows installer's).
    pub place: PathBuf,
    /// The release target (`aarch64-apple-darwin`).
    pub target: &'static str,
}

impl Install {
    /// The folder the update's files are written in, beside what they replace.
    pub fn folder(&self) -> &Path {
        match self.kind {
            InstallKind::Archive | InstallKind::WindowsInstaller => &self.place,
            _ => self.place.parent().unwrap_or(Path::new(".")),
        }
    }
}

/// The path of this program, with symlinks followed, so the file itself is replaced.
pub fn this_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(low_types::fs::canonicalize(&exe).unwrap_or(exe))
}

/// Whether LOW updates this installation itself, and if not, why and what to do
/// instead; for this program, as [`super::set_frontend`] said it runs.
pub fn how() -> InstallUpdate {
    match current() {
        Ok(i) => InstallUpdate::Own {
            kind: i.kind,
            asks_password: false,
        },
        Err(other) => other,
    }
}

/// This program's installation, as [`how`] judges it.
pub fn current() -> Result<Install, InstallUpdate> {
    let state = super::State::global();
    let exe = state
        .exe()
        .or_else(this_exe)
        .ok_or_else(|| InstallUpdate::Other {
            kind: InstallKind::Source,
            why: "LOW cannot tell where it is installed.".into(),
            command: None,
        })?;
    detect(
        &exe,
        |k| std::env::var(k).ok(),
        state.frontend(),
        super::target(),
    )
}

/// The LOW.app bundle `exe` is part of (`…/LOW.app/Contents/…`).
pub fn bundle_of(exe: &Path) -> Option<PathBuf> {
    exe.ancestors()
        .find(|a| a.extension().is_some_and(|e| e == "app") && exe.starts_with(a.join("Contents")))
        .map(Path::to_path_buf)
}

/// How the program at `exe` (symlinks followed) was installed. `env` reads the
/// environment.
pub fn kind_of(exe: &Path, env: impl Fn(&str) -> Option<String>) -> InstallKind {
    let s = exe.to_string_lossy().replace('\\', "/");
    if s.contains(".app/Contents/") {
        return InstallKind::MacApp;
    }
    if env("APPIMAGE").is_some_and(|v| !v.is_empty()) || s.starts_with("/tmp/.mount_") {
        return InstallKind::AppImage;
    }
    let mut brew = vec![
        "/opt/homebrew/".to_string(),
        "/home/linuxbrew/.linuxbrew/".to_string(),
    ];
    if let Some(prefix) = env("HOMEBREW_PREFIX").filter(|p| p.starts_with('/') && p.len() > 1) {
        brew.push(format!("{}/", prefix.trim_end_matches('/')));
    }
    if s.contains("/Cellar/") || brew.iter().any(|p| s.starts_with(p.as_str())) {
        return InstallKind::Homebrew;
    }
    if s.contains("/.cargo/bin/") {
        return InstallKind::Cargo;
    }
    if ["/target/debug/", "/target/release/"]
        .iter()
        .any(|t| s.contains(t))
        || s.contains("/target/") && s.contains("/release/low")
    {
        return InstallKind::Source;
    }
    let system = ["/usr/", "/bin/", "/sbin/", "/nix/store/", "/snap/"]
        .iter()
        .any(|p| s.starts_with(p))
        && !s.starts_with("/usr/local/");
    if system {
        let deb = std::fs::read_to_string("/var/lib/dpkg/info/low.list")
            .is_ok_and(|list| list.lines().any(|l| l == s));
        return if deb {
            InstallKind::Deb
        } else {
            InstallKind::System
        };
    }
    if cfg!(windows)
        && exe
            .parent()
            .is_some_and(|d| d.join("uninstall.exe").exists())
    {
        return InstallKind::WindowsInstaller;
    }
    InstallKind::Archive
}

/// What to do instead, for the installations something else updates: `why` in a
/// sentence, and the command, when there is one.
pub fn advice(kind: InstallKind) -> (&'static str, Option<&'static str>) {
    match kind {
        InstallKind::MacApp => (APP_HELPER, None),
        InstallKind::Homebrew => (
            "This `low` was installed with Homebrew: run `brew upgrade low`.",
            Some("brew upgrade low"),
        ),
        InstallKind::Deb => (
            "This `low` was installed from LOW's .deb package: install the new .deb \
             (`sudo apt install ./LOW-<version>-linux-<arch>.deb`).",
            None,
        ),
        InstallKind::System => (
            "This `low` belongs to your system's package manager: update it with that.",
            None,
        ),
        InstallKind::AppImage => (
            "This `low` is part of an AppImage: download the new AppImage.",
            None,
        ),
        InstallKind::Cargo => (
            "This `low` was built with `cargo install`: run the same `cargo install` again.",
            None,
        ),
        InstallKind::WindowsInstaller => (
            "This `low` was installed with LOW's Windows installer: run the new \
             LOW-<version>-windows-x64-setup.exe.",
            None,
        ),
        InstallKind::Source => (
            "This `low` is a build from source: pull and build it again.",
            None,
        ),
        InstallKind::Archive => ("", None),
    }
}

/// The `low` inside LOW.app, run in a terminal.
pub const APP_HELPER: &str =
    "This low is part of LOW.app. Update it in the app: Settings › General › Check for updates.";

fn other(kind: InstallKind, why: impl Into<String>, command: Option<&str>) -> InstallUpdate {
    InstallUpdate::Other {
        kind,
        why: why.into(),
        command: command.map(str::to_string),
    }
}

/// [`current`] for the program at `exe`, run as `frontend`, on a computer whose release
/// target is `target`.
pub fn detect(
    exe: &Path,
    env: impl Fn(&str) -> Option<String>,
    frontend: Option<Frontend>,
    target: Option<&'static str>,
) -> Result<Install, InstallUpdate> {
    let kind = kind_of(exe, &env);
    let place = match kind {
        InstallKind::MacApp => {
            if frontend != Some(Frontend::MacHost) {
                return Err(other(kind, APP_HELPER, None));
            }
            let bundle = bundle_of(exe).ok_or_else(|| other(kind, APP_HELPER, None))?;
            let s = bundle.to_string_lossy();
            if s.contains("/AppTranslocation/") {
                return Err(other(
                    kind,
                    "macOS runs LOW from a temporary copy, which LOW cannot update. Move \
                     LOW to the Applications folder, open it from there, then update.",
                    None,
                ));
            }
            bundle
        }
        InstallKind::AppImage => match env("APPIMAGE").filter(|v| !v.is_empty()) {
            Some(file) => PathBuf::from(file),
            None => {
                let (why, command) = advice(kind);
                return Err(other(kind, why, command));
            }
        },
        InstallKind::Deb => PathBuf::from("/usr/bin"),
        InstallKind::Archive | InstallKind::WindowsInstaller => exe
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| other(kind, "LOW cannot tell where it is installed.", None))?,
        InstallKind::Homebrew | InstallKind::System | InstallKind::Cargo | InstallKind::Source => {
            let (why, command) = advice(kind);
            return Err(other(kind, why, command));
        }
    };
    let Some(target) = target else {
        return Err(other(
            kind,
            "LOW has no release for this computer; build it from source (docs/install.md).",
            None,
        ));
    };
    let install = Install {
        kind,
        exe: exe.to_path_buf(),
        place,
        target,
    };
    if kind != InstallKind::Deb {
        let folder = install.folder();
        if let Err(e) = writable(folder) {
            let why = if e.kind() == std::io::ErrorKind::ReadOnlyFilesystem {
                if kind == InstallKind::MacApp {
                    "LOW runs from a read-only disk, such as its disk image. Drag LOW to the \
                     Applications folder, open it from there, then update."
                        .to_string()
                } else {
                    format!(
                        "LOW is on a read-only disk ({}), so it cannot update itself.",
                        folder.display()
                    )
                }
            } else {
                format!(
                    "LOW cannot write to {}, so it cannot update itself. Update it as the \
                     user who installed it, or install LOW again in a folder you can write \
                     to.",
                    folder.display()
                )
            };
            return Err(other(kind, why, None));
        }
    }
    Ok(install)
}

/// Whether a file can be made in `dir`: one is made and removed.
fn writable(dir: &Path) -> std::io::Result<()> {
    let probe = dir.join(format!(
        ".LOW-update-probe-{}-{}",
        std::process::id(),
        fastrand::u32(..)
    ));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)?;
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn a_low_that_something_else_manages_is_named() {
        let m = |p: &str| kind_of(Path::new(p), none);
        assert_eq!(
            m("/Applications/LOW.app/Contents/Helpers/low"),
            InstallKind::MacApp
        );
        assert_eq!(
            m("/opt/homebrew/Cellar/low/0.2.0/bin/low"),
            InstallKind::Homebrew
        );
        assert_eq!(
            m("/usr/local/Cellar/low/0.2.0/bin/low"),
            InstallKind::Homebrew
        );
        assert_eq!(
            m("/home/linuxbrew/.linuxbrew/bin/low"),
            InstallKind::Homebrew
        );
        assert_eq!(
            kind_of(Path::new("/brew/bin/low"), |k| (k == "HOMEBREW_PREFIX")
                .then(|| "/brew".to_string())),
            InstallKind::Homebrew
        );
        assert!(matches!(
            m("/usr/bin/low"),
            InstallKind::System | InstallKind::Deb
        ));
        assert!(matches!(
            m("/nix/store/x-low/bin/low"),
            InstallKind::System | InstallKind::Deb
        ));
        assert_eq!(m("/home/me/.cargo/bin/low"), InstallKind::Cargo);
        assert_eq!(m("/home/me/LOW/target/debug/low"), InstallKind::Source);
        assert_eq!(
            m("/home/me/LOW/target/aarch64-apple-darwin/release/low"),
            InstallKind::Source
        );
        assert_eq!(
            kind_of(Path::new("/home/me/bin/low"), |k| (k == "APPIMAGE")
                .then(|| "/home/me/LOW.AppImage".to_string())),
            InstallKind::AppImage
        );
        // Where install.sh puts it, and /usr/local/bin: an archive's.
        assert_eq!(m("/home/me/.local/bin/low"), InstallKind::Archive);
        assert_eq!(m("/usr/local/bin/low"), InstallKind::Archive);
        assert_eq!(m("/Users/me/.local/bin/low"), InstallKind::Archive);
        // Each refusal says what to do instead.
        assert!(advice(InstallKind::Homebrew).0.contains("brew upgrade low"));
        assert_eq!(advice(InstallKind::Homebrew).1, Some("brew upgrade low"));
        assert!(
            advice(InstallKind::MacApp)
                .0
                .contains("Update it in the app")
        );
        assert!(advice(InstallKind::Deb).0.contains("sudo apt install"));
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "low-install-{tag}-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn what_low_updates_itself_and_what_it_leaves_alone() {
        let t = Some("x86_64-unknown-linux-gnu");
        let dir = scratch("own");
        let exe = dir.join("low");
        std::fs::write(&exe, "old").unwrap();
        // An archive's `low`, in a folder LOW can write to.
        let i = detect(&exe, none, Some(Frontend::Terminal), t).unwrap();
        assert_eq!(i.kind, InstallKind::Archive);
        assert_eq!(i.place, dir);
        assert_eq!(i.folder(), dir);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no probe left");
        // No release for this computer.
        let e = detect(&exe, none, None, None).unwrap_err();
        assert!(
            matches!(&e, InstallUpdate::Other { why, .. } if why.contains("no release")),
            "{e:?}"
        );
        // An AppImage: the file named by APPIMAGE.
        let image = dir.join("LOW.AppImage");
        let env = |k: &str| (k == "APPIMAGE").then(|| image.display().to_string());
        let i = detect(Path::new("/tmp/.mount_x/usr/bin/low"), env, None, t).unwrap();
        assert_eq!((i.kind, i.place.clone()), (InstallKind::AppImage, image));
        assert_eq!(i.folder(), dir);
        // Homebrew's: the command to run.
        let e = detect(
            Path::new("/opt/homebrew/bin/low"),
            none,
            Some(Frontend::App),
            t,
        )
        .unwrap_err();
        assert_eq!(
            e,
            InstallUpdate::Other {
                kind: InstallKind::Homebrew,
                why: advice(InstallKind::Homebrew).0.into(),
                command: Some("brew upgrade low".into()),
            }
        );
        // LOW.app's `low` in a terminal: update in the app.
        let app = dir.join("LOW.app");
        std::fs::create_dir_all(app.join("Contents/Helpers")).unwrap();
        let helper = app.join("Contents/Helpers/low");
        for f in [None, Some(Frontend::Terminal), Some(Frontend::App)] {
            let e = detect(&helper, none, f, Some("aarch64-apple-darwin")).unwrap_err();
            assert!(
                matches!(&e, InstallUpdate::Other { why, .. } if why == APP_HELPER),
                "{e:?}"
            );
        }
        // The app's own host: the bundle.
        let i = detect(
            &helper,
            none,
            Some(Frontend::MacHost),
            Some("aarch64-apple-darwin"),
        )
        .unwrap();
        assert_eq!(
            (i.kind, i.place.clone()),
            (InstallKind::MacApp, app.clone())
        );
        assert_eq!(i.folder(), dir);
        // Run from a temporary copy.
        let e = detect(
            Path::new("/private/var/folders/x/AppTranslocation/1/d/LOW.app/Contents/Helpers/low"),
            none,
            Some(Frontend::MacHost),
            Some("aarch64-apple-darwin"),
        )
        .unwrap_err();
        assert!(
            matches!(&e, InstallUpdate::Other { why, .. } if why.contains("temporary copy")),
            "{e:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_low_cannot_write_to_is_refused_with_words() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("ro");
        let exe = dir.join("low");
        std::fs::write(&exe, "old").unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        let r = detect(&exe, none, None, Some("x86_64-unknown-linux-gnu"));
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        // root writes anywhere; elsewhere the folder is refused.
        if let Err(e) = r {
            assert!(
                matches!(&e, InstallUpdate::Other { kind: InstallKind::Archive, why, .. }
                    if why.contains("cannot write to")),
                "{e:?}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
