//! Small edits to `config.toml` that keep the user's comments and layout: new sections are
//! appended as text, and the result must parse before it replaces the file.

use super::{ConfigError, Paths, parse};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Added {
    /// Registered under this id (the requested one, or with a `-2`, `-3`... suffix).
    New(String),
    /// A model with this path was already configured under this id.
    Existing(String),
}

fn quote(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

/// The `[[local.models]]` block for a model file.
pub fn local_model_block(id: &str, path: &Path, source: Option<&str>) -> String {
    let mut b = format!(
        "[[local.models]]\nid = {}\npath = {}\n",
        quote(id),
        quote(&path.to_string_lossy())
    );
    if let Some(s) = source {
        b.push_str(&format!("source = {}\n", quote(s)));
    }
    b
}

fn io_err(path: &Path, source: std::io::Error) -> ConfigError {
    ConfigError::Io {
        path: path.display().to_string(),
        source,
    }
}

/// The real file behind `config.toml`, so a symlink into a dotfiles repo stays a symlink.
fn real_target(file: &Path) -> PathBuf {
    std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf())
}

fn write_atomic(file: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = file.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, text)?;
    if let Ok(meta) = std::fs::metadata(file) {
        let _ = std::fs::set_permissions(&tmp, meta.permissions());
    }
    std::fs::rename(&tmp, file)
}

/// Add a local model to the user config, unless one with the same path exists.
pub fn add_local_model(
    paths: &Paths,
    id: &str,
    model_path: &Path,
    source: Option<&str>,
) -> Result<Added, ConfigError> {
    let file = real_target(&paths.config_file());
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(io_err(&file, e)),
    };
    let cfg = parse(&text, &file)?;
    if let Some(m) = cfg.local.models.iter().find(|m| m.path == model_path) {
        return Ok(Added::Existing(m.id.clone()));
    }
    let mut unique = id.to_string();
    let mut n = 2;
    while cfg.local_model(&unique).is_some() {
        unique = format!("{id}-{n}");
        n += 1;
    }
    let mut new_text = text.clone();
    if new_text.is_empty() {
        new_text.push_str("# LOW configuration. See docs/config.md for every setting.\n");
    } else if !new_text.ends_with('\n') {
        new_text.push('\n');
    }
    new_text.push('\n');
    new_text.push_str(&local_model_block(&unique, model_path, source));
    let check = parse(&new_text, &file)?;
    if check.local_model(&unique).map(|m| m.path.as_path()) != Some(model_path) {
        return Err(ConfigError::Parse {
            path: file.display().to_string(),
            message: "the new [[local.models]] entry did not apply; add it by hand".into(),
        });
    }
    write_atomic(&file, &new_text).map_err(|e| io_err(&file, e))?;
    Ok(Added::New(unique))
}

fn read_or_empty(file: &Path) -> Result<String, ConfigError> {
    match std::fs::read_to_string(file) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(io_err(file, e)),
    }
}

fn is_header(line: &str) -> bool {
    line.trim_start().starts_with('[')
}

/// `[a.b]` -> `a.b`; array-of-tables headers never match a plain table name.
fn header_name(line: &str) -> Option<String> {
    let t = line.trim();
    let t = t.split('#').next().unwrap_or(t).trim();
    if t.starts_with("[[") {
        return None;
    }
    t.strip_prefix('[')?
        .strip_suffix(']')
        .map(|s| s.split('.').map(str::trim).collect::<Vec<_>>().join("."))
}

fn key_of(line: &str) -> Option<&str> {
    let t = line.trim_start();
    if t.starts_with('#') || t.starts_with('[') {
        return None;
    }
    t.split_once('=').map(|(k, _)| k.trim().trim_matches('"'))
}

/// The offset just past the string that opens at `b[i]`. `None` for a string that does
/// not end on its line, and for multi-line strings, which these edits do not follow.
fn skip_string(b: &[u8], i: usize) -> Option<usize> {
    let q = b[i];
    if b.get(i + 1) == Some(&q) && b.get(i + 2) == Some(&q) {
        return None;
    }
    let mut j = i + 1;
    while j < b.len() {
        match b[j] {
            b'\\' if q == b'"' => j += 2,
            b'\n' => return None,
            c if c == q => return Some(j + 1),
            _ => j += 1,
        }
    }
    None
}

/// The trailing ` # comment` of a `key = value` line (with the space before it), so a
/// new value can keep it.
fn trailing_comment(line: &str) -> &str {
    let b = line.as_bytes();
    let Some(mut i) = line.find('=').map(|i| i + 1) else {
        return "";
    };
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' => match skip_string(b, i) {
                Some(end) => i = end,
                None => return "",
            },
            b'#' => return &line[line[..i].trim_end().len()..],
            _ => i += 1,
        }
    }
    ""
}

/// The lines `start..end` of `[table]` (after its header), or of the top level.
fn section(lines: &[String], table: Option<&str>) -> Option<(usize, usize)> {
    match table {
        None => Some((
            0,
            lines
                .iter()
                .position(|l| is_header(l))
                .unwrap_or(lines.len()),
        )),
        Some(t) => lines
            .iter()
            .position(|l| header_name(l).as_deref() == Some(t))
            .map(|h| {
                let end = lines[h + 1..]
                    .iter()
                    .position(|l| is_header(l))
                    .map_or(lines.len(), |p| h + 1 + p);
                (h + 1, end)
            }),
    }
}

/// `text` with `key = value` set at the top level (`table = None`) or in `[table]`. A
/// line that already sets it keeps its indentation and its trailing comment.
fn with_value(text: &str, table: Option<&str>, key: &str, value: &toml::Value) -> String {
    let line = format!("{key} = {value}");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let Some((start, end)) = section(&lines, table) else {
        // A new table at the end of the file.
        let mut out = text.to_string();
        if !out.is_empty() {
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push('\n');
        }
        out.push_str(&format!("[{}]\n{line}\n", table.unwrap_or_default()));
        return out;
    };
    if let Some(i) = (start..end).find(|&i| key_of(&lines[i]) == Some(key)) {
        let old = &lines[i];
        let indent = &old[..old.len() - old.trim_start().len()];
        lines[i] = format!("{indent}{line}{}", trailing_comment(old));
    } else {
        let mut at = end;
        while at > start && lines[at - 1].trim().is_empty() {
            at -= 1;
        }
        let before_header = at < lines.len() && is_header(&lines[at]);
        lines.insert(at, line);
        if before_header {
            lines.insert(at + 1, String::new());
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Set `key = value` at the top level of config.toml (`table = None`) or in `[table]`,
/// keeping everything else as it is. The file must parse afterwards, or nothing changes.
pub fn set_value(
    paths: &Paths,
    table: Option<&str>,
    key: &str,
    value: toml::Value,
) -> Result<(), ConfigError> {
    let file = real_target(&paths.config_file());
    let text = read_or_empty(&file)?;
    let mut new_text = with_value(&text, table, key, &value);
    if text.is_empty() {
        new_text =
            format!("# LOW configuration. See docs/config.md for every setting.\n{new_text}");
    }
    let bad = |message: String| ConfigError::Parse {
        path: file.display().to_string(),
        message,
    };
    let doc: toml::Table = toml::from_str(&new_text).map_err(|e| bad(e.to_string()))?;
    let mut t = &doc;
    for part in table.into_iter().flat_map(|t| t.split('.')) {
        t = t
            .get(part)
            .and_then(toml::Value::as_table)
            .ok_or_else(|| bad(format!("could not set {key}; edit the file by hand")))?;
    }
    if t.get(key) != Some(&value) {
        return Err(bad(format!("could not set {key}; edit the file by hand")));
    }
    parse(&new_text, &file)?;
    write_atomic(&file, &new_text).map_err(|e| io_err(&file, e))
}

/// [`set_value`] with a string.
pub fn set_string(
    paths: &Paths,
    table: Option<&str>,
    key: &str,
    value: &str,
) -> Result<(), ConfigError> {
    set_value(paths, table, key, toml::Value::String(value.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(tag: &str) -> Paths {
        let home = std::env::temp_dir().join(format!("low-edit-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None)
    }

    #[test]
    fn appends_models_and_keeps_comments() {
        let p = paths("append");
        std::fs::create_dir_all(&p.config).unwrap();
        let original = "# my settings\ndefault_model = \"local/a\" # keep me\n\n[local]\ngpu_headroom_mib = 2048\n";
        std::fs::write(p.config_file(), original).unwrap();

        let a = Path::new("/models/a.gguf");
        assert_eq!(
            add_local_model(&p, "a", a, Some("https://huggingface.co/o/r")).unwrap(),
            Added::New("a".into())
        );
        // Same file again: nothing changes.
        assert_eq!(
            add_local_model(&p, "a", a, None).unwrap(),
            Added::Existing("a".into())
        );
        // Same id, different file: a suffix keeps ids unique.
        assert_eq!(
            add_local_model(&p, "a", Path::new("/models/other/a.gguf"), None).unwrap(),
            Added::New("a-2".into())
        );
        let text = std::fs::read_to_string(p.config_file()).unwrap();
        assert!(text.starts_with(original), "{text}");
        let cfg = super::super::load_user(&p).unwrap();
        assert_eq!(cfg.local.gpu_headroom_mib, 2048);
        assert_eq!(cfg.local.models.len(), 2);
        assert_eq!(
            cfg.local_model("a").unwrap().source.as_deref(),
            Some("https://huggingface.co/o/r")
        );
        let _ = std::fs::remove_dir_all(p.config.parent().unwrap());
    }

    #[test]
    fn creates_the_file_and_refuses_to_break_it() {
        let p = paths("create");
        assert!(matches!(
            add_local_model(&p, "m", Path::new("/m.gguf"), None).unwrap(),
            Added::New(_)
        ));
        assert!(
            super::super::load_user(&p)
                .unwrap()
                .local_model("m")
                .is_some()
        );

        // An inline `models = []` cannot take an appended [[local.models]].
        std::fs::write(p.config_file(), "[local]\nmodels = []\n").unwrap();
        assert!(add_local_model(&p, "m", Path::new("/m.gguf"), None).is_err());
        assert_eq!(
            std::fs::read_to_string(p.config_file()).unwrap(),
            "[local]\nmodels = []\n"
        );
        let _ = std::fs::remove_dir_all(p.config.parent().unwrap());
    }

    #[test]
    fn sets_values_in_place() {
        let s = |v: &str| toml::Value::String(v.into());
        // Top level: inserted after leading comments, before the first table.
        let t = "# hello\n\n[local]\ngpu_headroom_mib = 2048\n";
        let out = with_value(t, None, "default_model", &s("local/a"));
        assert_eq!(
            out,
            "# hello\ndefault_model = \"local/a\"\n\n[local]\ngpu_headroom_mib = 2048\n"
        );
        // Replaced, not duplicated.
        let out2 = with_value(&out, None, "default_model", &s("anthropic/x"));
        assert_eq!(out2.matches("default_model").count(), 1);
        assert!(out2.contains("default_model = \"anthropic/x\""));
        // Inside an existing table, and a new table at the end.
        let out3 = with_value(
            &out2,
            Some("local"),
            "server_binary",
            &s("/bin/llama-server"),
        );
        assert!(
            out3.contains(
                "[local]\ngpu_headroom_mib = 2048\nserver_binary = \"/bin/llama-server\"\n"
            )
        );
        let out4 = with_value(
            &out3,
            Some("providers.lab"),
            "type",
            &s("openai-compatible"),
        );
        assert!(
            out4.ends_with("\n[providers.lab]\ntype = \"openai-compatible\"\n"),
            "{out4}"
        );
        // A [[local.models]] entry is not the [local] table.
        let t = "[[local.models]]\nid = \"m\"\npath = \"/m.gguf\"\n";
        let out5 = with_value(t, Some("local"), "port", &toml::Value::Integer(8090));
        assert!(out5.ends_with("\n[local]\nport = 8090\n"), "{out5}");
    }

    #[test]
    fn set_value_writes_and_validates() {
        let p = paths("set");
        set_value(
            &p,
            None,
            "default_model",
            toml::Value::String("local/m".into()),
        )
        .unwrap();
        set_value(
            &p,
            Some("ui"),
            "frontend",
            toml::Value::String("gui".into()),
        )
        .unwrap();
        let cfg = super::super::load_user(&p).unwrap();
        assert_eq!(cfg.default_model.as_deref(), Some("local/m"));
        assert_eq!(cfg.ui.frontend, super::super::Frontend::Gui);
        // A value the schema rejects leaves the file alone.
        let before = std::fs::read_to_string(p.config_file()).unwrap();
        assert!(
            set_value(
                &p,
                Some("ui"),
                "frontend",
                toml::Value::String("hologram".into())
            )
            .is_err()
        );
        assert_eq!(std::fs::read_to_string(p.config_file()).unwrap(), before);
        let _ = std::fs::remove_dir_all(p.config.parent().unwrap());
    }

    #[test]
    fn a_changed_value_keeps_its_comment_and_indent() {
        let s = |v: &str| toml::Value::String(v.into());
        let t = "[app]\n  density = \"comfortable\"   # roomy # really\nwrap_code = true\n";
        assert_eq!(
            with_value(t, Some("app"), "density", &s("compact")),
            "[app]\n  density = \"compact\"   # roomy # really\nwrap_code = true\n"
        );
        // A `#` inside a string is not a comment.
        let t = "[ui]\ntheme = \"#1 theme\" # mine\n";
        assert_eq!(
            with_value(t, Some("ui"), "theme", &s("low-light")),
            "[ui]\ntheme = \"low-light\" # mine\n"
        );
        let t = "[ui]\ntheme = 'it''s # here'\n";
        assert_eq!(
            with_value(t, Some("ui"), "theme", &s("x")),
            "[ui]\ntheme = \"x\"\n"
        );
    }

    #[test]
    fn every_app_and_ui_key_is_set_in_place() {
        use super::super::{
            Config, DefaultView, Density, LowMemory, NotifyConfig, OnStart, SendKey, TextScale,
            ToolSteps,
        };
        let p = paths("app-keys");
        std::fs::create_dir_all(&p.config).unwrap();
        let original = "# my settings\ndefault_model = \"local/a\" # keep me\n\n[app]\n# how it looks\ndensity = \"comfortable\" # the default\n";
        std::fs::write(p.config_file(), original).unwrap();
        let s = |v: &str| toml::Value::String(v.into());
        let b = toml::Value::Boolean;
        let cases = [
            (None, "default_effort", s("high")),
            (Some("ui"), "follow_system", b(true)),
            (Some("ui"), "theme_light", s("paper")),
            (Some("ui"), "theme_dark", s("ink")),
            (Some("app"), "default_view", s("terminal")),
            (Some("app"), "on_start", s("new")),
            (Some("app"), "send_key", s("mod_enter")),
            (Some("app"), "density", s("compact")),
            (Some("app"), "text_scale", toml::Value::Integer(110)),
            (Some("app"), "wide_transcript", b(true)),
            (Some("app"), "tool_steps", s("each")),
            (Some("app"), "wrap_code", b(true)),
            (Some("app"), "reduce_motion", b(true)),
            (Some("app"), "low_memory", s("off")),
            (Some("app.notify"), "finished", b(false)),
            (Some("app.notify"), "needs_user", b(false)),
            (Some("app.notify"), "failed", b(false)),
            (Some("app.notify"), "downloads", b(false)),
            (Some("app.notify"), "background_only", b(false)),
            (Some("app.notify"), "sound", b(true)),
        ];
        // Twice: the second time every key is replaced where it is.
        for _ in 0..2 {
            for (table, key, value) in &cases {
                set_value(&p, *table, key, value.clone()).unwrap();
            }
        }
        let text = std::fs::read_to_string(p.config_file()).unwrap();
        for kept in [
            "# my settings\n",
            "# keep me\n",
            "# how it looks\n",
            "# the default\n",
        ] {
            assert!(text.contains(kept), "{kept}: {text}");
        }
        for (_, key, _) in &cases {
            let set = text.lines().filter(|l| l.starts_with(&format!("{key} = ")));
            assert_eq!(set.count(), 1, "{key}: {text}");
        }
        let cfg = super::super::load_user(&p).unwrap();
        let mut want = Config {
            default_model: Some("local/a".into()),
            default_effort: Some(low_types::ReasoningLevel::High),
            ..Config::default()
        };
        want.ui.follow_system = true;
        want.ui.theme_light = "paper".into();
        want.ui.theme_dark = "ink".into();
        let a = &mut want.app;
        a.default_view = DefaultView::Terminal;
        a.on_start = OnStart::New;
        a.send_key = SendKey::ModEnter;
        a.density = Density::Compact;
        a.text_scale = TextScale::new(110).unwrap();
        a.wide_transcript = true;
        a.tool_steps = ToolSteps::Each;
        a.wrap_code = true;
        a.reduce_motion = true;
        a.low_memory = LowMemory::Off;
        a.notify = NotifyConfig {
            finished: false,
            needs_user: false,
            failed: false,
            downloads: false,
            background_only: false,
            sound: true,
        };
        assert_eq!(cfg, want);

        // Values outside the choices leave the file as it was.
        for (table, key, value) in [
            (Some("app"), "text_scale", toml::Value::Integer(105)),
            (Some("app"), "density", s("dense")),
            (Some("app.notify"), "sound", s("loud")),
            (None, "default_effort", s("extreme")),
        ] {
            assert!(set_value(&p, table, key, value).is_err(), "{key}");
        }
        assert_eq!(std::fs::read_to_string(p.config_file()).unwrap(), text);
        let _ = std::fs::remove_dir_all(p.config.parent().unwrap());
    }
}
