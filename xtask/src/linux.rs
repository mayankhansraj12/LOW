//! Linux packages from built binaries: a `.deb` through `dpkg-deb`, and the AppDir that
//! `appimagetool` turns into an AppImage. Both carry `low` and `low-app` in `usr/bin`,
//! the desktop entry (`packaging/linux/low.desktop`, which registers `low://` links) and
//! the icon at every `hicolor` size.
//!
//! ```text
//! usr/bin/low, usr/bin/low-app
//! usr/share/applications/low.desktop
//! usr/share/icons/hicolor/<n>x<n>/apps/low.png      n = 16 ... 512
//! usr/share/doc/low/copyright
//! DEBIAN/control                                    the .deb only
//! AppRun, low.desktop, low.png, .DirIcon            the AppDir only
//! ```
//!
//! Nothing here downloads anything: the release workflow fetches `appimagetool` (pinned,
//! checksummed) and runs it on the AppDir.

use crate::args::LinuxOptions;
use crate::cmd::run as run_cmd;
use crate::fsx::{megabytes, read_text, remove_dir, tree_size};
use crate::icon::{self, APP_ID, Icons, LINUX_SIZES};
use crate::mac::{Repo, VERSION};
use crate::stage::{self, Entry, Licences, write_tree};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The desktop entry, relative to the repository root.
pub const DESKTOP: &str = "packaging/linux/low.desktop";

/// The Debian package name.
pub const PACKAGE: &str = "low";

/// A placeholder until the project has a contact address: `example.org` is reserved.
pub const MAINTAINER: &str = "The LOW contributors <low@example.org>";

/// The scheme `low://` links use.
pub const SCHEME_MIME: &str = "x-scheme-handler/low";

/// Debian's name for a Rust architecture.
pub fn deb_arch(arch: &str) -> Result<&'static str, String> {
    match arch {
        "x86_64" => Ok("amd64"),
        "aarch64" => Ok("arm64"),
        other => Err(format!(
            "no Linux package for `{other}`: use x86_64 or aarch64"
        )),
    }
}

/// A Cargo version as a Debian one: a pre-release sorts before its release there only
/// with `~` (`0.2.0~rc.1` < `0.2.0`).
pub fn deb_version(version: &str) -> String {
    match version.split_once('-') {
        Some((release, pre)) => format!("{release}~{pre}"),
        None => version.to_string(),
    }
}

/// `DEBIAN/control`. The window libraries are recommended rather than required: `low`
/// itself runs without them, and every desktop has them.
pub fn control(version: &str, arch: &str, installed_kib: u64) -> String {
    format!(
        "Package: {PACKAGE}\n\
         Version: {}\n\
         Architecture: {arch}\n\
         Maintainer: {MAINTAINER}\n\
         Installed-Size: {installed_kib}\n\
         Section: devel\n\
         Priority: optional\n\
         Depends: libc6 (>= 2.35), libgcc-s1\n\
         Recommends: libgl1, libegl1, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, \
         libwayland-egl1, libx11-6, libxcursor1, libxrandr2, libxi6\n\
         Description: AI coding-agent app that runs well on low-end machines\n \
         LOW runs local GGUF models through llama.cpp and cloud models through the\n \
         Anthropic, OpenAI and OpenAI-compatible APIs, several sessions side by side.\n \
         .\n \
         This package has the desktop app (low-app) and the low command with its\n \
         terminal interface. Local models need llama.cpp's llama-server.\n",
        deb_version(version)
    )
}

/// `usr/share/doc/low/copyright` in Debian's machine-readable format.
pub fn copyright(licences: &Licences) -> String {
    // A licence text in a field: each line indented one space, empty lines as " .".
    let field = |text: &str| -> String {
        text.trim_end()
            .lines()
            .map(|l| {
                if l.trim().is_empty() {
                    " .\n".to_string()
                } else {
                    format!(" {l}\n")
                }
            })
            .collect()
    };
    format!(
        "Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/\n\
         Upstream-Name: LOW\n\n\
         Files: *\n\
         Copyright: The LOW contributors\n\
         License: MIT or Apache-2.0\n\n\
         License: MIT\n{}\n\
         License: Apache-2.0\n{}",
        field(&licences.mit),
        field(&licences.apache)
    )
}

/// The AppImage's entry point: the app, with the `low` command on its `PATH`.
pub const APP_RUN: &str = "#!/bin/sh\n\
# The AppImage's entry point: start the app, with the bundled `low` command on its PATH.\n\
here=\"$(dirname \"$(readlink -f \"$0\")\")\"\n\
export PATH=\"$here/usr/bin:$PATH\"\n\
exec \"$here/usr/bin/low-app\" \"$@\"\n";

/// The `[Desktop Entry]` group as keys and values. Other groups and comments are skipped.
pub fn parse_desktop(text: &str) -> Result<BTreeMap<String, String>, String> {
    let mut entries = BTreeMap::new();
    let mut group = None;
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            group = Some(name.to_string());
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("line {}: not `key=value`: {line}", n + 1));
        };
        match group.as_deref() {
            Some("Desktop Entry") => {
                if entries
                    .insert(key.trim().to_string(), value.trim().to_string())
                    .is_some()
                {
                    return Err(format!("line {}: `{}` twice", n + 1, key.trim()));
                }
            }
            Some(_) => {}
            None => return Err(format!("line {}: before the first group", n + 1)),
        }
    }
    if group.is_none() {
        return Err("no [Desktop Entry] group".into());
    }
    Ok(entries)
}

/// The desktop entry the packages need: it starts `low-app`, shows the `low` icon and
/// takes `low://` links.
pub fn check_desktop(text: &str) -> Result<(), String> {
    let e = parse_desktop(text)?;
    let get = |k: &str| e.get(k).map(String::as_str).unwrap_or("");
    let mut wrong = Vec::new();
    if get("Type") != "Application" {
        wrong.push("Type=Application".to_string());
    }
    if get("Name").is_empty() {
        wrong.push("a Name".to_string());
    }
    if get("Exec").split_whitespace().next() != Some("low-app") {
        wrong.push("Exec=low-app …".to_string());
    }
    if !get("Exec").contains("%u") {
        wrong.push("%u in Exec, for the link".to_string());
    }
    if get("Icon") != APP_ID {
        wrong.push(format!("Icon={APP_ID}"));
    }
    if !get("MimeType").split(';').any(|m| m == SCHEME_MIME) {
        wrong.push(format!("{SCHEME_MIME} in MimeType"));
    }
    if !get("Categories").ends_with(';') || !get("MimeType").ends_with(';') {
        wrong.push("lists that end with `;`".to_string());
    }
    if get("Terminal") != "false" {
        wrong.push("Terminal=false".to_string());
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(format!("{DESKTOP} needs {}", wrong.join(", ")))
    }
}

/// What both packages hold under `usr/`.
pub fn usr_files(
    low: PathBuf,
    app: PathBuf,
    icons: &Icons,
    desktop: &str,
    licences: &Licences,
) -> Vec<Entry> {
    let mut files = vec![
        Entry::file("usr/bin/low", low, true),
        Entry::file("usr/bin/low-app", app, true),
        Entry::bytes(format!("usr/share/applications/{APP_ID}.desktop"), desktop),
    ];
    for (size, png) in &icons.pngs {
        files.push(Entry::bytes(
            format!("usr/share/icons/{}", Icons::hicolor_path(*size)),
            png.clone(),
        ));
    }
    files.push(Entry::bytes(
        format!("usr/share/doc/{PACKAGE}/copyright"),
        copyright(licences),
    ));
    files
}

/// What an AppDir adds at its root: the entry point, and the desktop entry and icon
/// `appimagetool` looks for there.
pub fn appdir_files(icons: &Icons, desktop: &str) -> Vec<Entry> {
    let icon = icons.png(256).unwrap_or_default().to_vec();
    vec![
        Entry::script("AppRun", APP_RUN),
        Entry::bytes(format!("{APP_ID}.desktop"), desktop),
        Entry::bytes(format!("{APP_ID}.png"), icon.clone()),
        Entry::bytes(".DirIcon", icon),
    ]
}

/// `cargo xtask linux`.
pub fn run(repo: &Repo, o: &LinuxOptions) -> Result<(), String> {
    let bin_dir = o
        .bin_dir
        .clone()
        .unwrap_or_else(|| repo.target.join("release"));
    let arch = o
        .arch
        .clone()
        .unwrap_or_else(|| std::env::consts::ARCH.into());
    let debian_arch = deb_arch(&arch)?;
    let (low, app) = stage::binaries(&bin_dir, "")?;
    let desktop = read_text(&repo.root.join(DESKTOP))?;
    check_desktop(&desktop)?;
    let source = icon::Source::pick(&repo.root, o.png.as_deref());
    println!("icon from {}", source.describe());
    let icons = Icons::render(&source.load()?)?;
    debug_assert_eq!(icons.pngs.len(), LINUX_SIZES.len());
    let licences = Licences::read(&repo.root)?;
    let usr = usr_files(low, app, &icons, &desktop, &licences);

    let (deb, appdir) = match (&o.deb, &o.appdir) {
        (None, None) => (
            Some(repo.dist.join(format!(
                "{PACKAGE}_{}_{debian_arch}.deb",
                deb_version(VERSION)
            ))),
            Some(repo.dist.join("LOW.AppDir")),
        ),
        (deb, appdir) => (deb.clone(), appdir.clone()),
    };
    if let Some(out) = deb {
        build_deb(repo, &usr, debian_arch, &out)?;
    }
    if let Some(dir) = appdir {
        remove_dir(&dir)?;
        write_tree(&dir, &usr)?;
        write_tree(&dir, &appdir_files(&icons, &desktop))?;
        println!(
            "{}: {} (run appimagetool on it)",
            dir.display(),
            megabytes(tree_size(&dir))
        );
    }
    Ok(())
}

fn build_deb(repo: &Repo, usr: &[Entry], arch: &str, out: &Path) -> Result<(), String> {
    let root = repo.work("deb");
    remove_dir(&root)?;
    let bytes = write_tree(&root, usr)?;
    write_tree(
        &root,
        &[Entry::bytes(
            "DEBIAN/control",
            control(VERSION, arch, bytes.div_ceil(1024)),
        )],
    )?;
    if let Some(parent) = out.parent() {
        crate::fsx::create_dir(parent)?;
    }
    // xz, not the zstd Ubuntu's dpkg picks by default: Debian's dpkg before 1.21.18 cannot
    // read zstd packages.
    run_cmd(
        Command::new("dpkg-deb")
            .args(["--build", "--root-owner-group", "-Zxz"])
            .arg(&root)
            .arg(out),
    )
    .map_err(|e| format!("{e} (the .deb needs dpkg-deb, which Debian and Ubuntu have)"))?;
    remove_dir(&root)?;
    println!("{}: {}", out.display(), megabytes(tree_size(out)));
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

    fn real_desktop() -> String {
        std::fs::read_to_string(repo_root().join(DESKTOP)).unwrap()
    }

    #[test]
    fn the_desktop_entry_starts_the_app_and_takes_low_links() {
        let text = real_desktop();
        check_desktop(&text).unwrap();
        let e = parse_desktop(&text).unwrap();
        assert_eq!(e["Name"], "LOW");
        assert_eq!(e["Exec"], "low-app %u");
        assert_eq!(e["Icon"], "low");
        assert_eq!(e["MimeType"], "x-scheme-handler/low;");
        assert_eq!(
            e["StartupWMClass"], "low",
            "the app id low-app sets, so docks group its window under this entry"
        );
        assert!(e["Categories"].split(';').any(|c| c == "Development"));
    }

    #[test]
    fn a_desktop_entry_that_lost_what_the_packages_need_is_refused() {
        let text = real_desktop();
        for (from, to, says) in [
            (
                "MimeType=x-scheme-handler/low;",
                "MimeType=text/plain;",
                "MimeType",
            ),
            ("Exec=low-app %u", "Exec=low %u", "Exec=low-app"),
            ("Exec=low-app %u", "Exec=low-app", "%u"),
            ("Icon=low", "Icon=low-app", "Icon=low"),
            (
                "Categories=Development;IDE;",
                "Categories=Development",
                "end with",
            ),
        ] {
            let broken = text.replace(from, to);
            assert_ne!(broken, text, "{from}");
            let err = check_desktop(&broken).unwrap_err();
            assert!(err.contains(says), "{from}: {err}");
        }
        assert!(parse_desktop("Name=x\n").unwrap_err().contains("before"));
        assert!(
            parse_desktop("")
                .unwrap_err()
                .contains("no [Desktop Entry]")
        );
        assert!(
            parse_desktop("[Desktop Entry]\nName=a\nName=b\n")
                .unwrap_err()
                .contains("twice")
        );
        // Other groups (actions) are allowed and skipped.
        let e = parse_desktop("[Desktop Entry]\nName=a\n[Desktop Action new]\nName=b\n").unwrap();
        assert_eq!(e["Name"], "a");
    }

    #[test]
    fn debian_names_for_arches_and_versions() {
        assert_eq!(deb_arch("x86_64"), Ok("amd64"));
        assert_eq!(deb_arch("aarch64"), Ok("arm64"));
        assert!(deb_arch("riscv64").is_err());
        assert_eq!(deb_version("0.2.0"), "0.2.0");
        assert_eq!(deb_version("0.2.0-rc.1"), "0.2.0~rc.1");
        assert_eq!(deb_version("1.0.0-beta.2+b5"), "1.0.0~beta.2+b5");
    }

    #[test]
    fn the_control_file_has_the_fields_dpkg_needs() {
        let text = control("0.3.0-rc.1", "arm64", 12_345);
        let mut fields = BTreeMap::new();
        for line in text.lines().filter(|l| !l.starts_with(' ')) {
            let (k, v) = line.split_once(": ").unwrap();
            fields.insert(k, v);
        }
        assert_eq!(fields["Package"], "low");
        assert_eq!(fields["Version"], "0.3.0~rc.1");
        assert_eq!(fields["Architecture"], "arm64");
        assert_eq!(fields["Installed-Size"], "12345");
        assert!(fields["Maintainer"].contains('<'), "a name and an address");
        assert!(fields["Depends"].starts_with("libc6"));
        assert!(fields["Recommends"].contains("libxkbcommon0"));
        assert!(text.ends_with('\n'), "dpkg wants a final newline");
        // The long description: indented lines, an empty one written " .".
        assert!(text.contains("\n .\n"));
        assert!(!text.contains("\n\n"), "no blank line inside the paragraph");
    }

    #[test]
    fn the_copyright_file_holds_both_licences() {
        let text = copyright(&Licences {
            mit: "MIT\n\nPermission is granted\n".into(),
            apache: "Apache\n".into(),
        });
        assert!(text.starts_with("Format: https://www.debian.org/"));
        assert!(text.contains("License: MIT or Apache-2.0\n"));
        assert!(text.contains("License: MIT\n MIT\n .\n Permission is granted\n"));
        assert!(text.contains("License: Apache-2.0\n Apache\n"));
    }

    #[test]
    fn both_packages_hold_the_programs_the_entry_and_every_icon() {
        let icons = Icons::render(&crate::placeholder::draw(icon::SOURCE_SIZE)).unwrap();
        let licences = Licences {
            mit: "m".into(),
            apache: "a".into(),
        };
        let usr = usr_files(
            "b/low".into(),
            "b/low-app".into(),
            &icons,
            "[Desktop Entry]\n",
            &licences,
        );
        let paths: Vec<&str> = usr.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(
            paths[..3],
            [
                "usr/bin/low",
                "usr/bin/low-app",
                "usr/share/applications/low.desktop"
            ]
        );
        assert!(usr[0].executable && usr[1].executable && !usr[2].executable);
        for size in LINUX_SIZES {
            let path = format!("usr/share/icons/hicolor/{size}x{size}/apps/low.png");
            assert!(paths.contains(&path.as_str()), "{path}");
        }
        assert_eq!(paths.last(), Some(&"usr/share/doc/low/copyright"));

        let root = appdir_files(&icons, "[Desktop Entry]\n");
        let names: Vec<&str> = root.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(names, ["AppRun", "low.desktop", "low.png", ".DirIcon"]);
        assert!(root[0].executable);
        assert_eq!(
            root[2].data,
            stage::Data::Bytes(icons.png(256).unwrap().to_vec())
        );
    }

    #[test]
    fn app_run_starts_the_app_from_wherever_the_image_is_mounted() {
        assert!(APP_RUN.starts_with("#!/bin/sh\n"));
        assert!(APP_RUN.contains("readlink -f \"$0\""));
        assert!(APP_RUN.contains("export PATH=\"$here/usr/bin:$PATH\""));
        assert!(
            APP_RUN
                .trim_end()
                .ends_with("exec \"$here/usr/bin/low-app\" \"$@\"")
        );
        #[cfg(unix)]
        {
            let status = Command::new("sh")
                .args(["-n", "-c", APP_RUN])
                .status()
                .unwrap();
            assert!(status.success(), "AppRun parses");
        }
    }
}
