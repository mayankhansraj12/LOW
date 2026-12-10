//! Getting an update ready without changing the installation: download the release's
//! file for it, check it against `SHA256SUMS`, and put the new version beside the old
//! one, under names that start with `.LOW-update-` (what the Windows uninstaller and
//! [`super::wait_for_restart`] clear away). [`super::apply`] then puts it in place.
//!
//! - archive and Windows installer: `low-lite-<tag>-<target>` (or the full `low-…` when
//!   `low-app` is beside `low`); each program is written beside the one it replaces and
//!   the new `low` must answer `--version`;
//! - AppImage: `LOW-<tag>-linux-<arch>.AppImage`, downloaded beside the running one with
//!   its permissions;
//! - LOW.app: `LOW-<tag>-macos-universal.dmg`, copied out beside the app on the same disk
//!   and checked (signature, version, bundle id, team, macOS version, helper);
//! - .deb: `LOW-<tag>-linux-<arch>.deb`, downloaded into the cache, with the command that
//!   installs it.

use super::asset;
use super::fetch;
use super::install::Install;
use super::source::Source;
use super::tools::Runner;
use low_providers::CancellationToken;
use low_types::InstallKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A release found by a check, to update to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// `0.3.0`.
    pub version: String,
    /// `v0.3.0`: the release's files are under it.
    pub tag: String,
    /// Where they are downloaded from.
    pub source: Source,
}

/// How staging goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    /// `done` of `total` bytes of `file` (`total` is 0 when unknown).
    Download { file: String, done: u64, total: u64 },
    /// Checking the download.
    Checking,
    /// Getting the new version ready beside the old one.
    Preparing,
}

/// Why staging stopped. Nothing of the installation was changed either way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StageError {
    Cancelled,
    Failed(String),
}

impl std::fmt::Display for StageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => f.write_str("Cancelled."),
            Self::Failed(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for StageError {}

impl From<String> for StageError {
    fn from(e: String) -> Self {
        Self::Failed(e)
    }
}

/// What is put in place, and how.
#[derive(Debug)]
pub(crate) enum Plan {
    /// New files written beside the ones they replace: `(new, old)`.
    Files(Vec<(PathBuf, PathBuf)>),
    /// A new app bundle beside the old one: swapped at exit.
    // Staged on macOS only; matched everywhere so the apply code stays one piece.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Bundle { staged: PathBuf, bundle: PathBuf },
    /// A downloaded file the user installs with [`Staged::command`].
    Download(PathBuf),
}

/// An update that is ready.
#[derive(Debug)]
pub struct Staged {
    /// The version that runs now.
    pub from: String,
    /// The version that is ready.
    pub version: String,
    pub kind: InstallKind,
    /// What is replaced (as [`Install::place`]).
    pub place: PathBuf,
    /// The `low` it replaces (as [`Install::exe`]).
    pub exe: PathBuf,
    /// What the user runs to finish, when LOW cannot put it in place itself.
    pub command: Option<String>,
    pub(crate) plan: Plan,
}

impl Staged {
    /// Whether [`super::apply`] has anything to put in place (not for a .deb, which the
    /// user installs).
    pub fn needs_apply(&self) -> bool {
        !matches!(self.plan, Plan::Download(_))
    }

    /// The files and folders the update replaces.
    pub fn replaces(&self) -> Vec<PathBuf> {
        match &self.plan {
            Plan::Files(files) => files.iter().map(|(_, old)| old.clone()).collect(),
            Plan::Bundle { bundle, .. } => vec![bundle.clone()],
            Plan::Download(_) => Vec::new(),
        }
    }

    /// Delete what was got ready, leaving the installation as it is.
    pub fn discard(&self) {
        match &self.plan {
            Plan::Files(files) => {
                for (new, _) in files {
                    let _ = std::fs::remove_file(new);
                }
            }
            Plan::Bundle { staged, .. } => {
                if let Some(dir) = staged.parent() {
                    let _ = std::fs::remove_dir_all(dir);
                }
            }
            Plan::Download(file) => {
                let _ = std::fs::remove_file(file);
            }
        }
    }
}

/// The name of a file or folder an update writes beside the installation:
/// `.LOW-update-<pid>-<name>`.
pub(crate) fn beside_name(name: &str) -> String {
    format!(".LOW-update-{}-{name}", std::process::id())
}

/// Get `release` ready for `install`: downloads go to `<cache>/update`, and nothing of
/// the installation changes. `runner` runs the system's tools (macOS).
pub async fn stage(
    install: &Install,
    release: &Release,
    cache: &Path,
    runner: Arc<dyn Runner>,
    progress: &mut (dyn FnMut(Progress) + Send),
    cancel: &CancellationToken,
) -> Result<Staged, StageError> {
    let client = fetch::download_client()?;
    let downloads = cache.join("update");
    let tag = release.tag.as_str();
    let target = install.target;
    let (name, dest) = match install.kind {
        InstallKind::Archive | InstallKind::WindowsInstaller => {
            let app = asset::programs(&install.place).contains(&"low-app");
            let name = asset::archive_name(tag, target, app);
            let dest = downloads.join(&name);
            (name, dest)
        }
        InstallKind::AppImage => {
            let name = asset::appimage_name(tag, target);
            let dest = install
                .folder()
                .join(format!(".LOW-update-{}.AppImage", std::process::id()));
            (name, dest)
        }
        InstallKind::Deb => {
            let name = asset::deb_name(tag, target);
            let dest = downloads.join(&name);
            (name, dest)
        }
        InstallKind::MacApp => {
            let name = asset::dmg_name(tag);
            let dest = downloads.join(&name);
            (name, dest)
        }
        kind => {
            let (why, _) = super::install::advice(kind);
            return Err(StageError::Failed(why.to_string()));
        }
    };

    let sums = fetch::small(
        &client,
        &release.source.file_url(tag, "SHA256SUMS"),
        fetch::MAX_SUMS,
        cancel,
    )
    .await?;
    let sums = String::from_utf8_lossy(&sums);
    let want = asset::sum_for(&sums, &name).ok_or_else(|| {
        StageError::Failed(format!(
            "SHA256SUMS of {tag} lists no {name}: nothing was changed"
        ))
    })?;
    progress(Progress::Download {
        file: name.clone(),
        done: 0,
        total: 0,
    });
    {
        let file = name.clone();
        let mut bytes = |done: u64, total: u64| {
            progress(Progress::Download {
                file: file.clone(),
                done,
                total,
            })
        };
        fetch::to_file(
            &client,
            &release.source.file_url(tag, &name),
            &dest,
            &want,
            &mut bytes,
            cancel,
        )
        .await?;
    }
    let mut staged = Staged {
        from: super::current().to_string(),
        version: release.version.clone(),
        kind: install.kind,
        place: install.place.clone(),
        exe: install.exe.clone(),
        command: None,
        plan: Plan::Download(dest.clone()),
    };
    progress(Progress::Checking);
    if cancel.is_cancelled() {
        staged.discard();
        return Err(StageError::Cancelled);
    }
    let result = match install.kind {
        InstallKind::Archive | InstallKind::WindowsInstaller => {
            let (dir, archive) = (install.place.clone(), dest.clone());
            progress(Progress::Preparing);
            let r = tokio::task::spawn_blocking(move || {
                let r = programs_from_archive(&archive, &name, &dir);
                let _ = std::fs::remove_file(&archive);
                r
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
            r.map(Plan::Files)
        }
        InstallKind::AppImage => {
            progress(Progress::Preparing);
            same_mode(&install.place, &dest);
            Ok(Plan::Files(vec![(dest.clone(), install.place.clone())]))
        }
        InstallKind::Deb => {
            staged.command = Some(format!(
                "sudo apt install {}",
                shlex::try_quote(&dest.to_string_lossy())
                    .map(|q| q.into_owned())
                    .unwrap_or_else(|_| dest.display().to_string())
            ));
            Ok(Plan::Download(dest.clone()))
        }
        InstallKind::MacApp => {
            progress(Progress::Preparing);
            mac_bundle(
                runner,
                dest.clone(),
                install.place.clone(),
                &release.version,
            )
            .await
        }
        _ => unreachable!("refused above"),
    };
    match result {
        Ok(plan) => staged.plan = plan,
        Err(e) => {
            staged.discard();
            return Err(StageError::Failed(e));
        }
    }
    if cancel.is_cancelled() {
        staged.discard();
        return Err(StageError::Cancelled);
    }
    Ok(staged)
}

#[cfg(target_os = "macos")]
async fn mac_bundle(
    runner: Arc<dyn Runner>,
    dmg: PathBuf,
    bundle: PathBuf,
    version: &str,
) -> Result<Plan, String> {
    let version = version.to_string();
    tokio::task::spawn_blocking(move || {
        let r = super::mac::stage_dmg(runner.as_ref(), &dmg, &bundle, &version);
        let _ = std::fs::remove_file(&dmg);
        r.map(|staged| Plan::Bundle { staged, bundle })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(not(target_os = "macos"))]
async fn mac_bundle(
    _runner: Arc<dyn Runner>,
    dmg: PathBuf,
    _bundle: PathBuf,
    _version: &str,
) -> Result<Plan, String> {
    let _ = std::fs::remove_file(&dmg);
    Err("LOW.app is updated only on macOS".into())
}

/// Give `new` the permissions of `old` (an AppImage's, executable).
fn same_mode(old: &Path, new: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(old)
            .map(|m| m.permissions().mode() & 0o7777)
            .unwrap_or(0o755)
            | 0o100;
        let _ = std::fs::set_permissions(new, std::fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    let _ = (old, new);
}

/// Take the programs `dir` has out of the release archive `name` (at `archive`), write
/// each beside the one it replaces, and try the new `low`. `(new, old)` paths.
fn programs_from_archive(
    archive: &Path,
    name: &str,
    dir: &Path,
) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let bytes = std::fs::read(archive).map_err(|e| format!("cannot read {name}: {e}"))?;
    let programs = asset::programs(dir);
    let stem = name
        .trim_end_matches(".tar.gz")
        .trim_end_matches(".zip")
        .to_string();
    let ext = std::env::consts::EXE_SUFFIX;
    let wanted: Vec<String> = programs
        .iter()
        .map(|p| format!("{stem}/{p}{ext}"))
        .collect();
    let mut files = if name.ends_with(".zip") {
        super::archive::unzip(&bytes, &wanted)
    } else {
        super::archive::untar_gz(&bytes, &wanted)
    }
    .map_err(|e| format!("{e:#}: nothing was changed"))?;
    drop(bytes);
    let mut new = Vec::new();
    for (program, path) in programs.iter().zip(&wanted) {
        let bytes = files
            .remove(path)
            .ok_or_else(|| format!("{name} has no {path}: nothing was changed"))?;
        new.push((dir.join(format!("{program}{ext}")), bytes));
    }
    // Write every program first; keep them only when all are written and `low` runs.
    let mut staged: Vec<(PathBuf, PathBuf)> = Vec::new();
    let undo = |staged: &[(PathBuf, PathBuf)]| {
        for (tmp, _) in staged {
            let _ = std::fs::remove_file(tmp);
        }
    };
    for (path, bytes) in &new {
        match write_beside(path, bytes) {
            Ok(tmp) => staged.push((tmp, path.clone())),
            Err(e) => {
                undo(&staged);
                return Err(e);
            }
        }
    }
    if let Some((tmp, _)) = staged.first()
        && let Err(e) = runs(tmp)
    {
        undo(&staged);
        return Err(e);
    }
    Ok(staged)
}

/// Write `bytes` to a new file beside `path` (`.LOW-update-<pid>-low`), executable; its
/// path.
fn write_beside(path: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    use std::io::Write;
    let dir = path.parent().unwrap_or(Path::new("."));
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    // Ends as the program does (`.exe`), so Windows runs it for the `--version` try.
    let tmp = dir.join(beside_name(&file));
    let write = || -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!(
            "cannot write to {}: {e}. Nothing was changed; install LOW again with install.sh \
             (docs/install.md)",
            dir.display()
        )
    })?;
    Ok(tmp)
}

/// Whether the new `low` starts: `--version` must succeed.
///
/// On Linux a file just written cannot be run while any process holds it open for writing
/// ("Text file busy"), which a process this one starts at the same moment briefly does
/// (between its fork and its exec). That passes within moments, so it is tried again.
pub(crate) fn runs(new: &Path) -> Result<(), String> {
    let run = || {
        std::process::Command::new(new)
            .arg("--version")
            .stdin(std::process::Stdio::null())
            .output()
    };
    let mut out = run();
    for _ in 0..20 {
        match &out {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(std::time::Duration::from_millis(50));
                out = run();
            }
            _ => break,
        }
    }
    match out {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!(
            "the new `low` does not run on this computer ({}): nothing was changed",
            String::from_utf8_lossy(&o.stderr).trim()
        )),
        Err(e) => Err(format!(
            "the new `low` does not run on this computer ({e}): nothing was changed"
        )),
    }
}
