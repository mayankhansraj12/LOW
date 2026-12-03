//! The command line: `cargo xtask <command> [options]`. Flags win over the `LOW_*`
//! environment variables, which exist so that workflows can pass secrets and repository
//! settings without shell conditionals; an empty variable counts as unset.

use std::path::PathBuf;

pub const USAGE: &str = "\
usage: cargo xtask <command> [options]

  bundle-mac   build dist/LOW.app: the SwiftUI app with the `low` CLI as its helper
      --release             build `low` with the release profile (LTO, stripped) and
                            strip the app; without it `low` is a debug build
      --universal           arm64 and x86_64 (needs both Rust targets); default: this Mac
      --sign IDENTITY|-     codesign identity; `-` (the default) signs ad hoc. A named
                            identity adds a secure timestamp and the hardened runtime
      --bundle-id ID        CFBundleIdentifier (default io.github.mayankhansraj12.low)

  dmg          pack the app into a compressed disk image with an /Applications link
      --app PATH            the app (default dist/LOW.app)
      --out PATH            the image (default dist/LOW.dmg)
      --sign IDENTITY       also sign the image (skipped for `-`)

  notarize     submit to Apple's notary service, wait, and staple the ticket.
               Does nothing without credentials.
      PATH                  a .dmg, .app or .zip (default dist/LOW.dmg)
      --keychain-profile NAME                 from `xcrun notarytool store-credentials`
      --key FILE.p8 --key-id ID --issuer UUID an App Store Connect API key
      --apple-id EMAIL --team-id TEAM --password APP_SPECIFIC_PASSWORD

  icon         every icon from one 1024 x 1024 PNG: the macOS .icns, the Windows .ico
               and the Linux PNG sizes. The source is --png, else LOW_ICON_PNG, else
               apps/macos/Support/AppIcon.png, else the drawn brand icon
      --png PATH            the source image
      --out PATH            the .icns (default dist/AppIcon.icns)
      --icons DIR           low.ico and hicolor/<n>x<n>/apps/low.png (default dist/icons)

  linux        the Linux packages from built binaries (low and low-app)
      --bin-dir DIR         where they are (default target/release)
      --arch ARCH           x86_64 or aarch64 (default: this machine)
      --deb PATH            build the .deb there (needs dpkg-deb)
      --appdir PATH         lay out the AppDir for appimagetool there
      --png PATH            the icon source, as for `icon`
                            With neither --deb nor --appdir: both, in dist/

  windows      the Windows installer (NSIS) from built binaries (low.exe, low-app.exe)
      --bin-dir DIR         where they are (default target/release)
      --out PATH            the installer (default dist/LOW-<version>-windows-x64-setup.exe)
      --stage-only          lay out its files in target/xtask/windows and stop
      --png PATH            the icon source, as for `icon`

  prices-check list the rows of crates/low-core/src/prices.toml read more than 90 days
               ago (fails when there are any); reads the file only, fetches nothing

  help         this text

Environment (flags win; empty means unset): LOW_SIGN_IDENTITY, LOW_BUNDLE_ID,
LOW_NOTARY_PROFILE, LOW_NOTARY_KEY, LOW_NOTARY_KEY_ID, LOW_NOTARY_ISSUER,
LOW_NOTARY_APPLE_ID, LOW_NOTARY_TEAM_ID, LOW_NOTARY_PASSWORD, LOW_ICON_PNG,
MAKENSIS (the NSIS compiler).
DEVELOPER_DIR picks Xcode (default /Applications/Xcode.app/Contents/Developer).";

/// LOW's bundle identifier, from the project's GitHub address (`mayankhansraj12.github.io`
/// is the maintainer's). It must not change after a release: the app's saved window state, its
/// notification permission and its keychain access are tied to it.
pub const DEFAULT_BUNDLE_ID: &str = "io.github.mayankhansraj12.low";

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Help,
    BundleMac(BundleOptions),
    Dmg(DmgOptions),
    Notarize(NotarizeOptions),
    Icon(IconOptions),
    Linux(LinuxOptions),
    Windows(WindowsOptions),
    PricesCheck,
}

/// Who signs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Identity {
    /// `-`: an ad-hoc signature. Runs on this Mac; Gatekeeper blocks it elsewhere.
    AdHoc,
    /// A certificate in the keychain, e.g. `Developer ID Application: Name (TEAMID)`.
    Named(String),
}

impl Identity {
    fn parse(s: &str) -> Identity {
        if s == "-" {
            Identity::AdHoc
        } else {
            Identity::Named(s.to_string())
        }
    }

    /// What `codesign --sign` takes.
    pub fn as_arg(&self) -> &str {
        match self {
            Identity::AdHoc => "-",
            Identity::Named(name) => name,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct BundleOptions {
    pub release: bool,
    pub universal: bool,
    pub sign: Identity,
    pub bundle_id: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct DmgOptions {
    pub app: Option<PathBuf>,
    pub out: Option<PathBuf>,
    /// `None` and `AdHoc` leave the image unsigned.
    pub sign: Option<Identity>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct NotarizeOptions {
    pub path: Option<PathBuf>,
    /// `None`: nothing to do.
    pub credentials: Option<Credentials>,
}

/// How `notarytool` signs in.
#[derive(Debug, PartialEq, Eq)]
pub enum Credentials {
    Profile(String),
    ApiKey {
        key: PathBuf,
        key_id: String,
        issuer: String,
    },
    AppleId {
        apple_id: String,
        team_id: String,
        password: String,
    },
}

impl Credentials {
    /// The `notarytool` arguments, and the values to keep out of logs.
    pub fn args(&self) -> (Vec<String>, Vec<String>) {
        match self {
            Credentials::Profile(name) => (vec!["--keychain-profile".into(), name.clone()], vec![]),
            Credentials::ApiKey {
                key,
                key_id,
                issuer,
            } => (
                vec![
                    "--key".into(),
                    key.display().to_string(),
                    "--key-id".into(),
                    key_id.clone(),
                    "--issuer".into(),
                    issuer.clone(),
                ],
                vec![],
            ),
            Credentials::AppleId {
                apple_id,
                team_id,
                password,
            } => (
                vec![
                    "--apple-id".into(),
                    apple_id.clone(),
                    "--team-id".into(),
                    team_id.clone(),
                    "--password".into(),
                    password.clone(),
                ],
                vec![password.clone()],
            ),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct IconOptions {
    pub png: Option<PathBuf>,
    pub out: Option<PathBuf>,
    pub icons: Option<PathBuf>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct LinuxOptions {
    pub bin_dir: Option<PathBuf>,
    pub arch: Option<String>,
    pub deb: Option<PathBuf>,
    pub appdir: Option<PathBuf>,
    pub png: Option<PathBuf>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct WindowsOptions {
    pub bin_dir: Option<PathBuf>,
    pub out: Option<PathBuf>,
    pub stage_only: bool,
    pub png: Option<PathBuf>,
}

/// Parse the arguments after `cargo xtask`. `env` looks up an environment variable.
pub fn parse(args: &[String], env: impl Fn(&str) -> Option<String>) -> Result<Command, String> {
    // An empty variable is how a workflow passes a secret that does not exist.
    let env = |key: &str| env(key).filter(|v| !v.is_empty());
    let Some((name, rest)) = args.split_first() else {
        return Ok(Command::Help);
    };
    let mut flags = Flags::new(rest);
    let command = match name.as_str() {
        "help" | "-h" | "--help" => return Ok(Command::Help),
        "prices-check" => {
            if let Some(flag) = flags.next_flag()? {
                return Err(unknown(name, &flag));
            }
            Command::PricesCheck
        }
        "bundle-mac" => {
            let mut o = BundleOptions {
                release: false,
                universal: false,
                sign: env("LOW_SIGN_IDENTITY").map_or(Identity::AdHoc, |s| Identity::parse(&s)),
                bundle_id: env("LOW_BUNDLE_ID").unwrap_or_else(|| DEFAULT_BUNDLE_ID.into()),
            };
            while let Some(flag) = flags.next_flag()? {
                match flag.as_str() {
                    "--release" => o.release = true,
                    "--universal" => o.universal = true,
                    "--sign" => o.sign = Identity::parse(&flags.value(&flag)?),
                    "--bundle-id" => o.bundle_id = flags.value(&flag)?,
                    _ => return Err(unknown(name, &flag)),
                }
            }
            check_bundle_id(&o.bundle_id)?;
            Command::BundleMac(o)
        }
        "dmg" => {
            let mut o = DmgOptions {
                app: None,
                out: None,
                sign: env("LOW_SIGN_IDENTITY").map(|s| Identity::parse(&s)),
            };
            while let Some(flag) = flags.next_flag()? {
                match flag.as_str() {
                    "--app" => o.app = Some(flags.value(&flag)?.into()),
                    "--out" => o.out = Some(flags.value(&flag)?.into()),
                    "--sign" => o.sign = Some(Identity::parse(&flags.value(&flag)?)),
                    _ => return Err(unknown(name, &flag)),
                }
            }
            Command::Dmg(o)
        }
        "notarize" => {
            let mut path = None;
            let mut profile = env("LOW_NOTARY_PROFILE");
            let mut key = env("LOW_NOTARY_KEY");
            let mut key_id = env("LOW_NOTARY_KEY_ID");
            let mut issuer = env("LOW_NOTARY_ISSUER");
            let mut apple_id = env("LOW_NOTARY_APPLE_ID");
            let mut team_id = env("LOW_NOTARY_TEAM_ID");
            let mut password = env("LOW_NOTARY_PASSWORD");
            while let Some(arg) = flags.next_arg()? {
                let slot = match arg.as_str() {
                    "--keychain-profile" => &mut profile,
                    "--key" => &mut key,
                    "--key-id" => &mut key_id,
                    "--issuer" => &mut issuer,
                    "--apple-id" => &mut apple_id,
                    "--team-id" => &mut team_id,
                    "--password" => &mut password,
                    _ if !arg.starts_with('-') && path.is_none() => {
                        path = Some(PathBuf::from(&arg));
                        continue;
                    }
                    _ => return Err(unknown(name, &arg)),
                };
                *slot = Some(flags.value(&arg)?);
            }
            let credentials = credentials(
                profile,
                [key, key_id, issuer],
                [apple_id, team_id, password],
            )?;
            Command::Notarize(NotarizeOptions { path, credentials })
        }
        "icon" => {
            let mut o = IconOptions {
                png: env("LOW_ICON_PNG").map(PathBuf::from),
                out: None,
                icons: None,
            };
            while let Some(flag) = flags.next_flag()? {
                match flag.as_str() {
                    "--png" => o.png = Some(flags.value(&flag)?.into()),
                    "--out" => o.out = Some(flags.value(&flag)?.into()),
                    "--icons" => o.icons = Some(flags.value(&flag)?.into()),
                    _ => return Err(unknown(name, &flag)),
                }
            }
            Command::Icon(o)
        }
        "linux" => {
            let mut o = LinuxOptions {
                png: env("LOW_ICON_PNG").map(PathBuf::from),
                ..LinuxOptions::default()
            };
            while let Some(flag) = flags.next_flag()? {
                match flag.as_str() {
                    "--bin-dir" => o.bin_dir = Some(flags.value(&flag)?.into()),
                    "--arch" => o.arch = Some(flags.value(&flag)?),
                    "--deb" => o.deb = Some(flags.value(&flag)?.into()),
                    "--appdir" => o.appdir = Some(flags.value(&flag)?.into()),
                    "--png" => o.png = Some(flags.value(&flag)?.into()),
                    _ => return Err(unknown(name, &flag)),
                }
            }
            Command::Linux(o)
        }
        "windows" => {
            let mut o = WindowsOptions {
                png: env("LOW_ICON_PNG").map(PathBuf::from),
                ..WindowsOptions::default()
            };
            while let Some(flag) = flags.next_flag()? {
                match flag.as_str() {
                    "--bin-dir" => o.bin_dir = Some(flags.value(&flag)?.into()),
                    "--out" => o.out = Some(flags.value(&flag)?.into()),
                    "--stage-only" => o.stage_only = true,
                    "--png" => o.png = Some(flags.value(&flag)?.into()),
                    _ => return Err(unknown(name, &flag)),
                }
            }
            Command::Windows(o)
        }
        other => return Err(format!("unknown command `{other}`")),
    };
    Ok(command)
}

/// One way to sign in, or none. Mixing ways, or giving half of one, is a mistake.
fn credentials(
    profile: Option<String>,
    api: [Option<String>; 3],
    apple: [Option<String>; 3],
) -> Result<Option<Credentials>, String> {
    let some = |parts: &[Option<String>]| parts.iter().any(Option::is_some);
    let ways = usize::from(profile.is_some()) + usize::from(some(&api)) + usize::from(some(&apple));
    if ways > 1 {
        return Err(
            "notarize: give one kind of credentials: a keychain profile, an API key, or an \
             Apple ID"
                .into(),
        );
    }
    if let Some(name) = profile {
        return Ok(Some(Credentials::Profile(name)));
    }
    if let [Some(key), Some(key_id), Some(issuer)] = api {
        return Ok(Some(Credentials::ApiKey {
            key: key.into(),
            key_id,
            issuer,
        }));
    }
    if some(&api) {
        return Err("notarize: an API key needs --key, --key-id and --issuer".into());
    }
    if let [Some(apple_id), Some(team_id), Some(password)] = apple {
        return Ok(Some(Credentials::AppleId {
            apple_id,
            team_id,
            password,
        }));
    }
    if some(&apple) {
        return Err("notarize: an Apple ID needs --apple-id, --team-id and --password".into());
    }
    Ok(None)
}

/// A bundle identifier: two or more dot-separated parts of letters, digits and hyphens
/// (what Apple allows), e.g. `io.github.someone.low`.
pub fn check_bundle_id(id: &str) -> Result<(), String> {
    let part_ok =
        |p: &str| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if id.split('.').count() >= 2 && id.split('.').all(part_ok) {
        Ok(())
    } else {
        Err(format!(
            "`{id}` is not a bundle identifier: use reverse-DNS parts of letters, digits and \
             hyphens, e.g. io.github.someone.low"
        ))
    }
}

fn unknown(command: &str, arg: &str) -> String {
    format!("{command}: unknown argument `{arg}` (see `cargo xtask help`)")
}

/// `--flag value` and `--flag=value`.
struct Flags<'a> {
    args: std::slice::Iter<'a, String>,
    /// The value after `=` of the flag just read.
    inline: Option<String>,
}

impl<'a> Flags<'a> {
    fn new(args: &'a [String]) -> Self {
        Flags {
            args: args.iter(),
            inline: None,
        }
    }

    /// The next argument, which must be a flag.
    fn next_flag(&mut self) -> Result<Option<String>, String> {
        match self.next_arg()? {
            Some(a) if !a.starts_with('-') => Err(format!("unexpected argument `{a}`")),
            other => Ok(other),
        }
    }

    /// The next argument, split at `=` if it is a flag with an inline value.
    fn next_arg(&mut self) -> Result<Option<String>, String> {
        if let Some(v) = self.inline.take() {
            return Err(format!("`{v}`: this flag takes no value"));
        }
        let Some(arg) = self.args.next() else {
            return Ok(None);
        };
        if arg.starts_with("--")
            && let Some((flag, value)) = arg.split_once('=')
        {
            self.inline = Some(value.to_string());
            return Ok(Some(flag.to_string()));
        }
        Ok(Some(arg.clone()))
    }

    /// The value of `flag`: after its `=`, or the next argument.
    fn value(&mut self, flag: &str) -> Result<String, String> {
        if let Some(v) = self.inline.take() {
            return Ok(v);
        }
        match self.args.next() {
            Some(v) if !v.starts_with("--") => Ok(v.clone()),
            _ => Err(format!("{flag} needs a value")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    fn no_env(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn no_command_or_help_prints_usage() {
        assert_eq!(parse(&[], no_env), Ok(Command::Help));
        assert_eq!(parse(&args("help"), no_env), Ok(Command::Help));
        assert_eq!(parse(&args("--help"), no_env), Ok(Command::Help));
        assert!(
            parse(&args("bundle"), no_env)
                .unwrap_err()
                .contains("unknown command")
        );
    }

    #[test]
    fn bundle_mac_defaults_to_an_ad_hoc_placeholder_build() {
        let Ok(Command::BundleMac(o)) = parse(&args("bundle-mac"), no_env) else {
            panic!("not bundle-mac");
        };
        assert_eq!(
            o,
            BundleOptions {
                release: false,
                universal: false,
                sign: Identity::AdHoc,
                bundle_id: DEFAULT_BUNDLE_ID.into(),
            }
        );
    }

    #[test]
    fn bundle_mac_takes_every_flag_both_ways() {
        let a =
            args("bundle-mac --release --universal --sign=Developer --bundle-id io.github.a.low");
        let Ok(Command::BundleMac(o)) = parse(&a, no_env) else {
            panic!("not bundle-mac");
        };
        assert!(o.release && o.universal);
        assert_eq!(o.sign, Identity::Named("Developer".into()));
        assert_eq!(o.bundle_id, "io.github.a.low");

        // A name with spaces arrives as one argument.
        let a = vec![
            "bundle-mac".to_string(),
            "--sign".into(),
            "Developer ID Application: A B (TEAM123)".into(),
        ];
        let Ok(Command::BundleMac(o)) = parse(&a, no_env) else {
            panic!("not bundle-mac");
        };
        assert_eq!(
            o.sign.as_arg(),
            "Developer ID Application: A B (TEAM123)",
            "the identity is passed to codesign as given"
        );
    }

    #[test]
    fn bundle_mac_rejects_mistakes() {
        let err = |s: &str| parse(&args(s), no_env).unwrap_err();
        assert!(err("bundle-mac --sign").contains("--sign needs a value"));
        assert!(err("bundle-mac --sign --release").contains("--sign needs a value"));
        assert!(err("bundle-mac --fast").contains("unknown argument `--fast`"));
        assert!(err("bundle-mac --release=yes").contains("takes no value"));
        assert!(err("bundle-mac extra").contains("unexpected argument"));
        assert!(err("bundle-mac --bundle-id low").contains("not a bundle identifier"));
        assert!(err("bundle-mac --bundle-id org..low").contains("not a bundle identifier"));
        assert!(err("bundle-mac --bundle-id org.ex_ample.low").contains("not a bundle"));
    }

    #[test]
    fn the_environment_fills_in_and_flags_win() {
        let env = |k: &str| match k {
            "LOW_SIGN_IDENTITY" => Some("Developer ID Application: X (T)".to_string()),
            "LOW_BUNDLE_ID" => Some("io.github.x.low".to_string()),
            _ => None,
        };
        let Ok(Command::BundleMac(o)) = parse(&args("bundle-mac"), env) else {
            panic!("not bundle-mac");
        };
        assert_eq!(
            o.sign,
            Identity::Named("Developer ID Application: X (T)".into())
        );
        assert_eq!(o.bundle_id, "io.github.x.low");
        let Ok(Command::BundleMac(o)) = parse(&args("bundle-mac --sign - --bundle-id a.b"), env)
        else {
            panic!("not bundle-mac");
        };
        assert_eq!((o.sign, o.bundle_id.as_str()), (Identity::AdHoc, "a.b"));

        // A workflow passes a missing secret as an empty string.
        let empty = |_: &str| Some(String::new());
        let Ok(Command::BundleMac(o)) = parse(&args("bundle-mac"), empty) else {
            panic!("not bundle-mac");
        };
        assert_eq!(
            (o.sign, o.bundle_id.as_str()),
            (Identity::AdHoc, DEFAULT_BUNDLE_ID)
        );
    }

    #[test]
    fn dmg_options() {
        assert_eq!(
            parse(&args("dmg"), no_env),
            Ok(Command::Dmg(DmgOptions {
                app: None,
                out: None,
                sign: None
            }))
        );
        assert_eq!(
            parse(&args("dmg --app a/LOW.app --out=b.dmg --sign -"), no_env),
            Ok(Command::Dmg(DmgOptions {
                app: Some("a/LOW.app".into()),
                out: Some("b.dmg".into()),
                sign: Some(Identity::AdHoc),
            }))
        );
    }

    #[test]
    fn notarize_without_credentials_has_nothing_to_do() {
        assert_eq!(
            parse(&args("notarize"), no_env),
            Ok(Command::Notarize(NotarizeOptions {
                path: None,
                credentials: None
            }))
        );
        let empty = |_: &str| Some(String::new());
        let Ok(Command::Notarize(o)) = parse(&args("notarize x.dmg"), empty) else {
            panic!("not notarize");
        };
        assert_eq!(o.path, Some("x.dmg".into()));
        assert_eq!(o.credentials, None);
    }

    #[test]
    fn notarize_takes_one_complete_kind_of_credentials() {
        let Ok(Command::Notarize(o)) = parse(&args("notarize --keychain-profile low"), no_env)
        else {
            panic!("not notarize");
        };
        assert_eq!(o.credentials, Some(Credentials::Profile("low".into())));

        let env = |k: &str| match k {
            "LOW_NOTARY_KEY" => Some("/k/AuthKey.p8".to_string()),
            "LOW_NOTARY_KEY_ID" => Some("ABC".to_string()),
            "LOW_NOTARY_ISSUER" => Some("u-u-i-d".to_string()),
            _ => None,
        };
        let Ok(Command::Notarize(o)) = parse(&args("notarize dist/LOW.dmg"), env) else {
            panic!("not notarize");
        };
        assert_eq!(o.path, Some("dist/LOW.dmg".into()));
        let creds = o.credentials.unwrap();
        assert_eq!(
            creds,
            Credentials::ApiKey {
                key: "/k/AuthKey.p8".into(),
                key_id: "ABC".into(),
                issuer: "u-u-i-d".into()
            }
        );
        assert_eq!(creds.args().1, Vec::<String>::new());

        let a = args("notarize --apple-id a@b.c --team-id T --password secret");
        let Ok(Command::Notarize(o)) = parse(&a, no_env) else {
            panic!("not notarize");
        };
        let (argv, secrets) = o.credentials.unwrap().args();
        assert!(argv.contains(&"secret".to_string()));
        assert_eq!(
            secrets,
            vec!["secret".to_string()],
            "the password is redacted in logs"
        );

        let err = |s: &str| parse(&args(s), no_env).unwrap_err();
        assert!(err("notarize --key k.p8").contains("needs --key, --key-id and --issuer"));
        assert!(err("notarize --apple-id a --password p").contains("needs --apple-id"));
        assert!(err("notarize --keychain-profile p --key-id k").contains("one kind"));
        assert!(err("notarize a.dmg b.dmg").contains("unknown argument `b.dmg`"));
    }

    #[test]
    fn icon_options() {
        assert_eq!(
            parse(&args("icon --png a.png --out b.icns --icons c"), no_env),
            Ok(Command::Icon(IconOptions {
                png: Some("a.png".into()),
                out: Some("b.icns".into()),
                icons: Some("c".into()),
            }))
        );
        // The source can come from the environment; the flag wins.
        let env = |k: &str| (k == "LOW_ICON_PNG").then(|| "brand/icon.png".to_string());
        let Ok(Command::Icon(o)) = parse(&args("icon"), env) else {
            panic!("not icon");
        };
        assert_eq!(o.png, Some("brand/icon.png".into()));
        let Ok(Command::Icon(o)) = parse(&args("icon --png x.png"), env) else {
            panic!("not icon");
        };
        assert_eq!(o.png, Some("x.png".into()));
    }

    #[test]
    fn linux_and_windows_options() {
        assert_eq!(
            parse(&args("linux"), no_env),
            Ok(Command::Linux(LinuxOptions::default()))
        );
        assert_eq!(
            parse(
                &args("linux --bin-dir t/r --arch aarch64 --deb d.deb --appdir=A --png i.png"),
                no_env
            ),
            Ok(Command::Linux(LinuxOptions {
                bin_dir: Some("t/r".into()),
                arch: Some("aarch64".into()),
                deb: Some("d.deb".into()),
                appdir: Some("A".into()),
                png: Some("i.png".into()),
            }))
        );
        assert_eq!(
            parse(
                &args("windows --bin-dir t --out s.exe --stage-only"),
                no_env
            ),
            Ok(Command::Windows(WindowsOptions {
                bin_dir: Some("t".into()),
                out: Some("s.exe".into()),
                stage_only: true,
                png: None,
            }))
        );
        let err = |s: &str| parse(&args(s), no_env).unwrap_err();
        assert!(err("linux --rpm").contains("unknown argument `--rpm`"));
        assert!(err("windows --stage-only=yes").contains("takes no value"));
        assert!(err("linux --deb").contains("--deb needs a value"));
    }

    #[test]
    fn bundle_ids() {
        for ok in [
            "org.example.low",
            "io.github.some-one.low",
            "a.b",
            "A1.b2.C3",
        ] {
            assert_eq!(check_bundle_id(ok), Ok(()), "{ok}");
        }
        for bad in [
            "", "low", ".low", "low.", "a..b", "a.b c", "a.b_c", "a.b/c", "é.b",
        ] {
            assert!(check_bundle_id(bad).is_err(), "{bad}");
        }
    }
}
