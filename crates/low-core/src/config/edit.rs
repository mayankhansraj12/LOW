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
}
