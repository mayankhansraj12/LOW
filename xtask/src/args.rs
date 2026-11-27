//! The command line: `cargo xtask <command> [options]`. Flags win over the `LOW_*`
//! environment variables, which exist so that workflows can pass repository settings
//! without shell conditionals; an empty variable counts as unset.

use std::path::PathBuf;

pub const USAGE: &str = "\
usage: cargo xtask <command> [options]

  bundle-mac   build dist/LOW.app: the SwiftUI app with the `low` CLI as its helper
      --release             build `low` with the release profile (LTO, stripped) and
                            strip the app; without it `low` is a debug build
      --universal           arm64 and x86_64 (needs both Rust targets); default: this Mac
      --sign IDENTITY|-     codesign identity; `-` (the default) signs ad hoc. A named
                            identity adds a secure timestamp and the hardened runtime
      --bundle-id ID        CFBundleIdentifier (default org.example.low, a placeholder)

  icon         turn apps/macos/Support/AppIcon.png (1024 x 1024) into an .icns
      --png PATH            the source image
      --out PATH            the icon (default dist/AppIcon.icns)

  help         this text

Environment (flags win; empty means unset): LOW_SIGN_IDENTITY, LOW_BUNDLE_ID.
DEVELOPER_DIR picks Xcode (default /Applications/Xcode.app/Contents/Developer).";

/// The bundle identifier until the owner picks one: `example.org` is reserved for
/// documentation (RFC 2606), so it can never collide with a real app. Changing it later
/// resets the app's saved window state and its notification permission.
pub const PLACEHOLDER_BUNDLE_ID: &str = "org.example.low";

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Help,
    BundleMac(BundleOptions),
    Icon(IconOptions),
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
pub struct IconOptions {
    pub png: Option<PathBuf>,
    pub out: Option<PathBuf>,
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
        "bundle-mac" => {
            let mut o = BundleOptions {
                release: false,
                universal: false,
                sign: env("LOW_SIGN_IDENTITY").map_or(Identity::AdHoc, |s| Identity::parse(&s)),
                bundle_id: env("LOW_BUNDLE_ID").unwrap_or_else(|| PLACEHOLDER_BUNDLE_ID.into()),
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
        "icon" => {
            let mut o = IconOptions {
                png: None,
                out: None,
            };
            while let Some(flag) = flags.next_flag()? {
                match flag.as_str() {
                    "--png" => o.png = Some(flags.value(&flag)?.into()),
                    "--out" => o.out = Some(flags.value(&flag)?.into()),
                    _ => return Err(unknown(name, &flag)),
                }
            }
            Command::Icon(o)
        }
        other => return Err(format!("unknown command `{other}`")),
    };
    Ok(command)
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
                bundle_id: PLACEHOLDER_BUNDLE_ID.into(),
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
            (Identity::AdHoc, PLACEHOLDER_BUNDLE_ID)
        );
    }

    #[test]
    fn icon_options() {
        assert_eq!(
            parse(&args("icon --png a.png --out b.icns"), no_env),
            Ok(Command::Icon(IconOptions {
                png: Some("a.png".into()),
                out: Some("b.icns".into()),
            }))
        );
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
