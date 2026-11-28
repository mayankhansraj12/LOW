//! The Windows installer: lay out `low-app.exe`, `low.exe`, the icon, the licence and
//! the PATH helper, then run the NSIS compiler on `packaging/windows/low.nsi`.
//!
//! The installer is per user (no administrator rights), with a Start-menu shortcut, an
//! optional PATH entry for the `low` command, and an uninstaller. NSIS is not bundled: the
//! release workflow installs a pinned version on its Windows runner. `--stage-only` lays
//! out the files without it, on any system.

use crate::args::WindowsOptions;
use crate::cmd::run as run_cmd;
use crate::fsx::{megabytes, read_text, remove_dir, tree_size};
use crate::icon::{self, Icons};
use crate::mac::{Repo, VERSION};
use crate::stage::{self, Entry, Licences, write_tree};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The installer script and the PATH helper, relative to the repository root.
pub const SCRIPT: &str = "packaging/windows/low.nsi";
pub const PATH_SCRIPT: &str = "packaging/windows/path.ps1";

/// The four-part numeric version Windows' version resource needs: `0.2.0-rc.1` is
/// `0.2.0.0`.
pub fn version4(version: &str) -> Result<String, String> {
    let core = version.split(['-', '+']).next().unwrap_or_default();
    let parts: Vec<&str> = core.split('.').collect();
    let fits = |p: &&str| {
        !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u16>().is_ok()
    };
    if parts.len() == 3 && parts.iter().all(fits) {
        Ok(format!("{core}.0"))
    } else {
        Err(format!(
            "`{version}` is not a version Windows can carry (three numbers up to 65535)"
        ))
    }
}

/// What the installer packs, as `low.nsi` names it.
pub fn files(
    low: PathBuf,
    app: PathBuf,
    icons: &Icons,
    licences: &Licences,
    path_ps1: &str,
) -> Vec<Entry> {
    vec![
        Entry::file("low-app.exe", app, true),
        Entry::file("low.exe", low, true),
        Entry::bytes("low.ico", icons.ico.clone()),
        // Notepad and the installer's licence page both read CRLF.
        Entry::bytes("LICENSE.txt", crlf(&licences.combined())),
        Entry::bytes("path.ps1", crlf(path_ps1)),
    ]
}

fn crlf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// The `makensis` arguments: the values `low.nsi` requires, then the script.
pub fn makensis_args(
    script: &Path,
    stage: &Path,
    out: &Path,
    version: &str,
) -> Result<Vec<String>, String> {
    Ok(vec![
        "-V3".into(),
        "-INPUTCHARSET".into(),
        "UTF8".into(),
        format!("-DVERSION={version}"),
        format!("-DVERSION4={}", version4(version)?),
        format!("-DSTAGE={}", stage.display()),
        format!("-DOUTFILE={}", out.display()),
        script.display().to_string(),
    ])
}

/// `makensis`: `MAKENSIS`, else on `PATH`, else where the NSIS installer puts it.
fn find_makensis() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("MAKENSIS").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(path));
    }
    let exe = format!("makensis{}", std::env::consts::EXE_SUFFIX);
    let on_path = std::env::var_os("PATH")
        .map(|p| {
            std::env::split_paths(&p)
                .map(|d| d.join(&exe))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let installed = ["ProgramFiles(x86)", "ProgramFiles"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|d| PathBuf::from(d).join("NSIS").join(&exe));
    on_path.into_iter().chain(installed).find(|p| p.is_file())
}

/// `cargo xtask windows`.
pub fn run(repo: &Repo, o: &WindowsOptions) -> Result<(), String> {
    let bin_dir = o
        .bin_dir
        .clone()
        .unwrap_or_else(|| repo.target.join("release"));
    // The binaries are Windows programs wherever this runs.
    let (low, app) = stage::binaries(&bin_dir, ".exe")?;
    let source = icon::Source::pick(&repo.root, o.png.as_deref());
    println!("icon from {}", source.describe());
    let icons = Icons::render(&source.load()?)?;
    let licences = Licences::read(&repo.root)?;
    let path_ps1 = read_text(&repo.root.join(PATH_SCRIPT))?;
    let stage = repo.work("windows");
    remove_dir(&stage)?;
    write_tree(&stage, &files(low, app, &icons, &licences, &path_ps1))?;
    println!("{}: {}", stage.display(), megabytes(tree_size(&stage)));
    if o.stage_only {
        return Ok(());
    }
    let out = o.out.clone().unwrap_or_else(|| {
        repo.dist
            .join(format!("LOW-{VERSION}-windows-x64-setup.exe"))
    });
    // makensis resolves the output against the script's folder; make it absolute.
    let out = if out.is_absolute() {
        out
    } else {
        std::env::current_dir().unwrap_or_default().join(out)
    };
    if let Some(parent) = out.parent() {
        crate::fsx::create_dir(parent)?;
    }
    let makensis = find_makensis().ok_or(
        "no makensis: install NSIS 3 (https://nsis.sourceforge.io) or set MAKENSIS, or pass \
         --stage-only",
    )?;
    let args = makensis_args(&repo.root.join(SCRIPT), &stage, &out, VERSION)?;
    run_cmd(Command::new(makensis).args(args))?;
    println!("{}: {}", out.display(), megabytes(tree_size(&out)));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf()
    }

    /// A file of the repository, with LF line ends whatever the checkout did.
    fn read(path: &str) -> String {
        std::fs::read_to_string(repo_root().join(path))
            .unwrap()
            .replace("\r\n", "\n")
    }

    #[test]
    fn versions_windows_can_carry() {
        assert_eq!(version4("0.1.0").unwrap(), "0.1.0.0");
        assert_eq!(version4("0.2.0-rc.1").unwrap(), "0.2.0.0");
        assert_eq!(version4("1.2.3+build.9").unwrap(), "1.2.3.0");
        assert!(version4(VERSION).is_ok(), "the workspace version");
        for bad in ["1.2", "1.2.3.4", "v1.2.3", "1.70000.0", ""] {
            assert!(version4(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn makensis_gets_every_value_the_script_requires() {
        let args = makensis_args(
            Path::new("packaging/windows/low.nsi"),
            Path::new("C:\\stage dir"),
            Path::new("C:\\out\\LOW-v0.2.0-windows-x64-setup.exe"),
            "0.2.0-rc.1",
        )
        .unwrap();
        assert_eq!(
            args.last().unwrap(),
            "packaging/windows/low.nsi",
            "the script last"
        );
        assert!(args.contains(&"-DVERSION=0.2.0-rc.1".to_string()));
        assert!(args.contains(&"-DVERSION4=0.2.0.0".to_string()));
        assert!(
            args.contains(&"-DSTAGE=C:\\stage dir".to_string()),
            "spaces stay in one argument"
        );
        let script = read(SCRIPT);
        for define in ["VERSION", "VERSION4", "STAGE", "OUTFILE"] {
            assert!(
                args.iter().any(|a| a.starts_with(&format!("-D{define}="))),
                "{define} is passed"
            );
            assert!(
                script.contains(&format!("!ifndef {define}\n")),
                "{define} is required"
            );
        }
    }

    #[test]
    fn the_script_installs_per_user_with_a_shortcut_an_optional_path_and_an_uninstaller() {
        let script = read(SCRIPT);
        assert!(script.contains("RequestExecutionLevel user"));
        assert!(script.contains("InstallDir \"$LOCALAPPDATA\\Programs\\LOW\""));
        assert!(
            script.contains("CreateShortcut \"$SMPROGRAMS\\LOW.lnk\" \"$INSTDIR\\low-app.exe\"")
        );
        assert!(
            script.contains("Section /o \"Add the low command to PATH\""),
            "the PATH entry is offered, off by default"
        );
        assert!(script.contains("WriteUninstaller \"$INSTDIR\\uninstall.exe\""));
        assert!(script.contains("Section \"Uninstall\""));
        assert!(script.contains("path.ps1\" -Dir \"$INSTDIR\" -Remove"));
        assert!(script.contains("Delete \"$SMPROGRAMS\\LOW.lnk\""));
        // Every file the installer packs is staged, and the uninstaller removes it.
        let icons = Icons::render(&crate::placeholder::draw(icon::SOURCE_SIZE)).unwrap();
        let licences = Licences {
            mit: "m\n".into(),
            apache: "a\n".into(),
        };
        let staged = files(
            "low.exe".into(),
            "low-app.exe".into(),
            &icons,
            &licences,
            "x\n",
        );
        for e in &staged {
            assert!(
                script.contains(&format!("File \"${{STAGE}}\\{}\"", e.path)),
                "{} is packed",
                e.path
            );
            assert!(
                script.contains(&format!("Delete \"$INSTDIR\\{}\"", e.path)),
                "{} is removed",
                e.path
            );
        }
        assert_eq!(staged[2].data, stage::Data::Bytes(icons.ico.clone()));
        assert_eq!(
            staged[4].data,
            stage::Data::Bytes(b"x\r\n".to_vec()),
            "scripts in CRLF"
        );
    }

    #[test]
    fn the_path_helper_keeps_other_entries_and_their_type() {
        let ps1 = read(PATH_SCRIPT);
        assert!(
            ps1.contains("CurrentUser.OpenSubKey('Environment', $true)"),
            "the user's PATH only"
        );
        assert!(ps1.contains("DoNotExpandEnvironmentNames"));
        assert!(ps1.contains("RegistryValueKind]::ExpandString"));
        assert!(ps1.contains("[switch]$Remove"));
    }
}
