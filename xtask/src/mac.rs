//! The macOS app: build both halves, assemble `dist/LOW.app`, sign it, pack it into a
//! disk image and notarize that. Everything here drives Apple's tools (swift, lipo,
//! vtool, codesign, hdiutil, notarytool, stapler), so it runs on macOS only.
//!
//! ```text
//! dist/LOW.app/Contents/Info.plist          from apps/macos/Support/Info.plist.in
//! dist/LOW.app/Contents/PkgInfo
//! dist/LOW.app/Contents/MacOS/LOW           the SwiftUI app (SwiftPM product LowApp)
//! dist/LOW.app/Contents/Helpers/low         the CLI, which the app runs as `low host --stdio`
//! dist/LOW.app/Contents/Resources/AppIcon.icns   only when apps/macos/Support/AppIcon.png exists
//! ```
//!
//! The CLI sits in `Contents/Helpers`, where Apple puts helper tools, and not next to the
//! app's executable: `LOW` and `low` are the same name on a case-insensitive volume.

use crate::args::PLACEHOLDER_BUNDLE_ID;
use crate::args::{BundleOptions, DmgOptions, IconOptions, Identity, NotarizeOptions};
use crate::cmd::{capture, output, run, run_redacted};
use crate::macho::{self, Version};
use crate::{icon, plist};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The workspace version, which the bundle carries.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Where things are.
pub struct Repo {
    pub root: PathBuf,
    /// Cargo's target directory. xtask keeps its own work in `xtask/` there.
    pub target: PathBuf,
    /// What xtask makes: `LOW.app`, `LOW.dmg`.
    pub dist: PathBuf,
}

impl Repo {
    pub fn locate() -> Repo {
        // Cargo sets CARGO_MANIFEST_DIR for `cargo run` too; the compile-time value is the
        // fallback for running the binary by hand.
        let manifest = std::env::var_os("CARGO_MANIFEST_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
        let root = manifest
            .parent()
            .map_or_else(|| manifest.clone(), Path::to_path_buf);
        let target = match std::env::var_os("CARGO_TARGET_DIR").filter(|d| !d.is_empty()) {
            Some(dir) => std::env::current_dir().unwrap_or_default().join(dir),
            None => root.join("target"),
        };
        Repo {
            dist: root.join("dist"),
            target,
            root,
        }
    }

    fn work(&self, part: &str) -> PathBuf {
        self.target.join("xtask").join(part)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arch {
    Arm64,
    X86_64,
}

impl Arch {
    fn host() -> Result<Arch, String> {
        match std::env::consts::ARCH {
            "aarch64" => Ok(Arch::Arm64),
            "x86_64" => Ok(Arch::X86_64),
            other => Err(format!("no Mac has a {other} processor")),
        }
    }

    /// The Rust target.
    fn rust(self) -> &'static str {
        match self {
            Arch::Arm64 => "aarch64-apple-darwin",
            Arch::X86_64 => "x86_64-apple-darwin",
        }
    }

    /// Apple's name, as in `lipo -archs` and Swift triples.
    fn apple(self) -> &'static str {
        match self {
            Arch::Arm64 => "arm64",
            Arch::X86_64 => "x86_64",
        }
    }
}

/// The Xcode that builds the Swift half: `DEVELOPER_DIR` if set, else
/// `/Applications/Xcode.app`, else whatever `xcode-select` chose. (The Command Line Tools
/// alone cannot build the app.) `xcode-select` itself is never changed.
struct Xcode {
    developer_dir: Option<PathBuf>,
}

impl Xcode {
    fn find() -> Xcode {
        let set = std::env::var_os("DEVELOPER_DIR").filter(|d| !d.is_empty());
        let standard = Path::new("/Applications/Xcode.app/Contents/Developer");
        Xcode {
            developer_dir: set
                .map(PathBuf::from)
                .or_else(|| standard.is_dir().then(|| standard.to_path_buf())),
        }
    }

    fn command(&self, program: &str) -> Command {
        let mut cmd = Command::new(program);
        if let Some(dir) = &self.developer_dir {
            cmd.env("DEVELOPER_DIR", dir);
        }
        cmd
    }

    /// The macOS SDK version, e.g. 26.4.
    fn sdk_version(&self) -> Result<Version, String> {
        let mut cmd = self.command("xcrun");
        cmd.args(["--sdk", "macosx", "--show-sdk-version"]);
        let text = output(&mut cmd)?;
        Version::parse(&text).ok_or_else(|| format!("xcrun printed `{}` as the SDK", text.trim()))
    }
}

fn require_macos(command: &str) -> Result<(), String> {
    if cfg!(target_os = "macos") {
        Ok(())
    } else {
        Err(format!(
            "{command} drives Apple's tools and runs on macOS only"
        ))
    }
}

// MARK: bundle-mac

pub fn bundle_mac(repo: &Repo, o: &BundleOptions) -> Result<(), String> {
    require_macos("bundle-mac")?;
    let arches = if o.universal {
        vec![Arch::Arm64, Arch::X86_64]
    } else {
        vec![Arch::host()?]
    };
    let xcode = Xcode::find();
    let sdk = xcode.sdk_version()?;

    let mut helpers = Vec::new();
    for &arch in &arches {
        helpers.push(build_low(repo, arch, o.release, o.universal)?);
    }
    let mut apps = Vec::new();
    for &arch in &arches {
        apps.push(build_app(repo, &xcode, arch, sdk)?);
    }

    let app = repo.dist.join("LOW.app");
    let contents = app.join("Contents");
    remove_dir(&app)?;
    let main = contents.join("MacOS").join(plist::EXECUTABLE);
    let helper = contents.join("Helpers").join("low");
    merge(&apps, &main, &arches)?;
    merge(&helpers, &helper, &arches)?;
    if o.release {
        // The release profile strips `low`; SwiftPM leaves the app's symbol table in.
        run(Command::new("strip").arg("-x").arg(&main))?;
    }

    let template = read_text(&repo.root.join(plist::TEMPLATE))?;
    let info = contents.join("Info.plist");
    write(
        &info,
        plist::info_plist(&template, &o.bundle_id, VERSION)?.as_bytes(),
    )?;
    run(Command::new("plutil").arg("-lint").arg(&info))?;
    write(&contents.join("PkgInfo"), b"APPL????")?;

    let png = repo.root.join(icon::SOURCE);
    let has_icon = png.is_file();
    if has_icon {
        let icns =
            icon::icns_from_png(&read(&png)?).map_err(|e| format!("{}: {e}", png.display()))?;
        write(&contents.join("Resources").join("AppIcon.icns"), &icns)?;
    } else {
        eprintln!(
            "xtask: no {} yet, so the app shows the generic icon",
            icon::SOURCE
        );
    }

    // Inside out, without --deep: the helper, then the bundle (which signs the main
    // executable and seals Info.plist and the resources).
    run(Command::new("xattr").arg("-cr").arg(&app))?;
    codesign(&helper, &o.sign, Some(&format!("{}.helper", o.bundle_id)))?;
    codesign(&app, &o.sign, None)?;
    run(Command::new("codesign")
        .args(["--verify", "--deep", "--strict", "--verbose=2"])
        .arg(&app))?;

    let signed = match &o.sign {
        Identity::AdHoc => "signed ad hoc".to_string(),
        Identity::Named(name) => format!("signed by {name}"),
    };
    let placeholder = if o.bundle_id == PLACEHOLDER_BUNDLE_ID {
        " (placeholder)"
    } else {
        ""
    };
    let names: Vec<&str> = arches.iter().map(|a| a.apple()).collect();
    println!(
        "{}: {}, {}, macOS {} or later (SDK {sdk}), version {VERSION}, {}{placeholder}, {signed}{}",
        app.display(),
        megabytes(tree_size(&app)),
        names.join(" + "),
        plist::MIN_MACOS,
        o.bundle_id,
        if has_icon { "" } else { ", no icon" },
    );
    for (name, path) in [
        ("Contents/MacOS/LOW", &main),
        ("Contents/Helpers/low", &helper),
    ] {
        println!("  {name:<22} {:>8}", megabytes(tree_size(path)));
    }
    Ok(())
}

/// `cargo build -p low` for one architecture. A build for this Mac alone uses the plain
/// target directory, so it reuses an earlier `cargo build -p low`.
fn build_low(repo: &Repo, arch: Arch, release: bool, cross: bool) -> Result<PathBuf, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut cmd = Command::new(cargo);
    cmd.current_dir(&repo.root)
        .args(["build", "--package", "low"]);
    // What `cargo run` set for xtask itself. Build scripts that track these (ring's does)
    // would otherwise rebuild each time `low` is built from here instead of a shell.
    for (key, _) in std::env::vars_os() {
        let name = key.to_string_lossy();
        let set_by_cargo_run = name.starts_with("CARGO_PKG_")
            || name.starts_with("CARGO_MANIFEST_")
            || matches!(
                &*name,
                "CARGO_CRATE_NAME" | "CARGO_BIN_NAME" | "CARGO_PRIMARY_PACKAGE"
            );
        if set_by_cargo_run {
            cmd.env_remove(&key);
        }
    }
    if release {
        cmd.args(["--release", "--locked"]);
    }
    if cross {
        cmd.args(["--target", arch.rust()]);
    }
    run(&mut cmd)?;
    let mut dir = repo.target.clone();
    if cross {
        dir.push(arch.rust());
    }
    dir.push(if release { "release" } else { "debug" });
    Ok(dir.join("low"))
}

/// `swift build` of the app for one architecture, copied out of SwiftPM's build folder.
/// Each architecture has its own scratch folder inside the package's `.build`: SwiftPM's
/// default backend writes every triple to the same output path, so a shared folder would
/// rebuild everything on each switch.
fn build_app(repo: &Repo, xcode: &Xcode, arch: Arch, sdk: Version) -> Result<PathBuf, String> {
    let package = repo.root.join("apps").join("macos");
    let scratch = package.join(".build").join("xtask").join(arch.apple());
    let triple = format!("{}-apple-macosx{}", arch.apple(), plist::MIN_MACOS);
    let swift = |extra: &[&str]| {
        let mut cmd = xcode.command("swift");
        cmd.args([
            "build",
            "-c",
            "release",
            "--product",
            "LowApp",
            "--triple",
            &triple,
        ])
        .arg("--package-path")
        .arg(&package)
        .arg("--scratch-path")
        .arg(&scratch)
        .args(extra)
        // The release workflow sets 11.0 for `low`; the app's minimum is in the triple.
        .env_remove("MACOSX_DEPLOYMENT_TARGET");
        cmd
    };
    run(&mut swift(&[]))?;
    let bin = output(&mut swift(&["--show-bin-path"]))?;
    let built = Path::new(bin.trim()).join("LowApp");
    let staged = repo
        .work("stage")
        .join(arch.apple())
        .join(plist::EXECUTABLE);
    copy(&built, &staged)?;
    fix_sdk_version(xcode, &staged, sdk)?;
    Ok(staged)
}

/// SwiftPM's `swiftbuild` backend runs the linker without `SDKROOT`, so `ld` records the
/// deployment target as the SDK (`sdk 14.0` in `vtool -show-build`). AppKit and SwiftUI
/// decide some behaviour by the SDK an app was linked against, so put the SDK the app was
/// actually compiled with back. The native backend gets it right and is left alone.
fn fix_sdk_version(xcode: &Xcode, binary: &Path, sdk: Version) -> Result<(), String> {
    let want_os = Version::parse(plist::MIN_MACOS).ok_or("MIN_MACOS is not a version")?;
    let slices = macho::slices(&read(binary)?)?;
    let [slice] = slices.as_slice() else {
        return Err(format!("{} should have one architecture", binary.display()));
    };
    if slice.min_os != Some(want_os) {
        return Err(format!(
            "{} is built for macOS {:?}, not {want_os}",
            binary.display(),
            slice.min_os.map(|v| v.to_string())
        ));
    }
    if slice.sdk >= Some(sdk) {
        return Ok(());
    }
    let recorded = slice.sdk.map_or("none".into(), |v| v.to_string());
    eprintln!("xtask: the app records SDK {recorded}; setting it to SDK {sdk}, which built it");
    let fixed = binary.with_extension("sdk");
    let mut cmd = xcode.command("xcrun");
    cmd.args(["vtool", "-set-build-version", "macos"])
        .args([want_os.to_string(), sdk.to_string()])
        .args(["-replace", "-output"])
        .arg(&fixed)
        .arg(binary);
    run(&mut cmd)?;
    fs::rename(&fixed, binary).map_err(|e| format!("cannot replace {}: {e}", binary.display()))?;
    match macho::slices(&read(binary)?)?.as_slice() {
        [s] if s.sdk == Some(sdk) && s.min_os == Some(want_os) => Ok(()),
        other => Err(format!("vtool left {}: {other:?}", binary.display())),
    }
}

/// One binary from per-architecture builds: a copy, or `lipo -create`. Checks that the
/// result holds exactly `arches`.
fn merge(parts: &[PathBuf], out: &Path, arches: &[Arch]) -> Result<(), String> {
    if let [one] = parts {
        copy(one, out)?;
    } else {
        create_dir(out.parent().unwrap_or(out))?;
        run(Command::new("lipo")
            .arg("-create")
            .arg("-output")
            .arg(out)
            .args(parts))?;
    }
    set_executable(out)?;
    let mut got: Vec<String> = macho::slices(&read(out)?)?
        .into_iter()
        .map(|s| s.arch)
        .collect();
    let mut want: Vec<String> = arches.iter().map(|a| a.apple().to_string()).collect();
    got.sort();
    want.sort();
    if got == want {
        Ok(())
    } else {
        Err(format!(
            "{} holds {got:?}, expected {want:?}",
            out.display()
        ))
    }
}

/// Ad hoc for local builds and CI; a named identity adds a secure timestamp and the
/// hardened runtime, which notarization requires. No entitlements: the app is not
/// sandboxed and loads no code but its own.
fn codesign(path: &Path, identity: &Identity, identifier: Option<&str>) -> Result<(), String> {
    let mut cmd = Command::new("codesign");
    cmd.args(["--force", "--sign", identity.as_arg()]);
    if let Identity::Named(_) = identity {
        cmd.args(["--timestamp", "--options", "runtime"]);
    }
    if let Some(id) = identifier {
        cmd.args(["--identifier", id]);
    }
    run(cmd.arg(path))
}

// MARK: dmg

pub fn dmg(repo: &Repo, o: &DmgOptions) -> Result<(), String> {
    require_macos("dmg")?;
    let app = o.app.clone().unwrap_or_else(|| repo.dist.join("LOW.app"));
    if !app.join("Contents").join("Info.plist").is_file() {
        return Err(format!(
            "no app at {} (run `cargo xtask bundle-mac` first)",
            app.display()
        ));
    }
    let name = app.file_name().ok_or("the app path has no name")?;
    let out = o.out.clone().unwrap_or_else(|| repo.dist.join("LOW.dmg"));
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        create_dir(parent)?;
    }
    // The window shows the app and a link to drag it onto.
    let stage = repo.work("dmg");
    remove_dir(&stage)?;
    create_dir(&stage)?;
    run(Command::new("ditto").arg(&app).arg(stage.join(name)))?;
    symlink(Path::new("/Applications"), &stage.join("Applications"))?;

    let mut create = Command::new("hdiutil");
    create
        .args(["create", "-volname", "LOW", "-srcfolder"])
        .arg(&stage)
        .args(["-ov", "-format", "UDZO", "-imagekey", "zlib-level=9"])
        .arg(&out);
    // hdiutil sometimes finds its device busy on CI machines; a second try works.
    let mut tries = 0;
    while let Err(e) = run(&mut create) {
        tries += 1;
        if tries == 3 {
            return Err(e);
        }
        eprintln!("xtask: {e}; trying again");
        std::thread::sleep(std::time::Duration::from_secs(5));
    }
    run(Command::new("hdiutil").arg("verify").arg(&out))?;
    if let Some(Identity::Named(id)) = &o.sign {
        run(Command::new("codesign")
            .args(["--force", "--sign", id, "--timestamp"])
            .arg(&out))?;
        run(Command::new("codesign")
            .args(["--verify", "--strict", "--verbose=2"])
            .arg(&out))?;
    }
    remove_dir(&stage)?;
    println!("{}: {}", out.display(), megabytes(tree_size(&out)));
    Ok(())
}

// MARK: notarize

pub fn notarize(repo: &Repo, o: &NotarizeOptions) -> Result<(), String> {
    let Some(credentials) = &o.credentials else {
        println!(
            "notarize: skipped, no credentials (give --keychain-profile, an API key or an Apple \
             ID, or set LOW_NOTARY_*)"
        );
        return Ok(());
    };
    require_macos("notarize")?;
    let path = o.path.clone().unwrap_or_else(|| repo.dist.join("LOW.dmg"));
    if !path.exists() {
        return Err(format!("nothing to notarize at {}", path.display()));
    }
    let kind = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    let upload = match kind {
        "dmg" | "pkg" | "zip" => path.clone(),
        // The service takes an app as a zip; the ticket is then stapled to the app.
        "app" => {
            let zip = repo.work("notarize").join("LOW.zip");
            create_dir(zip.parent().unwrap_or(&zip))?;
            run(Command::new("ditto")
                .args(["-c", "-k", "--keepParent"])
                .arg(&path)
                .arg(&zip))?;
            zip
        }
        _ => return Err("notarize takes a .dmg, .pkg, .zip or .app".into()),
    };
    let xcode = Xcode::find();
    let (login, secrets) = credentials.args();
    let mut submit = xcode.command("xcrun");
    submit
        .args(["notarytool", "submit"])
        .arg(&upload)
        .args(["--wait", "--output-format", "json"])
        .args(&login);
    let (exit, reply) = capture(&mut submit, &secrets)?;
    let status = json_string(&reply, "status");
    let id = json_string(&reply, "id");
    println!(
        "notarize: submission {} is {}",
        id.as_deref().unwrap_or("?"),
        status.as_deref().unwrap_or("unknown")
    );
    if status.as_deref() != Some("Accepted") {
        if let Some(id) = &id {
            let mut log = xcode.command("xcrun");
            log.args(["notarytool", "log", id]).args(&login);
            let _ = run_redacted(&mut log, &secrets);
        }
        return Err(format!("notarization failed ({exit}): {}", reply.trim()));
    }
    if kind != "zip" {
        run(xcode
            .command("xcrun")
            .args(["stapler", "staple"])
            .arg(&path))?;
        run(xcode
            .command("xcrun")
            .args(["stapler", "validate"])
            .arg(&path))?;
    }
    Ok(())
}

/// The string value of the last `"key"` in flat JSON objects, as `notarytool
/// --output-format json` prints them (the last is the final word).
fn json_string(json: &str, key: &str) -> Option<String> {
    let after = &json[json.rfind(&format!("\"{key}\""))? + key.len() + 2..];
    let after = after
        .trim_start()
        .strip_prefix(':')?
        .trim_start()
        .strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = after.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

// MARK: icon

pub fn icon(repo: &Repo, o: &IconOptions) -> Result<(), String> {
    let png = o
        .png
        .clone()
        .unwrap_or_else(|| repo.root.join(icon::SOURCE));
    let out = o
        .out
        .clone()
        .unwrap_or_else(|| repo.dist.join("AppIcon.icns"));
    let icns = icon::icns_from_png(&read(&png)?).map_err(|e| format!("{}: {e}", png.display()))?;
    write(&out, &icns)?;
    println!(
        "{}: {} images, {}",
        out.display(),
        icon::IMAGES.len(),
        megabytes(icns.len() as u64)
    );
    Ok(())
}

// MARK: files

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

fn read_text(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    create_dir(path.parent().unwrap_or(path))?;
    fs::write(path, data).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    create_dir(to.parent().unwrap_or(to))?;
    fs::copy(from, to)
        .map(drop)
        .map_err(|e| format!("cannot copy {} to {}: {e}", from.display(), to.display()))
}

fn create_dir(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|e| format!("cannot create {}: {e}", path.display()))
}

fn remove_dir(path: &Path) -> Result<(), String> {
    match fs::remove_dir_all(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("cannot remove {}: {e}", path.display()))
        }
        _ => Ok(()),
    }
}

#[cfg(unix)]
fn set_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("cannot make {} executable: {e}", path.display()))
}

#[cfg(not(unix))]
fn set_executable(_: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(unix)]
fn symlink(target: &Path, link: &Path) -> Result<(), String> {
    std::os::unix::fs::symlink(target, link)
        .map_err(|e| format!("cannot link {}: {e}", link.display()))
}

#[cfg(not(unix))]
fn symlink(_: &Path, link: &Path) -> Result<(), String> {
    Err(format!("cannot link {} here", link.display()))
}

/// Bytes in a file, or in every file under a folder (links not followed).
fn tree_size(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_dir() {
        return if meta.is_file() { meta.len() } else { 0 };
    }
    fs::read_dir(path)
        .map(|entries| entries.flatten().map(|e| tree_size(&e.path())).sum())
        .unwrap_or(0)
}

/// Decimal megabytes, as Finder shows them.
fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1e6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_strings_from_notarytool() {
        let reply = r#"{"message":"Processing complete","id":"2efe2717-52ef-43a5-96dc-0797e4ca1041","status" : "Accepted","path":"a \"b\"\\c"}"#;
        assert_eq!(
            json_string(reply, "id").as_deref(),
            Some("2efe2717-52ef-43a5-96dc-0797e4ca1041")
        );
        assert_eq!(json_string(reply, "status").as_deref(), Some("Accepted"));
        assert_eq!(json_string(reply, "path").as_deref(), Some("a \"b\"\\c"));
        assert_eq!(json_string(reply, "missing"), None);
        assert_eq!(json_string(r#"{"status":1}"#, "status"), None);
        assert_eq!(json_string(r#"{"status":"unterminated"#, "status"), None);
        let progress = "{\"status\":\"In Progress\"}\n{\"status\":\"Invalid\"}\n";
        assert_eq!(json_string(progress, "status").as_deref(), Some("Invalid"));
    }

    #[test]
    fn sizes() {
        assert_eq!(megabytes(12_345_678), "12.3 MB");
        let dir = std::env::temp_dir().join(format!("xtask-size-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("a/b")).unwrap();
        fs::write(dir.join("a/one"), [0u8; 10]).unwrap();
        fs::write(dir.join("a/b/two"), [0u8; 32]).unwrap();
        assert_eq!(tree_size(&dir), 42);
        assert_eq!(tree_size(&dir.join("a/one")), 10);
        assert_eq!(tree_size(&dir.join("none")), 0);
        remove_dir(&dir).unwrap();
        remove_dir(&dir).unwrap();
    }

    #[test]
    fn architectures_have_both_names() {
        assert_eq!(
            (Arch::Arm64.rust(), Arch::Arm64.apple()),
            ("aarch64-apple-darwin", "arm64")
        );
        assert_eq!(
            (Arch::X86_64.rust(), Arch::X86_64.apple()),
            ("x86_64-apple-darwin", "x86_64")
        );
    }

    #[test]
    fn the_repository_is_found_from_the_manifest() {
        let repo = Repo::locate();
        assert!(repo.root.join("Cargo.toml").is_file());
        assert!(repo.root.join(plist::TEMPLATE).is_file());
        assert_eq!(repo.dist, repo.root.join("dist"));
    }
}
