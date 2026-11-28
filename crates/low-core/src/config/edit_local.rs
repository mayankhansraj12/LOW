//! Edits of `[[local.models]]` entries in config.toml, in place, keeping comments and
//! layout: the speeds `low local bench` measured.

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
    for (key, value) in [("read_tps", read_tps), ("gen_tps", gen_tps)] {
        let line = format!("{key} = {}", number(value));
        match (s..e).find(|&i| key_of(&lines[i]) == Some(key)) {
            Some(i) => {
                let old = &lines[i];
                let indent: String = old.chars().take_while(|c| c.is_whitespace()).collect();
                let comment = old
                    .split_once('#')
                    .map(|(_, c)| format!(" #{c}"))
                    .unwrap_or_default();
                lines[i] = format!("{indent}{line}{comment}");
            }
            None => {
                // After the entry's last setting, before blank lines and comments that
                // belong to what follows.
                let at = (s..e)
                    .rev()
                    .find(|&i| !bare(&lines[i]).is_empty())
                    .map_or(s + 1, |i| i + 1);
                lines.insert(at, line);
                e += 1;
            }
        }
    }
    let mut out = lines.join("\n");
    if text.ends_with('\n') || text.is_empty() {
        out.push('\n');
    }
    Some(out)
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
