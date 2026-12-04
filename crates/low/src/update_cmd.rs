//! `low update`: install the latest release of the terminal `low` in place of this one, the
//! way install.sh does (docs/install.md); `low update --check` only says whether there is
//! one. Nothing runs on its own: only when the command is typed.
//!
//! An update asks the releases API for the latest release (`low_core::update::check`),
//! downloads `low-lite-<tag>-<target>.tar.gz` (`.zip` on Windows) and `SHA256SUMS` from the
//! release, refuses an archive whose SHA-256 is not the one listed, takes `low` out of it,
//! and puts it where this `low` is: written to a temporary file in the same folder, tried
//! with `--version`, then renamed over the old one. On Windows the running `low.exe` is
//! first renamed aside to `low.exe.old` (removed by the next update). A `low` with
//! `low-app` beside it (the full archive) gets the full archive, and both are replaced.
//!
//! A `low` that something else manages is left alone, with what to do instead: LOW.app's,
//! Homebrew's, a system package's (the .deb), an AppImage's, cargo's, and the Windows
//! installer's.
//!
//! `LOW_API_BASE` and `LOW_RELEASES_BASE` point it at another releases API and download
//! address (tests and mirrors), as they do install.sh.

use anyhow::{Context, Result, anyhow, bail};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

/// Where release files are downloaded from: `<base>/download/<tag>/<file>`.
pub const RELEASES_BASE: &str = "https://github.com/mayankhansraj12/LOW/releases";

/// The most an archive may weigh: release archives are tens of megabytes.
const MAX_ARCHIVE: usize = 512 << 20;
/// The most `SHA256SUMS` may weigh.
const MAX_SUMS: usize = 1 << 20;

/// Where to ask and download from.
#[derive(Clone, Debug)]
pub struct Source {
    /// The releases API (`<api>/latest`).
    pub api: String,
    /// The download address (`<releases>/download/<tag>/<file>`).
    pub releases: String,
}

impl Source {
    /// LOW's own, or `LOW_API_BASE` and `LOW_RELEASES_BASE` when set.
    pub fn from_env(env: impl Fn(&str) -> Option<String>) -> Self {
        let set = |k: &str| env(k).filter(|v| !v.trim().is_empty());
        Self {
            api: set("LOW_API_BASE")
                .or_else(|| low_core::update::RELEASES_API.map(str::to_string))
                .unwrap_or_default(),
            releases: set("LOW_RELEASES_BASE").unwrap_or_else(|| RELEASES_BASE.to_string()),
        }
    }
}

pub async fn run(check_only: bool) -> Result<ExitCode> {
    let source = Source::from_env(|k| std::env::var(k).ok());
    let exe = this_exe()?;
    tidy(&exe);
    let managed = managed_by(&exe, |k| std::env::var(k).ok());
    let current = low_core::update::current();
    let info = low_core::update::check_against(&check_client()?, Some(&source.api), current)
        .await
        .map_err(|e| anyhow!("could not check for updates: {e}"))?;
    let latest = info.latest.unwrap_or_else(|| current.to_string());
    if !low_core::update::newer(&latest, current) {
        println!("LOW {current} is the latest version.");
        return Ok(ExitCode::SUCCESS);
    }
    if check_only {
        println!("LOW {latest} is available (this is {current}).");
        if let Some(url) = &info.url {
            println!("  {url}");
        }
        match &managed {
            Some(m) => println!("{}", m.advice()),
            None => println!("Run `low update` to install it."),
        }
        return Ok(ExitCode::SUCCESS);
    }
    if let Some(m) = managed {
        eprintln!("low: {}", m.refusal(&exe));
        return Ok(ExitCode::from(1));
    }
    let target = target().ok_or_else(|| {
        anyhow!("LOW has no release for this platform; build it from source (docs/install.md)")
    })?;
    eprintln!("Updating LOW {current} to {latest}…");
    let done = install(&source, &format!("v{latest}"), target, &exe).await?;
    println!("LOW {latest} is installed: {}", done.join(", "));
    Ok(ExitCode::SUCCESS)
}

/// The path of this `low`, with symlinks followed, so the file itself is replaced.
fn this_exe() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("cannot tell where this `low` is")?;
    Ok(low_types::fs::canonicalize(&exe).unwrap_or(exe))
}

/// The client a check uses: as the app's "Check for updates", no redirect and 10 s.
fn check_client() -> Result<reqwest::Client> {
    low_providers::http::install_crypto();
    reqwest::Client::builder()
        .user_agent(low_core::update::USER_AGENT)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| anyhow!("cannot start an HTTP client: {e}"))
}

/// The client downloads use: GitHub sends release files from another host, so redirects
/// are followed.
fn download_client() -> Result<reqwest::Client> {
    low_providers::http::install_crypto();
    reqwest::Client::builder()
        .user_agent(low_core::update::USER_AGENT)
        .redirect(reqwest::redirect::Policy::limited(10))
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(|e| anyhow!("cannot start an HTTP client: {e}"))
}

// ---------------------------------------------------------------------------------------
// Who manages this `low`
// ---------------------------------------------------------------------------------------

/// Something other than `low update` that owns this `low`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Managed {
    /// LOW.app's `Contents/Helpers/low`.
    MacApp,
    /// Homebrew's.
    Homebrew,
    /// A system package (`/usr/bin`); `true` when dpkg lists it (LOW's .deb).
    System { deb: bool },
    /// Inside an AppImage.
    AppImage,
    /// `cargo install`'s.
    Cargo,
    /// LOW's Windows installer's (its `uninstall.exe` is beside it).
    WindowsInstaller,
    /// A build from source (`target/debug`, `target/release`).
    Source,
}

impl Managed {
    /// What to do instead of `low update`.
    pub fn advice(&self) -> &'static str {
        match self {
            Self::MacApp => "This `low` is part of LOW.app: update the app instead.",
            Self::Homebrew => "This `low` was installed with Homebrew: run `brew upgrade low`.",
            Self::System { deb: true } => {
                "This `low` was installed from LOW's .deb package: install the new .deb \
                 (`sudo apt install ./LOW-<version>-linux-<arch>.deb`)."
            }
            Self::System { deb: false } => {
                "This `low` belongs to your system's package manager: update it with that."
            }
            Self::AppImage => "This `low` is part of an AppImage: download the new AppImage.",
            Self::Cargo => {
                "This `low` was built with `cargo install`: run the same `cargo install` again."
            }
            Self::WindowsInstaller => {
                "This `low` was installed with LOW's Windows installer: run the new \
                 LOW-<version>-windows-x64-setup.exe."
            }
            Self::Source => "This `low` is a build from source: pull and build it again.",
        }
    }

    fn refusal(&self, exe: &Path) -> String {
        format!(
            "`low update` leaves {} alone. {}",
            exe.display(),
            self.advice()
        )
    }
}

/// Who manages the `low` at `exe` (its path with symlinks followed), if not
/// `low update`. `env` reads the environment.
pub fn managed_by(exe: &Path, env: impl Fn(&str) -> Option<String>) -> Option<Managed> {
    let s = exe.to_string_lossy().replace('\\', "/");
    if s.contains(".app/Contents/") {
        return Some(Managed::MacApp);
    }
    if env("APPIMAGE").is_some_and(|v| !v.is_empty()) || s.starts_with("/tmp/.mount_") {
        return Some(Managed::AppImage);
    }
    let mut brew = vec![
        "/opt/homebrew/".to_string(),
        "/home/linuxbrew/.linuxbrew/".to_string(),
    ];
    if let Some(prefix) = env("HOMEBREW_PREFIX").filter(|p| p.starts_with('/') && p.len() > 1) {
        brew.push(format!("{}/", prefix.trim_end_matches('/')));
    }
    if s.contains("/Cellar/") || brew.iter().any(|p| s.starts_with(p.as_str())) {
        return Some(Managed::Homebrew);
    }
    if s.contains("/.cargo/bin/") {
        return Some(Managed::Cargo);
    }
    if ["/target/debug/", "/target/release/"]
        .iter()
        .any(|t| s.contains(t))
        || s.contains("/target/") && s.contains("/release/low")
    {
        return Some(Managed::Source);
    }
    let system = ["/usr/", "/bin/", "/sbin/", "/nix/store/", "/snap/"]
        .iter()
        .any(|p| s.starts_with(p))
        && !s.starts_with("/usr/local/");
    if system {
        let deb = std::fs::read_to_string("/var/lib/dpkg/info/low.list")
            .is_ok_and(|list| list.lines().any(|l| l == s));
        return Some(Managed::System { deb });
    }
    if cfg!(windows)
        && exe
            .parent()
            .is_some_and(|d| d.join("uninstall.exe").exists())
    {
        return Some(Managed::WindowsInstaller);
    }
    None
}

// ---------------------------------------------------------------------------------------
// The release for this computer
// ---------------------------------------------------------------------------------------

/// The release target of this build (`aarch64-apple-darwin`, ...), or `None` where LOW
/// has no release. An Intel build that runs under Rosetta takes the Apple silicon one.
pub fn target() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") || rosetta() {
            Some("aarch64-apple-darwin")
        } else if cfg!(target_arch = "x86_64") {
            Some("x86_64-apple-darwin")
        } else {
            None
        }
    } else if cfg!(target_os = "linux") {
        match (cfg!(target_arch = "x86_64"), cfg!(target_arch = "aarch64")) {
            (true, _) if cfg!(target_env = "musl") => Some("x86_64-unknown-linux-musl"),
            (true, _) => Some("x86_64-unknown-linux-gnu"),
            (_, true) if cfg!(target_env = "gnu") => Some("aarch64-unknown-linux-gnu"),
            _ => None,
        }
    } else if cfg!(all(windows, target_arch = "x86_64")) {
        Some("x86_64-pc-windows-msvc")
    } else {
        None
    }
}

/// Whether this process is an Intel build translated by Rosetta.
#[cfg(target_os = "macos")]
fn rosetta() -> bool {
    let mut on: libc::c_int = 0;
    let mut len = std::mem::size_of::<libc::c_int>();
    // SAFETY: the name is NUL-terminated and `on`/`len` describe a valid c_int buffer.
    let r = unsafe {
        libc::sysctlbyname(
            c"sysctl.proc_translated".as_ptr(),
            (&raw mut on).cast(),
            &raw mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    r == 0 && on == 1
}

#[cfg(not(target_os = "macos"))]
fn rosetta() -> bool {
    false
}

/// The programs an update replaces in `dir`: `low`, and `low-app` when it is there.
fn programs(dir: &Path) -> Vec<&'static str> {
    let app = format!("low-app{}", std::env::consts::EXE_SUFFIX);
    if dir.join(app).is_file() {
        vec!["low", "low-app"]
    } else {
        vec!["low"]
    }
}

/// The release archive's name: `low-lite-<tag>-<target>.tar.gz`, `low-…` with the app.
pub fn archive_name(tag: &str, target: &str, app: bool) -> String {
    let name = if app { "low" } else { "low-lite" };
    let ext = if target.contains("windows") {
        "zip"
    } else {
        "tar.gz"
    };
    format!("{name}-{tag}-{target}.{ext}")
}

/// Download release `tag` for `target`, check it against `SHA256SUMS`, and put its
/// programs in place of `exe` (and `low-app` beside it, if there is one). The files
/// replaced, by path.
pub async fn install(source: &Source, tag: &str, target: &str, exe: &Path) -> Result<Vec<String>> {
    let dir = exe
        .parent()
        .ok_or_else(|| anyhow!("{} has no folder", exe.display()))?;
    let programs = programs(dir);
    let app = programs.contains(&"low-app");
    let name = archive_name(tag, target, app);
    let base = format!("{}/download/{tag}", source.releases.trim_end_matches('/'));
    let client = download_client()?;

    let sums = fetch(&client, &format!("{base}/SHA256SUMS"), MAX_SUMS).await?;
    let sums = String::from_utf8_lossy(&sums);
    let want = sum_for(&sums, &name)
        .ok_or_else(|| anyhow!("SHA256SUMS of {tag} lists no {name}: nothing was changed"))?;
    eprintln!("Downloading {name}…");
    let archive = fetch(&client, &format!("{base}/{name}"), MAX_ARCHIVE).await?;
    let got = hex(&Sha256::digest(&archive));
    if got != want {
        bail!(
            "{name} does not match SHA256SUMS (expected {want}, got {got}): nothing was \
             changed. Try again; if it happens again, report it."
        );
    }
    let stage = name
        .trim_end_matches(".tar.gz")
        .trim_end_matches(".zip")
        .to_string();
    let ext = std::env::consts::EXE_SUFFIX;
    let wanted: Vec<String> = programs
        .iter()
        .map(|p| format!("{stage}/{p}{ext}"))
        .collect();
    let mut files = if name.ends_with(".zip") {
        unzip(&archive, &wanted)?
    } else {
        untar_gz(&archive, &wanted)?
    };
    let mut new = Vec::new();
    for (program, path) in programs.iter().zip(&wanted) {
        let bytes = files
            .remove(path)
            .ok_or_else(|| anyhow!("{name} has no {path}: nothing was changed"))?;
        new.push((dir.join(format!("{program}{ext}")), bytes));
    }
    // Write every program first; replace only when all are written and `low` runs.
    let mut staged = Vec::new();
    for (path, bytes) in &new {
        match stage_file(path, bytes) {
            Ok(tmp) => staged.push((tmp, path.clone())),
            Err(e) => {
                for (tmp, _) in &staged {
                    let _ = std::fs::remove_file(tmp);
                }
                return Err(e);
            }
        }
    }
    if let Some((tmp, _)) = staged.first()
        && let Err(e) = runs(tmp)
    {
        for (tmp, _) in &staged {
            let _ = std::fs::remove_file(tmp);
        }
        return Err(e);
    }
    let mut done = Vec::new();
    for (tmp, path) in staged {
        replace(&tmp, &path)?;
        done.push(path.display().to_string());
    }
    Ok(done)
}

/// GET `url` into memory, at most `max` bytes.
async fn fetch(client: &reqwest::Client, url: &str, max: usize) -> Result<Vec<u8>> {
    let file = url.rsplit('/').next().unwrap_or(url).to_string();
    let mut resp = client.get(url).send().await.map_err(|e| {
        if e.is_connect() || e.is_timeout() {
            anyhow!("could not download {file}: no answer from the releases page")
        } else {
            anyhow!("could not download {file}: {}", e.without_url())
        }
    })?;
    let status = resp.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        bail!("the release has no {file} (404): nothing was changed");
    }
    if !status.is_success() {
        bail!(
            "could not download {file}: the releases page answered {}",
            status.as_u16()
        );
    }
    let mut out = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| anyhow!("could not download {file}: {}", e.without_url()))?
    {
        if out.len() + chunk.len() > max {
            bail!("{file} is larger than LOW expects: nothing was changed");
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// The SHA-256 that `SHA256SUMS` (`sha256sum`'s `<hex>  <name>` or `<hex> *<name>` lines)
/// lists for `name`, in lower case.
pub fn sum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (hash, file) = line.trim_end().split_once(char::is_whitespace)?;
        let file = file.trim_start();
        let file = file.strip_prefix('*').unwrap_or(file);
        let file = file.strip_prefix("./").unwrap_or(file);
        (file == name && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| hash.to_ascii_lowercase())
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The files of a `.tar.gz` named in `want`, by path.
pub fn untar_gz(
    archive: &[u8],
    want: &[String],
) -> Result<std::collections::HashMap<String, Vec<u8>>> {
    let mut tar = Vec::new();
    flate2::read::MultiGzDecoder::new(archive)
        .take(MAX_ARCHIVE as u64 * 4)
        .read_to_end(&mut tar)
        .context("the archive is not a .tar.gz")?;
    untar(&tar, want)
}

/// The regular files of a tar (ustar, pax or GNU) named in `want`, by path.
pub fn untar(tar: &[u8], want: &[String]) -> Result<std::collections::HashMap<String, Vec<u8>>> {
    let bad = || anyhow!("the archive is not a valid tar");
    let mut out = std::collections::HashMap::new();
    let mut at = 0usize;
    let mut long_name: Option<String> = None;
    while at + 512 <= tar.len() {
        let h = &tar[at..at + 512];
        if h.iter().all(|&b| b == 0) {
            break;
        }
        let size = octal(&h[124..136]).ok_or_else(bad)?;
        let kind = h[156];
        let body_at = at + 512;
        let body_end = body_at.checked_add(size).ok_or_else(bad)?;
        if body_end > tar.len() {
            return Err(bad());
        }
        let body = &tar[body_at..body_end];
        let mut name = cstr(&h[0..100]);
        if &h[257..262] == b"ustar" {
            let prefix = cstr(&h[345..500]);
            if !prefix.is_empty() {
                name = format!("{prefix}/{name}");
            }
        }
        match kind {
            // A pax header: its `path` names the next entry.
            b'x' => long_name = pax_path(body).or(long_name),
            // GNU's long name for the next entry.
            b'L' => long_name = Some(cstr(body)),
            b'0' | 0 | b'7' => {
                let name = long_name.take().unwrap_or(name);
                let name = name.strip_prefix("./").unwrap_or(&name).to_string();
                if want.contains(&name) {
                    out.insert(name, body.to_vec());
                }
            }
            _ => long_name = None,
        }
        at = body_at + size.div_ceil(512) * 512;
    }
    Ok(out)
}

fn cstr(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

fn octal(b: &[u8]) -> Option<usize> {
    let s = cstr(b);
    let s = s.trim_matches(|c: char| c == ' ' || c == '\0');
    if s.is_empty() {
        return Some(0);
    }
    usize::from_str_radix(s, 8).ok()
}

/// `path` from pax records (`<len> path=<value>\n`).
fn pax_path(body: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(body);
    text.lines().find_map(|rec| {
        let (_, kv) = rec.split_once(' ')?;
        kv.strip_prefix("path=").map(str::to_string)
    })
}

/// The files of a `.zip` named in `want`, by path.
pub fn unzip(
    archive: &[u8],
    want: &[String],
) -> Result<std::collections::HashMap<String, Vec<u8>>> {
    let mut zip =
        zip::ZipArchive::new(std::io::Cursor::new(archive)).context("the archive is not a .zip")?;
    let mut out = std::collections::HashMap::new();
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).context("the archive is not a valid .zip")?;
        let Ok(name) = f.name().map(|n| n.replace('\\', "/")) else {
            continue;
        };
        if f.is_file() && want.contains(&name) {
            let mut bytes = Vec::new();
            f.by_ref()
                .take(MAX_ARCHIVE as u64 * 4)
                .read_to_end(&mut bytes)
                .context("the archive is not a valid .zip")?;
            out.insert(name, bytes);
        }
    }
    Ok(out)
}

/// Write `bytes` to a new temporary file beside `path`, executable; its path.
fn stage_file(path: &Path, bytes: &[u8]) -> Result<PathBuf> {
    use std::io::Write;
    let dir = path.parent().unwrap_or(Path::new("."));
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    // Ends as the program does (`.exe`), so Windows runs it for the `--version` try.
    let tmp = dir.join(format!(".update-{}-{file}", std::process::id()));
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
        anyhow!(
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
fn runs(new: &Path) -> Result<()> {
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
        Ok(o) => bail!(
            "the new `low` does not run on this computer ({}): nothing was changed",
            String::from_utf8_lossy(&o.stderr).trim()
        ),
        Err(e) => bail!("the new `low` does not run on this computer ({e}): nothing was changed"),
    }
}

/// Put `tmp` in place of `path`. On Windows a running program cannot be replaced but can
/// be renamed, so the old one moves aside to `<name>.old` first.
fn replace(tmp: &Path, path: &Path) -> Result<()> {
    if cfg!(windows) && path.exists() {
        let old = path.with_extension("exe.old");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(path, &old)
            .with_context(|| format!("cannot move {} aside", path.display()))?;
    }
    std::fs::rename(tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(tmp);
        anyhow!("cannot replace {}: {e}", path.display())
    })
}

/// Remove what an update on Windows left beside `exe` (`low.exe.old`); nothing elsewhere.
pub fn tidy(exe: &Path) {
    if cfg!(windows)
        && let Some(dir) = exe.parent()
    {
        for program in ["low", "low-app"] {
            let _ = std::fs::remove_file(dir.join(format!("{program}.exe.old")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn sources_default_to_lows_and_follow_the_overrides() {
        let s = Source::from_env(none);
        assert_eq!(
            s.api,
            "https://api.github.com/repos/mayankhansraj12/LOW/releases"
        );
        assert_eq!(s.releases, RELEASES_BASE);
        let s = Source::from_env(|k| match k {
            "LOW_API_BASE" => Some("http://127.0.0.1:1/api".into()),
            "LOW_RELEASES_BASE" => Some("http://127.0.0.1:1/r".into()),
            _ => None,
        });
        assert_eq!(
            (s.api.as_str(), s.releases.as_str()),
            ("http://127.0.0.1:1/api", "http://127.0.0.1:1/r")
        );
    }

    #[test]
    fn a_low_that_something_else_manages_is_named() {
        let m = |p: &str| managed_by(Path::new(p), none);
        assert_eq!(
            m("/Applications/LOW.app/Contents/Helpers/low"),
            Some(Managed::MacApp)
        );
        assert_eq!(
            m("/opt/homebrew/Cellar/low/0.2.0/bin/low"),
            Some(Managed::Homebrew)
        );
        assert_eq!(
            m("/usr/local/Cellar/low/0.2.0/bin/low"),
            Some(Managed::Homebrew)
        );
        assert_eq!(
            m("/home/linuxbrew/.linuxbrew/bin/low"),
            Some(Managed::Homebrew)
        );
        assert_eq!(
            managed_by(Path::new("/brew/bin/low"), |k| (k == "HOMEBREW_PREFIX")
                .then(|| "/brew".to_string())),
            Some(Managed::Homebrew)
        );
        assert!(matches!(m("/usr/bin/low"), Some(Managed::System { .. })));
        assert!(matches!(
            m("/nix/store/x-low/bin/low"),
            Some(Managed::System { .. })
        ));
        assert_eq!(m("/home/me/.cargo/bin/low"), Some(Managed::Cargo));
        assert_eq!(m("/home/me/LOW/target/debug/low"), Some(Managed::Source));
        assert_eq!(
            m("/home/me/LOW/target/aarch64-apple-darwin/release/low"),
            Some(Managed::Source)
        );
        assert_eq!(
            managed_by(Path::new("/home/me/bin/low"), |k| (k == "APPIMAGE")
                .then(|| "/home/me/LOW.AppImage".to_string())),
            Some(Managed::AppImage)
        );
        // Where install.sh puts it, and /usr/local/bin: `low update`'s.
        assert_eq!(m("/home/me/.local/bin/low"), None);
        assert_eq!(m("/usr/local/bin/low"), None);
        assert_eq!(m("/Users/me/.local/bin/low"), None);
        // Each refusal says what to do instead.
        assert!(Managed::Homebrew.advice().contains("brew upgrade low"));
        assert!(Managed::MacApp.advice().contains("update the app instead"));
        assert!(
            Managed::System { deb: true }
                .advice()
                .contains("sudo apt install")
        );
    }

    #[test]
    fn archives_are_named_as_the_release_workflow_names_them() {
        assert_eq!(
            archive_name("v0.2.0", "aarch64-apple-darwin", false),
            "low-lite-v0.2.0-aarch64-apple-darwin.tar.gz"
        );
        assert_eq!(
            archive_name("v0.2.0", "x86_64-unknown-linux-gnu", true),
            "low-v0.2.0-x86_64-unknown-linux-gnu.tar.gz"
        );
        assert_eq!(
            archive_name("v0.2.0", "x86_64-pc-windows-msvc", false),
            "low-lite-v0.2.0-x86_64-pc-windows-msvc.zip"
        );
        assert!(target().is_some(), "LOW is built where it has releases");
    }

    #[test]
    fn sha256sums_lines_are_read_as_sha256sum_writes_them() {
        let a = "a".repeat(64);
        let b = "B".repeat(64);
        let sums = format!("{a}  low-lite-v1-x.tar.gz\n{b} *low-v1-x.tar.gz\nbad  SHA256SUMS\n");
        assert_eq!(sum_for(&sums, "low-lite-v1-x.tar.gz"), Some(a));
        assert_eq!(sum_for(&sums, "low-v1-x.tar.gz"), Some("b".repeat(64)));
        assert_eq!(sum_for(&sums, "SHA256SUMS"), None);
        assert_eq!(sum_for(&sums, "low-lite-v1-y.tar.gz"), None);
    }

    /// A tar of `files`, as `tar` writes one (ustar), with a pax header first.
    pub(super) fn tar(files: &[(&str, &[u8])]) -> Vec<u8> {
        fn header(name: &str, size: usize, kind: u8) -> [u8; 512] {
            let mut h = [0u8; 512];
            h[..name.len()].copy_from_slice(name.as_bytes());
            h[100..107].copy_from_slice(b"0000755");
            h[124..135].copy_from_slice(format!("{size:011o}").as_bytes());
            h[156] = kind;
            h[257..263].copy_from_slice(b"ustar\0");
            h[263..265].copy_from_slice(b"00");
            h[148..156].copy_from_slice(b"        ");
            let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
            h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
            h
        }
        let mut out = Vec::new();
        for (name, body) in files {
            let pax = "30 mtime=1700000000.123456789\n";
            out.extend_from_slice(&header("PaxHeader/x", pax.len(), b'x'));
            out.extend_from_slice(pax.as_bytes());
            out.resize(out.len().div_ceil(512) * 512, 0);
            out.extend_from_slice(&header(name, body.len(), b'0'));
            out.extend_from_slice(body);
            out.resize(out.len().div_ceil(512) * 512, 0);
        }
        out.extend_from_slice(&[0u8; 1024]);
        out
    }

    pub(super) fn gz(data: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    #[test]
    fn a_tar_gz_gives_the_programs_it_is_asked_for() {
        let archive = gz(&tar(&[
            ("low-lite-v1-x/README.md", b"read me"),
            ("low-lite-v1-x/low", b"#!/bin/sh\necho low 1\n"),
        ]));
        let want = vec!["low-lite-v1-x/low".to_string()];
        let files = untar_gz(&archive, &want).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files["low-lite-v1-x/low"], b"#!/bin/sh\necho low 1\n");
        assert!(untar_gz(b"not gzip", &want).is_err());
        // A long name, as GNU tar writes it.
        let long = format!("{}/low", "d".repeat(120));
        let mut t = Vec::new();
        let mut h = [0u8; 512];
        h[..13].copy_from_slice(b"././@LongLink");
        h[124..135].copy_from_slice(format!("{:011o}", long.len()).as_bytes());
        h[156] = b'L';
        t.extend_from_slice(&h);
        t.extend_from_slice(long.as_bytes());
        t.resize(t.len().div_ceil(512) * 512, 0);
        t.extend_from_slice(&tar(&[("short", b"x")])[1024..]);
        let files = untar(&t, std::slice::from_ref(&long)).unwrap();
        assert_eq!(files[&long], b"x");
    }

    #[test]
    fn a_zip_gives_the_programs_it_is_asked_for() {
        use std::io::Write;
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        w.start_file("low-lite-v1-w/low.exe", opts).unwrap();
        w.write_all(b"MZ program").unwrap();
        w.start_file("low-lite-v1-w/README.md", opts).unwrap();
        w.write_all(b"read me").unwrap();
        let archive = w.finish().unwrap().into_inner();
        let want = vec!["low-lite-v1-w/low.exe".to_string()];
        let files = unzip(&archive, &want).unwrap();
        assert_eq!(files["low-lite-v1-w/low.exe"], b"MZ program");
    }
}

/// `low update` against a releases page on 127.0.0.1: the new `low` replaces the old one
/// in a temporary folder, a wrong checksum or a missing entry changes nothing.
#[cfg(all(test, unix))]
mod install_tests {
    use super::tests::{gz, tar};
    use super::*;
    use std::collections::HashMap;
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A releases page serving `files` by path; anything else is a 404.
    async fn serve(files: HashMap<String, Vec<u8>>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let files = Arc::new(files);
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let files = files.clone();
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    let mut buf = [0u8; 1024];
                    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                        match sock.read(&mut buf).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => head.extend_from_slice(&buf[..n]),
                        }
                    }
                    let head = String::from_utf8_lossy(&head);
                    let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let (status, body) = match files.get(&path) {
                        Some(b) => ("200 OK", b.clone()),
                        None => ("404 Not Found", b"Not Found".to_vec()),
                    };
                    let reply = format!(
                        "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(reply.as_bytes()).await;
                    let _ = sock.write_all(&body).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        base
    }

    const TARGET: &str = "x86_64-unknown-linux-gnu";

    fn release(program: &[u8], app: bool, sum: Option<String>) -> HashMap<String, Vec<u8>> {
        let name = archive_name("v9.9.9", TARGET, app);
        let stage = name.trim_end_matches(".tar.gz");
        let low_path = format!("{stage}/low");
        let app_path = format!("{stage}/low-app");
        let mut entries: Vec<(&str, &[u8])> = vec![(low_path.as_str(), program)];
        if app {
            entries.push((app_path.as_str(), b"new app"));
        }
        let archive = gz(&tar(&entries));
        let sum = sum.unwrap_or_else(|| hex(&Sha256::digest(&archive)));
        let mut files = HashMap::new();
        files.insert(
            "/r/download/v9.9.9/SHA256SUMS".to_string(),
            format!("{sum}  {name}\n").into_bytes(),
        );
        files.insert(format!("/r/download/v9.9.9/{name}"), archive);
        files
    }

    fn folder(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "low-update-{tag}-{}-{}",
            std::process::id(),
            fastrand_id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fastrand_id() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    }

    const NEW: &[u8] = b"#!/bin/sh\necho 'low 9.9.9'\n";

    #[tokio::test]
    async fn an_update_replaces_low_and_leaves_nothing_behind() {
        let base = serve(release(NEW, false, None)).await;
        let source = Source {
            api: format!("{base}/api"),
            releases: format!("{base}/r"),
        };
        let dir = folder("ok");
        let exe = dir.join("low");
        std::fs::write(&exe, "old").unwrap();
        let done = install(&source, "v9.9.9", TARGET, &exe).await.unwrap();
        assert_eq!(done, [exe.display().to_string()]);
        assert_eq!(std::fs::read(&exe).unwrap(), NEW);
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["low"], "no temporary file is left");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn with_low_app_beside_it_both_come_from_the_full_archive() {
        let base = serve(release(NEW, true, None)).await;
        let source = Source {
            api: String::new(),
            releases: format!("{base}/r"),
        };
        let dir = folder("app");
        let exe = dir.join("low");
        std::fs::write(&exe, "old").unwrap();
        std::fs::write(dir.join("low-app"), "old app").unwrap();
        let done = install(&source, "v9.9.9", TARGET, &exe).await.unwrap();
        assert_eq!(done.len(), 2);
        assert_eq!(std::fs::read(dir.join("low-app")).unwrap(), b"new app");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_wrong_checksum_a_missing_entry_or_a_broken_program_changes_nothing() {
        let dir = folder("bad");
        let exe = dir.join("low");
        std::fs::write(&exe, "old").unwrap();
        let unchanged = |e: anyhow::Error, says: &str| {
            let e = format!("{e:#}");
            assert!(e.contains(says), "{e}");
            assert_eq!(std::fs::read(&exe).unwrap(), b"old");
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "{e}");
        };

        let base = serve(release(NEW, false, Some("0".repeat(64)))).await;
        let source = Source {
            api: String::new(),
            releases: format!("{base}/r"),
        };
        let e = install(&source, "v9.9.9", TARGET, &exe).await.unwrap_err();
        unchanged(e, "does not match SHA256SUMS");

        let mut files = release(NEW, false, None);
        files.insert(
            "/r/download/v9.9.9/SHA256SUMS".into(),
            b"0000  other.tar.gz\n".to_vec(),
        );
        let base = serve(files).await;
        let source = Source {
            api: String::new(),
            releases: format!("{base}/r"),
        };
        let e = install(&source, "v9.9.9", TARGET, &exe).await.unwrap_err();
        unchanged(e, "lists no low-lite-v9.9.9");

        let e = install(&source, "v1.0.0", TARGET, &exe).await.unwrap_err();
        unchanged(e, "the release has no SHA256SUMS (404)");

        let base = serve(release(b"#!/bin/sh\nexit 3\n", false, None)).await;
        let source = Source {
            api: String::new(),
            releases: format!("{base}/r"),
        };
        let e = install(&source, "v9.9.9", TARGET, &exe).await.unwrap_err();
        unchanged(e, "does not run on this computer");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
