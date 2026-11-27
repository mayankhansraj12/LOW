//! A project's own settings: `.low/settings.toml` in its folder, for rules that travel
//! with the repository. They apply only to a trusted project (`Project::trusted`, set from
//! the app's Projects settings): a folder from anywhere could otherwise allow itself
//! anything.

use super::{ConfigError, edit};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// `.low/settings.toml` in the project folder `dir`.
pub fn settings_file(dir: &Path) -> PathBuf {
    dir.join(".low").join("settings.toml")
}

/// What `.low/settings.toml` holds. Keys LOW does not read there are ignored.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectSettings {
    pub permissions: ProjectRules,
}

/// Rules as in config.toml's `[permissions]`, added to the user's own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectRules {
    pub allow: Vec<String>,
    pub ask: Vec<String>,
    pub deny: Vec<String>,
}

/// The start of a settings file LOW creates.
const NEW_FILE: &str = "# Settings for this project, kept with it. LOW reads them once you trust the\n\
                        # project. See docs/config.md.\n";

pub fn parse(text: &str, path: &Path) -> Result<ProjectSettings, ConfigError> {
    toml::from_str(text).map_err(|e| ConfigError::Parse {
        path: path.display().to_string(),
        message: e.to_string(),
    })
}

/// The settings of the project in `dir`; none when it has no settings file.
pub fn load(dir: &Path) -> Result<ProjectSettings, ConfigError> {
    let file = settings_file(dir);
    match std::fs::read_to_string(&file) {
        Ok(text) => parse(&text, &file),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(ProjectSettings::default()),
        Err(e) => Err(ConfigError::Io {
            path: file.display().to_string(),
            source: e,
        }),
    }
}

/// Add an allow rule to the project's settings ("always allow, for this project"),
/// keeping the file's comments; the file and its folder are created when missing.
/// `Ok(false)` when the rule was there already.
pub fn allow(dir: &Path, rule: &str) -> Result<bool, ConfigError> {
    let file = settings_file(dir);
    edit::add_to_list(&file, "permissions", "allow", rule, NEW_FILE, |text| {
        parse(text, &file).map(drop)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("low-project-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn rules_load_and_a_missing_file_has_none() {
        let d = dir("load");
        assert_eq!(load(&d).unwrap(), ProjectSettings::default());
        std::fs::create_dir_all(d.join(".low")).unwrap();
        std::fs::write(
            settings_file(&d),
            "[permissions]\nallow = [\"bash(cargo test*)\"]\ndeny = [\"bash(git push*)\"]\n\n[ui]\ntheme = \"ignored here\"\n",
        )
        .unwrap();
        let s = load(&d).unwrap();
        assert_eq!(s.permissions.allow, ["bash(cargo test*)"]);
        assert_eq!(s.permissions.deny, ["bash(git push*)"]);
        assert!(s.permissions.ask.is_empty());
        std::fs::write(settings_file(&d), "[permissions]\nallow = \"bash\"\n").unwrap();
        let e = load(&d).unwrap_err().to_string();
        assert!(e.contains("settings.toml"), "{e}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn allowing_creates_the_file_then_adds_to_it_keeping_comments() {
        let d = dir("allow");
        assert!(allow(&d, "edit(src/**)").unwrap());
        let text = std::fs::read_to_string(settings_file(&d)).unwrap();
        assert!(text.starts_with(NEW_FILE), "{text}");
        assert_eq!(load(&d).unwrap().permissions.allow, ["edit(src/**)"]);

        let mine = "# Our rules.\n[permissions]\nallow = [\n  \"bash(cargo test*)\", # always fine\n]\ndeny = [\"bash(git push*)\"] # never\n";
        std::fs::write(settings_file(&d), mine).unwrap();
        assert!(allow(&d, "edit(src/**)").unwrap());
        assert!(!allow(&d, "edit(src/**)").unwrap(), "only once");
        assert_eq!(
            std::fs::read_to_string(settings_file(&d)).unwrap(),
            "# Our rules.\n[permissions]\nallow = [\n  \"bash(cargo test*)\", # always fine\n  \"edit(src/**)\",\n]\ndeny = [\"bash(git push*)\"] # never\n"
        );

        // A file that does not parse is left alone.
        std::fs::write(settings_file(&d), "[permissions\n").unwrap();
        assert!(allow(&d, "edit(*)").is_err());
        assert_eq!(
            std::fs::read_to_string(settings_file(&d)).unwrap(),
            "[permissions\n"
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
