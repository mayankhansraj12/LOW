//! LOW's named sets of domains for the allowlist (`[sandbox] allow_sets`), offered in
//! Settings as switches, all off until chosen (plan-windows-shell decision 12). Each
//! domain covers its subdomains.

/// One named set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Set {
    /// As config.toml writes it: `rust`.
    pub name: &'static str,
    /// As Settings shows it: `Rust (crates.io)`.
    pub title: &'static str,
    pub domains: &'static [&'static str],
    /// A line shown beside the switch, when the set needs one.
    pub warning: Option<&'static str>,
}

/// Every set, in the order Settings shows them.
pub const ALL: &[Set] = &[
    Set {
        name: "rust",
        title: "Rust (crates.io)",
        domains: &[
            "crates.io",
            "static.crates.io",
            "index.crates.io",
            "static.rust-lang.org",
        ],
        warning: None,
    },
    Set {
        name: "npm",
        title: "npm",
        domains: &["registry.npmjs.org"],
        warning: None,
    },
    Set {
        name: "python",
        title: "Python (PyPI)",
        domains: &["pypi.org", "files.pythonhosted.org"],
        warning: None,
    },
    Set {
        name: "go",
        title: "Go modules",
        domains: &["proxy.golang.org", "sum.golang.org"],
        warning: None,
    },
    Set {
        name: "maven",
        title: "Maven Central",
        domains: &["repo.maven.apache.org", "repo1.maven.org"],
        warning: None,
    },
    Set {
        name: "rubygems",
        title: "RubyGems",
        domains: &["rubygems.org"],
        warning: None,
    },
    Set {
        name: "nuget",
        title: "NuGet",
        domains: &["api.nuget.org", "globalcdn.nuget.org"],
        warning: None,
    },
    Set {
        name: "github",
        title: "GitHub",
        domains: &["github.com", "githubusercontent.com"],
        warning: Some("GitHub can also receive data"),
    },
];

/// The set named `name` (any case).
pub fn find(name: &str) -> Option<&'static Set> {
    let name = name.trim();
    ALL.iter().find(|s| s.name.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sets_of_decision_12_with_githubs_warning() {
        let names: Vec<&str> = ALL.iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            [
                "rust", "npm", "python", "go", "maven", "rubygems", "nuget", "github"
            ]
        );
        assert_eq!(
            find("GitHub").unwrap().warning,
            Some("GitHub can also receive data")
        );
        assert!(
            ALL.iter()
                .filter(|s| s.name != "github")
                .all(|s| s.warning.is_none())
        );
        for s in ALL {
            for d in s.domains {
                assert!(super::super::rules::Entry::parse(d).is_some(), "{d}");
            }
        }
        assert!(find("cpan").is_none());
    }
}
