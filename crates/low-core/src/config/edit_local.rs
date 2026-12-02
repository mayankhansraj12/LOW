//! Edits of `[[local.models]]` entries in config.toml, in place, keeping comments and
//! layout: the speeds `low local bench` measured, and one entry's own settings (`ctx`,
//! `kv`), which the not-enough-memory remedies change.

use super::{ConfigError, Paths};
use std::path::{Path, PathBuf};

/// Set `read_tps` and `gen_tps` (tokens a second, kept to one decimal) of the
/// `[[local.models]]` entry whose `id` is `model`. Only those two lines change (or are
/// added at the end of the entry); the result must parse before it replaces the file.
pub fn set_speeds(
    paths: &Paths,
    model: &str,
    read_tps: f32,
    gen_tps: f32,
) -> Result<(), ConfigError> {
    let file = real_target(&paths.config_file());
    let shown = file.display().to_string();
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(source) => {
            return Err(ConfigError::Io {
                path: shown,
                source,
            });
        }
    };
    let new = with_speeds(&text, model, read_tps, gen_tps).ok_or_else(|| ConfigError::Parse {
        path: shown.clone(),
        message: format!("no [[local.models]] entry has id = \"{model}\""),
    })?;
    let cfg = super::parse(&new, &file)?;
    let written = cfg
        .local
        .models
        .iter()
        .find(|m| m.id == model)
        .is_some_and(|m| m.read_tps.is_some() && m.gen_tps.is_some());
    if !written {
        return Err(ConfigError::Parse {
            path: shown,
            message: format!("the speeds of {model} could not be written"),
        });
    }
    write_atomic(&file, &new).map_err(|source| ConfigError::Io {
        path: file.display().to_string(),
        source,
    })
}

/// Set one key of the `[[local.models]]` entry whose `id` is `model` to `value` (a TOML
/// value, written as TOML writes it), or take the key out (`None`) so it has its default
/// again. Only that line changes (or is added at the end of the entry, or goes); the
/// result must parse, with the value in place, before it replaces the file.
pub fn set_model_field(
    paths: &Paths,
    model: &str,
    key: &str,
    value: Option<&toml::Value>,
) -> Result<(), ConfigError> {
    let file = real_target(&paths.config_file());
    let shown = file.display().to_string();
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(source) => {
            return Err(ConfigError::Io {
                path: shown,
                source,
            });
        }
    };
    let line = value.map(|v| format!("{key} = {v}"));
    let new = with_fields(&text, model, &[(key, line)]).ok_or_else(|| ConfigError::Parse {
        path: shown.clone(),
        message: format!("no [[local.models]] entry has id = \"{model}\""),
    })?;
    super::parse(&new, &file)?;
    // The entry as the file has it now, to see the value landed in it.
    let table: toml::Table = toml::from_str(&new).map_err(|e| ConfigError::Parse {
        path: shown.clone(),
        message: e.to_string(),
    })?;
    let written = table
        .get("local")
        .and_then(|l| l.get("models"))
        .and_then(toml::Value::as_array)
        .and_then(|ms| {
            ms.iter()
                .find(|m| m.get("id").and_then(toml::Value::as_str) == Some(model))
        })
        .map(|m| m.get(key));
    if written != Some(value) {
        return Err(ConfigError::Parse {
            path: shown,
            message: format!("the {key} of {model} could not be written"),
        });
    }
    write_atomic(&file, &new).map_err(|source| ConfigError::Io {
        path: file.display().to_string(),
        source,
    })
}

/// The real file behind `config.toml`, so a symlink into a dotfiles repo stays a symlink.
fn real_target(file: &Path) -> PathBuf {
    low_types::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf())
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

/// A line without its comment, trimmed. Good enough for headers and numeric values.
fn bare(line: &str) -> &str {
    line.split('#').next().unwrap_or(line).trim()
}

fn is_header(line: &str) -> bool {
    line.trim_start().starts_with('[')
}

fn key_of(line: &str) -> Option<&str> {
    let t = line.trim_start();
    if t.starts_with('#') || t.starts_with('[') {
        return None;
    }
    t.split_once('=').map(|(k, _)| k.trim().trim_matches('"'))
}

/// The `id` a line sets, when it is the `id = "…"` line of an entry.
fn id_of(line: &str) -> Option<String> {
    if key_of(line)? != "id" {
        return None;
    }
    let table: toml::Table = toml::from_str(line.trim()).ok()?;
    table.get("id")?.as_str().map(str::to_string)
}

fn number(v: f32) -> String {
    format!("{:.1}", (v * 10.0).round() / 10.0)
}

/// `text` with the speeds set in the entry of `model`; `None` when there is none.
fn with_speeds(text: &str, model: &str, read_tps: f32, gen_tps: f32) -> Option<String> {
    let line = |key: &str, v: f32| Some(format!("{key} = {}", number(v)));
    with_fields(
        text,
        model,
        &[
            ("read_tps", line("read_tps", read_tps)),
            ("gen_tps", line("gen_tps", gen_tps)),
        ],
    )
}

/// `text` with each `(key, line)` applied to the entry of `model`: the key's line becomes
/// `line` (its indent and comment kept), or `line` is added after the entry's last
/// setting, or with `None` the key's line goes. `None` when there is no such entry.
fn with_fields(text: &str, model: &str, fields: &[(&str, Option<String>)]) -> Option<String> {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    // Each `[[local.models]]` block: from its header to the next header.
    let mut start = None;
    let mut found = None;
    for (i, l) in lines.iter().enumerate() {
        if is_header(l) {
            if let Some(s) = start.take()
                && found.is_none()
                && block_is(&lines[s..i], model)
            {
                found = Some((s, i));
            }
            if bare(l) == "[[local.models]]" {
                start = Some(i);
            }
        }
    }
    if let Some(s) = start
        && found.is_none()
        && block_is(&lines[s..], model)
    {
        found = Some((s, lines.len()));
    }
    let (s, mut e) = found?;
    for (key, line) in fields {
        let at = (s..e).find(|&i| key_of(&lines[i]) == Some(*key));
        match (at, line) {
            (Some(i), Some(line)) => {
                let old = &lines[i];
                let indent: String = old.chars().take_while(|c| c.is_whitespace()).collect();
                let comment = comment_of(old)
                    .map(|c| format!(" #{c}"))
                    .unwrap_or_default();
                lines[i] = format!("{indent}{line}{comment}");
            }
            (Some(i), None) => {
                lines.remove(i);
                e -= 1;
            }
            (None, Some(line)) => {
                // After the entry's last setting, before blank lines and comments that
                // belong to what follows.
                let at = (s..e)
                    .rev()
                    .find(|&i| !bare(&lines[i]).is_empty())
                    .map_or(s + 1, |i| i + 1);
                lines.insert(at, line.clone());
                e += 1;
            }
            (None, None) => {}
        }
    }
    let mut out = lines.join("\n");
    if text.ends_with('\n') || text.is_empty() {
        out.push('\n');
    }
    Some(out)
}

/// A line's comment, after a `#` that is not inside a quoted string.
fn comment_of(line: &str) -> Option<&str> {
    let mut quote = None;
    for (i, c) in line.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '#') => return Some(&line[i + 1..]),
            _ => {}
        }
    }
    None
}

fn block_is(block: &[String], model: &str) -> bool {
    block.iter().any(|l| id_of(l).as_deref() == Some(model))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "\
# My models
default_model = \"local/granite\"

[[local.models]]
id = \"granite\"   # the small one
path = \"/models/granite.gguf\"
read_tps = 100.0 # guessed

# A bigger one, for long jobs.
[[local.models]]
id = \"qwen\"
path = \"/models/qwen.gguf\"

[local]
port = 8080
";

    #[test]
    fn speeds_replace_old_ones_and_keep_comments() {
        let out = with_speeds(TEXT, "granite", 412.46, 38.21).unwrap();
        assert!(
            out.contains("read_tps = 412.5 # guessed\ngen_tps = 38.2\n"),
            "{out}"
        );
        assert!(out.contains("id = \"granite\"   # the small one"));
        assert_eq!(out.lines().count(), TEXT.lines().count() + 1);
        let cfg = crate::config::parse(&out, Path::new("config.toml")).unwrap();
        let m = cfg.local_model("granite").unwrap();
        assert_eq!((m.read_tps, m.gen_tps), (Some(412.5), Some(38.2)));
        assert_eq!(cfg.local.port, Some(8080));
    }

    #[test]
    fn speeds_go_at_the_end_of_the_entry() {
        let out = with_speeds(TEXT, "qwen", 95.0, 9.5).unwrap();
        assert!(
            out.contains("path = \"/models/qwen.gguf\"\nread_tps = 95.0\ngen_tps = 9.5\n\n[local]"),
            "{out}"
        );
        // The other entry and the comment before this one stay.
        assert!(out.contains("read_tps = 100.0 # guessed\n\n# A bigger one"));
        assert!(with_speeds(TEXT, "missing", 1.0, 1.0).is_none());
    }

    #[test]
    fn an_entry_s_own_settings_are_set_and_taken_out_in_place() {
        let text = TEXT.replace(
            "path = \"/models/granite.gguf\"\n",
            "path = \"/models/granite.gguf\"\nctx = \"auto\"  # let LOW choose\n",
        );
        let ctx = toml::Value::Integer(32_768);
        let out = with_fields(&text, "granite", &[("ctx", Some(format!("ctx = {ctx}")))]).unwrap();
        assert!(out.contains("ctx = 32768 # let LOW choose\n"), "{out}");
        let kv = toml::Value::String("q8_0".into());
        let out = with_fields(&out, "qwen", &[("kv", Some(format!("kv = {kv}")))]).unwrap();
        assert!(
            out.contains("path = \"/models/qwen.gguf\"\nkv = \"q8_0\"\n\n[local]"),
            "{out}"
        );
        let cfg = crate::config::parse(&out, Path::new("config.toml")).unwrap();
        assert_eq!(
            cfg.local_model("granite").unwrap().ctx.fixed(),
            Some(32_768)
        );
        assert_eq!(cfg.local_model("qwen").unwrap().kv.as_deref(), Some("q8_0"));
        // Taken out, the line goes and the rest stays.
        let back = with_fields(&out, "granite", &[("ctx", None)]).unwrap();
        assert_eq!(back.lines().count(), out.lines().count() - 1);
        assert!(back.contains("id = \"granite\"   # the small one"));
        assert!(with_fields(&back, "granite", &[("ctx", None)]).is_some());
        assert!(with_fields(&back, "missing", &[("ctx", None)]).is_none());
    }

    #[test]
    fn set_model_field_writes_the_file_and_checks_it() {
        let home = std::env::temp_dir().join(format!("low-edit-field-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        std::fs::create_dir_all(paths.config_file().parent().unwrap()).unwrap();
        std::fs::write(paths.config_file(), TEXT).unwrap();
        let ctx = toml::Value::Integer(32_768);
        set_model_field(&paths, "qwen", "ctx", Some(&ctx)).unwrap();
        let cfg = crate::config::load_user(&paths).unwrap();
        assert_eq!(cfg.local_model("qwen").unwrap().ctx.fixed(), Some(32_768));
        assert!(
            std::fs::read_to_string(paths.config_file())
                .unwrap()
                .starts_with("# My models\n")
        );
        set_model_field(&paths, "qwen", "ctx", None).unwrap();
        let cfg = crate::config::load_user(&paths).unwrap();
        assert_eq!(cfg.local_model("qwen").unwrap().ctx.fixed(), None);
        assert!(set_model_field(&paths, "missing", "ctx", Some(&ctx)).is_err());
        // A value of the wrong type is refused, and the file stays as it was.
        let before = std::fs::read_to_string(paths.config_file()).unwrap();
        let bad = toml::Value::Boolean(true);
        assert!(set_model_field(&paths, "qwen", "kv", Some(&bad)).is_err());
        assert_eq!(
            std::fs::read_to_string(paths.config_file()).unwrap(),
            before
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn set_speeds_writes_the_file() {
        let home = std::env::temp_dir().join(format!("low-edit-local-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        std::fs::create_dir_all(paths.config_file().parent().unwrap()).unwrap();
        std::fs::write(paths.config_file(), TEXT).unwrap();
        set_speeds(&paths, "qwen", 120.0, 11.0).unwrap();
        let cfg = crate::config::load_user(&paths).unwrap();
        let m = cfg.local_model("qwen").unwrap();
        assert_eq!((m.read_tps, m.gen_tps), (Some(120.0), Some(11.0)));
        assert!(set_speeds(&paths, "missing", 1.0, 1.0).is_err());
        let _ = std::fs::remove_dir_all(&home);
    }
}
