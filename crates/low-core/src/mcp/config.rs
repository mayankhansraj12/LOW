//! The MCP servers of a session and of Settings: config.toml's, a project's (only when
//! the folder is trusted and its commands approved; a name config.toml has is shadowed),
//! each one's checks, the hash its cache and process are known by, the environment its
//! process gets, and where its Enabled toggle is written.
//!
//! **Enabled.** A user server's toggle writes `enabled` in config.toml. A project server's
//! writes `enabled` in the project's own `.low/settings.local.toml` (this computer's, not
//! committed), never config.toml: an entry there would be a user server of that name with
//! no command, which shadows the project's. `enabled` is not part of the commands the user
//! approves with trust, so the toggle never asks for trust again.

use crate::config::{Config, McpServer};
use low_types::{McpScope, McpTransport};
use sha2::Digest;
use std::path::{Path, PathBuf};

/// Version of the cache format, part of every hash.
pub const CACHE_VERSION: u32 = 1;

/// A server name: `[A-Za-z0-9_-]{1,32}` without `__` (it separates the parts of
/// `mcp__<server>__<tool>`).
pub fn check_name(name: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && name.len() <= 32
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && !name.contains("__");
    if ok {
        Ok(())
    } else {
        Err(format!(
            "`{name}` is not a server name: use up to 32 letters, digits, `-` and `_`, without `__`"
        ))
    }
}

/// One configured server, as a session or Settings uses it.
#[derive(Clone, Debug, PartialEq)]
pub struct Def {
    pub name: String,
    pub scope: McpScope,
    pub server: McpServer,
    /// The folder a stdio server runs in: the session's project folder.
    pub cwd: PathBuf,
}

impl Def {
    pub fn new(name: &str, server: &McpServer, cwd: &Path) -> Def {
        Def {
            name: name.to_string(),
            scope: server.scope,
            server: server.clone(),
            cwd: cwd.to_path_buf(),
        }
    }

    pub fn transport(&self) -> McpTransport {
        if self.server.url.is_some() && self.server.command.is_none() {
            McpTransport::Http
        } else {
            McpTransport::Stdio
        }
    }

    /// The command line (each word quoted as a shell would need) or the URL.
    pub fn target(&self) -> String {
        match (&self.server.command, &self.server.url) {
            (Some(c), _) => std::iter::once(c)
                .chain(&self.server.args)
                .map(|w| shlex::try_quote(w).map_or_else(|_| w.clone(), |q| q.into_owned()))
                .collect::<Vec<_>>()
                .join(" "),
            (None, Some(u)) => u.clone(),
            (None, None) => String::new(),
        }
    }

    /// Why the server cannot be used as configured.
    pub fn check(&self) -> Result<(), String> {
        check_name(&self.name)?;
        let s = &self.server;
        match (&s.command, &s.url) {
            (Some(_), Some(_)) => {
                return Err("set either `command` or `url`, not both".into());
            }
            (None, None) => return Err("set `command` (a program to run) or `url`".into()),
            (Some(c), None) if c.trim().is_empty() => return Err("`command` is empty".into()),
            (None, Some(u)) => {
                let url =
                    reqwest::Url::parse(u).map_err(|e| format!("`url` does not read: {e}"))?;
                match url.scheme() {
                    "https" => {}
                    "http" if is_loopback(&url) => {}
                    "http" => {
                        return Err(
                            "`url` must use https unless the server is on this computer \
                             (localhost)"
                                .into(),
                        );
                    }
                    other => return Err(format!("`url` must be https, not {other}")),
                }
            }
            _ => {}
        }
        if s.timeout_secs == 0 || s.timeout_secs > 600 {
            return Err("`timeout_secs` must be from 1 to 600".into());
        }
        if s.start_timeout_secs == 0 {
            return Err("`start_timeout_secs` must be at least 1".into());
        }
        Ok(())
    }

    /// 16 hex digits of sha256 over what makes the server another one: the cache format,
    /// transport, command, arguments, environment, folder, URL, header names and pinned
    /// protocol. Not the key, `enabled` or the tool filters.
    pub fn hash(&self) -> String {
        let s = &self.server;
        let mut h = sha2::Sha256::new();
        let mut put = |part: &str| {
            h.update(part.as_bytes());
            h.update([0]);
        };
        put(&CACHE_VERSION.to_string());
        put(match self.transport() {
            McpTransport::Stdio => "stdio",
            McpTransport::Http => "http",
        });
        put(s.command.as_deref().unwrap_or(""));
        for a in &s.args {
            put(a);
        }
        put("--env");
        for (k, v) in &s.env {
            put(k);
            put(v);
        }
        put(&match self.transport() {
            McpTransport::Stdio => self.cwd.display().to_string(),
            McpTransport::Http => String::new(),
        });
        put(s.url.as_deref().unwrap_or(""));
        put("--headers");
        for k in s.headers.keys() {
            put(&k.to_ascii_lowercase());
        }
        put(s.protocol.as_deref().unwrap_or(""));
        crate::tools::hex(&h.finalize())[..16].to_string()
    }

    /// What a saved key is bound to: the URL's `scheme://host:port`, or the command line.
    pub fn key_binding(&self) -> String {
        match self.transport() {
            McpTransport::Http => self
                .server
                .url
                .as_deref()
                .and_then(origin)
                .unwrap_or_default(),
            McpTransport::Stdio => self.target(),
        }
    }

    /// The server is configured to take a key.
    pub fn expects_key(&self) -> bool {
        let s = &self.server;
        s.key_var.is_some() || s.key_header.is_some() || s.key_env.is_some()
    }

    /// The name of a header or variable in `headers` or `env` that looks like a secret,
    /// which belongs in a saved key instead.
    pub fn secret_warning(&self) -> Option<String> {
        let s = &self.server;
        let header = s.headers.keys().find(|k| {
            let k = k.to_ascii_lowercase();
            k == "authorization" || k.contains("token") || k.contains("api-key") || k == "cookie"
        });
        let var = s
            .env
            .keys()
            .find(|k| crate::secrets::is_secret_var(k) || k.eq_ignore_ascii_case("authorization"));
        match (header, var) {
            (Some(h), _) => Some(format!(
                "the header `{h}` looks like a secret; save it with Set key instead (`key_header = \"{h}\"`)"
            )),
            (None, Some(v)) => Some(format!(
                "the variable `{v}` looks like a secret; save it with Set key instead (`key_var = \"{v}\"`)"
            )),
            (None, None) => None,
        }
    }
}

/// `scheme://host:port` of a URL, the port written out.
pub fn origin(url: &str) -> Option<String> {
    let u = reqwest::Url::parse(url).ok()?;
    Some(format!(
        "{}://{}:{}",
        u.scheme(),
        u.host_str()?,
        u.port_or_known_default()?
    ))
}

fn is_loopback(url: &reqwest::Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// The servers of a session, from its config (config.toml's, and the project's that
/// apply: [`crate::wiring::session_config`] leaves the others out), by name.
pub fn session_defs(cfg: &Config, cwd: &Path) -> Vec<Def> {
    cfg.mcp
        .servers
        .iter()
        .map(|(name, s)| Def::new(name, s, cwd))
        .collect()
}

/// Why a server Settings lists is not used.
#[derive(Clone, Debug, PartialEq)]
pub enum Gate {
    /// Used by sessions in this folder.
    Usable,
    /// A project server whose name config.toml has.
    Shadowed,
    /// A project server in a folder not trusted, or whose commands changed since.
    NeedsTrust(String),
}

/// The folder a server with no project runs in (Settings with no session, `low mcp`
/// outside a project).
pub fn default_cwd() -> PathBuf {
    std::env::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

/// Every server Settings lists: config.toml's (in `cfg`, the host's config), then, with
/// `project` (its folder and whether it is trusted), the project's, each with whether it
/// is used. A project file that does not read adds nothing.
pub fn settings_defs(
    paths: &crate::config::Paths,
    cfg: &Config,
    project: Option<(&Path, bool)>,
) -> Vec<(Def, Gate)> {
    let cwd = project.map_or_else(default_cwd, |(p, _)| p.to_path_buf());
    let mut out: Vec<(Def, Gate)> = cfg
        .mcp
        .servers
        .iter()
        .filter(|(_, s)| s.scope == McpScope::User)
        .map(|(name, s)| (Def::new(name, s, &cwd), Gate::Usable))
        .collect();
    let Some((dir, trusted)) = project else {
        return out;
    };
    let Ok(layers) = crate::config::project::layers(dir) else {
        return out;
    };
    let mut base = cfg.clone();
    base.mcp.servers.clear();
    let Ok(theirs) = crate::config::project::apply(&base, &layers) else {
        return out;
    };
    let approved = trusted && crate::trust::Trust::load(paths).commands_approved(dir);
    for (name, s) in &theirs.mcp.servers {
        let gate = if cfg.mcp.servers.contains_key(name) {
            Gate::Shadowed
        } else if !trusted {
            Gate::NeedsTrust("Trust this project to use its MCP servers.".into())
        } else if !approved {
            Gate::NeedsTrust("The project's commands changed since you trusted it.".into())
        } else {
            Gate::Usable
        };
        out.push((Def::new(name, s, dir), gate));
    }
    out
}

/// The environment of a stdio server's process: LOW's own without the variables that look
/// like credentials ([`crate::secrets::is_secret_var`]), then the server's `env`, then the
/// key in `key_var`.
pub fn child_env(
    def: &Def,
    key: Option<&str>,
    parent: impl IntoIterator<Item = (String, String)>,
) -> Vec<(String, String)> {
    let mut env: std::collections::BTreeMap<String, String> = parent
        .into_iter()
        .filter(|(k, _)| !crate::secrets::is_secret_var(k))
        .collect();
    for (k, v) in &def.server.env {
        env.insert(k.clone(), v.clone());
    }
    if let (Some(var), Some(key)) = (&def.server.key_var, key) {
        env.insert(var.clone(), key.to_string());
    }
    env.into_iter().collect()
}

/// A saved key and what it was saved for ([`Def::key_binding`]).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SavedKey {
    pub key: String,
    #[serde(rename = "for")]
    pub bound: String,
}

/// The name a server's key is saved under.
pub fn key_name(server: &str) -> String {
    format!("mcp.{server}")
}

/// Write `enabled` of the project server `name` in `dir`'s `.low/settings.local.toml`,
/// keeping the rest of the file as it is. The file and its folder are created when
/// missing; nothing is written unless the result reads as a project file with that value.
pub fn set_project_enabled(dir: &Path, name: &str, on: bool) -> Result<(), String> {
    check_name(name)?;
    let file = crate::config::project::local_file(dir);
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    let new_text = with_enabled(&text, name, on);
    let cannot = || {
        format!(
            "could not set mcp.servers.{name}.enabled in {}; edit the file by hand",
            file.display()
        )
    };
    let layer = crate::config::project::parse_layer(&new_text, &file).map_err(|e| e.to_string())?;
    let got = layer
        .table()
        .get("mcp")
        .and_then(|m| m.get("servers"))
        .and_then(|s| s.get(name))
        .and_then(|s| s.get("enabled"))
        .and_then(toml::Value::as_bool);
    if got != Some(on) {
        return Err(cannot());
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let tmp = file.with_extension("toml.tmp");
    std::fs::write(&tmp, &new_text)
        .and_then(|()| std::fs::rename(&tmp, &file))
        .map_err(|e| format!("{}: {e}", file.display()))
}

/// `text` with `enabled = on` in `[mcp.servers.<name>]`: the line replaced when the table
/// has one, added under the table's header when not, and the table added at the end when
/// the file has none.
fn with_enabled(text: &str, name: &str, on: bool) -> String {
    let header = format!("[mcp.servers.{name}]");
    let line = format!("enabled = {on}");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let is_header = |l: &str| {
        let t = l.split('#').next().unwrap_or("").trim();
        t.starts_with('[')
    };
    if let Some(at) = lines
        .iter()
        .position(|l| l.split('#').next().unwrap_or("").trim() == header)
    {
        let end = lines[at + 1..]
            .iter()
            .position(|l| is_header(l))
            .map_or(lines.len(), |i| at + 1 + i);
        let existing = (at + 1..end).find(|&i| {
            lines[i]
                .split('#')
                .next()
                .unwrap_or("")
                .split('=')
                .next()
                .is_some_and(|k| k.trim() == "enabled")
        });
        match existing {
            Some(i) => lines[i] = line,
            None => lines.insert(at + 1, line),
        }
    } else {
        if lines.last().is_some_and(|l| !l.trim().is_empty()) {
            lines.push(String::new());
        }
        if lines.is_empty() {
            lines.push(
                "# This computer's own settings for this project (not for committing).".into(),
            );
        }
        lines.push(header);
        lines.push(line);
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stdio(command: &str, args: &[&str]) -> McpServer {
        McpServer {
            command: Some(command.into()),
            args: args.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn names_and_servers_are_checked() {
        for ok in ["files", "my-db_2", "a"] {
            assert!(check_name(ok).is_ok(), "{ok}");
        }
        for bad in ["", "a__b", "with space", "dot.ted", &"x".repeat(33)] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
        let cwd = Path::new("/w");
        let both = McpServer {
            url: Some("https://x".into()),
            ..stdio("x", &[])
        };
        assert!(
            Def::new("a", &both, cwd)
                .check()
                .unwrap_err()
                .contains("not both")
        );
        let none = McpServer::default();
        assert!(Def::new("a", &none, cwd).check().is_err());
        for (url, ok) in [
            ("https://mcp.example.com/mcp", true),
            ("http://127.0.0.1:9000/mcp", true),
            ("http://localhost:9000/mcp", true),
            ("http://mcp.example.com/mcp", false),
            ("ftp://x/", false),
        ] {
            let s = McpServer {
                url: Some(url.into()),
                ..Default::default()
            };
            assert_eq!(Def::new("a", &s, cwd).check().is_ok(), ok, "{url}");
        }
    }

    #[test]
    fn the_hash_follows_what_makes_another_server() {
        let cwd = Path::new("/w");
        let a = Def::new("a", &stdio("npx", &["-y", "srv"]), cwd);
        let same = Def::new(
            "a",
            &McpServer {
                enabled: false,
                tools: vec!["read_*".into()],
                ..stdio("npx", &["-y", "srv"])
            },
            cwd,
        );
        assert_eq!(a.hash(), same.hash());
        assert_eq!(a.hash().len(), 16);
        assert_ne!(a.hash(), Def::new("a", &stdio("npx", &["srv"]), cwd).hash());
        assert_ne!(
            a.hash(),
            Def::new("a", &stdio("npx", &["-y", "srv"]), Path::new("/v")).hash()
        );
        assert_eq!(a.target(), "npx -y srv");
        assert_eq!(
            Def::new("a", &stdio("my tool", &["a b"]), cwd).target(),
            "'my tool' 'a b'"
        );
    }

    #[test]
    fn keys_are_bound_to_an_origin_or_a_command() {
        assert_eq!(
            origin("https://mcp.example.com/mcp").as_deref(),
            Some("https://mcp.example.com:443")
        );
        assert_eq!(
            origin("http://127.0.0.1:8080/x").as_deref(),
            Some("http://127.0.0.1:8080")
        );
        let h = McpServer {
            url: Some("https://mcp.example.com/mcp".into()),
            ..Default::default()
        };
        let d = Def::new("t", &h, Path::new("/"));
        assert_eq!(d.key_binding(), "https://mcp.example.com:443");
        assert!(!d.expects_key());
        let s = Def::new("f", &stdio("srv", &["--ro"]), Path::new("/"));
        assert_eq!(s.key_binding(), "srv --ro");
    }

    #[test]
    fn the_child_environment_leaves_out_secrets_and_adds_the_key() {
        let mut s = stdio("srv", &[]);
        s.env.insert("LOG_LEVEL".into(), "warn".into());
        s.key_var = Some("API_TOKEN".into());
        let d = Def::new("f", &s, Path::new("/"));
        let env = child_env(
            &d,
            Some("k-1"),
            [
                ("PATH".to_string(), "/bin".to_string()),
                ("OPENAI_API_KEY".to_string(), "sk-x".to_string()),
                ("GITHUB_TOKEN".to_string(), "gh".to_string()),
            ],
        );
        assert_eq!(
            env,
            [
                ("API_TOKEN".to_string(), "k-1".to_string()),
                ("LOG_LEVEL".to_string(), "warn".to_string()),
                ("PATH".to_string(), "/bin".to_string()),
            ]
        );
        let mut w = stdio("srv", &[]);
        w.env.insert("SERVICE_TOKEN".into(), "x".into());
        assert!(Def::new("f", &w, Path::new("/")).secret_warning().is_some());
        let mut h = McpServer {
            url: Some("https://x".into()),
            ..Default::default()
        };
        h.headers.insert("Authorization".into(), "Bearer x".into());
        assert!(Def::new("f", &h, Path::new("/")).secret_warning().is_some());
        h.headers.clear();
        h.headers.insert("X-Team".into(), "core".into());
        assert!(Def::new("f", &h, Path::new("/")).secret_warning().is_none());
    }

    #[test]
    fn enabled_goes_in_the_projects_local_file_keeping_it() {
        assert_eq!(
            with_enabled("", "db", false),
            "# This computer's own settings for this project (not for committing).\n\
             [mcp.servers.db]\nenabled = false\n"
        );
        let text = "# mine\n[permissions]\nallow = [\"bash(ls)\"]\n\n[mcp.servers.db]\nargs = [\"--rw\"] # local\nenabled = true\n\n[mcp.servers.web]\nurl = \"https://x\"\n";
        let got = with_enabled(text, "db", false);
        assert!(got.contains("[mcp.servers.db]\nargs = [\"--rw\"] # local\nenabled = false\n"));
        assert!(got.starts_with("# mine\n"));
        let got = with_enabled(text, "web", false);
        assert!(got.contains("[mcp.servers.web]\nenabled = false\nurl"));
        let got = with_enabled("[permissions]\nallow = []\n", "new", true);
        assert!(got.ends_with("allow = []\n\n[mcp.servers.new]\nenabled = true\n"));
    }
}
