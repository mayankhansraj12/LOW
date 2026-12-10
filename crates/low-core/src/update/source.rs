//! Where LOW asks for releases and downloads them from: LOW's own addresses, or
//! `LOW_API_BASE` and `LOW_RELEASES_BASE` (tests and mirrors), as install.sh reads them.
//! Only https, or http to this computer (`127.0.0.1`, `localhost`, `[::1]`).

/// Where release files are downloaded from: `<base>/download/<tag>/<file>`.
pub const RELEASES_BASE: &str = "https://github.com/mayankhansraj12/LOW/releases";

/// Where to ask and download from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// The releases API (`<api>/latest`); empty when LOW has none.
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
                .or_else(|| super::RELEASES_API.map(str::to_string))
                .unwrap_or_default(),
            releases: set("LOW_RELEASES_BASE").unwrap_or_else(|| RELEASES_BASE.to_string()),
        }
    }

    /// [`Source::from_env`] with this process's environment.
    pub fn from_process() -> Self {
        Self::from_env(|k| std::env::var(k).ok())
    }

    /// The address of release `tag`'s `file`.
    pub fn file_url(&self, tag: &str, file: &str) -> String {
        format!(
            "{}/download/{tag}/{file}",
            self.releases.trim_end_matches('/')
        )
    }
}

/// Whether LOW may ask `url`: https anywhere, http only on this computer.
pub fn allowed(url: &str) -> bool {
    let Ok(u) = reqwest::Url::parse(url.trim()) else {
        return false;
    };
    match u.scheme() {
        "https" => true,
        "http" => u.host_str().is_some_and(|h| {
            h.eq_ignore_ascii_case("localhost") || h == "127.0.0.1" || h == "[::1]"
        }),
        _ => false,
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
            "LOW_RELEASES_BASE" => Some("http://127.0.0.1:1/r/".into()),
            _ => None,
        });
        assert_eq!(
            (s.api.as_str(), s.releases.as_str()),
            ("http://127.0.0.1:1/api", "http://127.0.0.1:1/r/")
        );
        assert_eq!(
            s.file_url("v1.0.0", "SHA256SUMS"),
            "http://127.0.0.1:1/r/download/v1.0.0/SHA256SUMS"
        );
    }

    #[test]
    fn only_https_or_http_to_this_computer() {
        for ok in [
            "https://github.com/x",
            "https://example.invalid:8443/r",
            "http://127.0.0.1:9/r",
            "http://localhost/r",
            "http://[::1]:80/r",
        ] {
            assert!(allowed(ok), "{ok}");
        }
        for no in [
            "http://github.com/x",
            "http://127.0.0.2/r",
            "http://10.0.0.1/r",
            "http://localhost.example.com/r",
            "ftp://127.0.0.1/r",
            "file:///etc/passwd",
            "not a url",
            "",
        ] {
            assert!(!allowed(no), "{no}");
        }
    }
}
