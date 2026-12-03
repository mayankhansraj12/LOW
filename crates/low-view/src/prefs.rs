//! UI preferences LOW keeps in `<state>/ui.toml`, shared by the TUI and the GUI
//! (separate from the user's own `config.toml`, which LOW never rewrites).

use low_types::IntroSetting;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UiPrefs {
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub show_thinking: bool,
    /// The LOW minor version (`0.9`) whose launch animation was last played, for
    /// `intro = "once"` (ui-spec.md 6.14): the terminal and the apps share it, so the mark
    /// assembles once per release wherever it is first seen. Left out until then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intro_seen: Option<String>,
}

/// A LOW version's minor version, which `intro = "once"` plays once for: `0.9.3` and
/// `0.9.0-beta.1` are `0.9`.
pub fn minor_version(version: &str) -> &str {
    let mut dots = version.match_indices('.').map(|(i, _)| i);
    let _major = dots.next();
    match dots.next() {
        Some(second) => &version[..second],
        None => version.split(['-', '+']).next().unwrap_or(version),
    }
}

impl UiPrefs {
    /// Whether the launch animation is due under `setting` for LOW `version`: always,
    /// never, or once per minor version ([`UiPrefs::intro_seen`]). The caller still checks
    /// what rules it out whatever the setting says (ui-spec.md 6.14: `LOW_INTRO=0`, `-p`,
    /// no terminal, `TERM=dumb`, a resumed session unless `always`, reduce motion, the
    /// apps' terminal view, a small window; in the apps low-memory mode and `--self-test`).
    pub fn intro_due(&self, setting: IntroSetting, version: &str) -> bool {
        match setting {
            IntroSetting::Always => true,
            IntroSetting::Never => false,
            IntroSetting::Once => self.intro_seen.as_deref() != Some(minor_version(version)),
        }
    }

    /// Note in `path` that `version`'s launch animation played, leaving the rest as it is:
    /// a file it makes holds only that, so `[ui] show_thinking` in config.toml still
    /// applies (see [`UiPrefs::sets_thinking`]).
    pub fn mark_intro_seen(path: &Path, version: &str) -> std::io::Result<()> {
        let mut table: toml::Table = std::fs::read_to_string(path)
            .ok()
            .and_then(|t| t.parse().ok())
            .unwrap_or_default();
        table.insert(
            "intro_seen".into(),
            toml::Value::String(minor_version(version).to_string()),
        );
        let text = toml::to_string(&table).map_err(std::io::Error::other)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, text)
    }

    /// Whether `path` holds a `show_thinking` of the user's (from showing or hiding the
    /// reasoning); without one, `[ui] show_thinking` in config.toml applies.
    pub fn sets_thinking(path: &Path) -> bool {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| t.parse::<toml::Table>().ok())
            .is_some_and(|t| t.contains_key("show_thinking"))
    }

    /// [`UiPrefs::load`], with `show_thinking` (config.toml's `[ui] show_thinking`) when
    /// the file does not set it.
    pub fn load_or(path: &Path, show_thinking: bool) -> Self {
        let mut prefs = Self::load(path);
        if !Self::sets_thinking(path) {
            prefs.show_thinking = show_thinking;
        }
        prefs
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = toml::to_string(self) {
            let _ = std::fs::write(path, text);
        }
    }

    /// Change the theme (a name already checked) or `show_thinking` in `path`, leaving the
    /// other as it is. A new file starts from what is in effect (`show_thinking_now`, from
    /// config.toml), so choosing a theme does not also hide the reasoning shown.
    pub fn change(
        path: &Path,
        show_thinking_now: bool,
        theme: Option<String>,
        show_thinking: Option<bool>,
    ) -> std::io::Result<()> {
        let mut prefs = UiPrefs::load_or(path, show_thinking_now);
        if let Some(name) = theme {
            prefs.theme = Some(name);
        }
        if let Some(show) = show_thinking {
            prefs.show_thinking = show;
        }
        let text = toml::to_string(&prefs).map_err(std::io::Error::other)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_intro_mark_leaves_config_show_thinking_in_effect_until_the_user_toggles_it() {
        let dir = std::env::temp_dir().join(format!("low-prefs-think-{}", std::process::id()));
        let path = dir.join("ui.toml");
        let _ = std::fs::remove_file(&path);
        // The first launch animation makes the file, with nothing but its own mark.
        UiPrefs::mark_intro_seen(&path, "0.1.0").unwrap();
        assert!(!UiPrefs::sets_thinking(&path));
        assert!(UiPrefs::load_or(&path, true).show_thinking);
        assert!(!UiPrefs::load_or(&path, false).show_thinking);
        // Showing or hiding the reasoning is the user's choice from then on.
        UiPrefs::change(&path, true, None, Some(false)).unwrap();
        assert!(UiPrefs::sets_thinking(&path));
        assert!(!UiPrefs::load_or(&path, true).show_thinking);
        assert_eq!(UiPrefs::load(&path).intro_seen.as_deref(), Some("0.1"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_intro_plays_once_per_minor_version_and_is_remembered_with_the_rest() {
        assert_eq!(minor_version("0.9.3"), "0.9");
        assert_eq!(minor_version("1.0.0-beta.1"), "1.0");
        assert_eq!(minor_version("2"), "2");
        let dir = std::env::temp_dir().join(format!("low-prefs-intro-{}", std::process::id()));
        let path = dir.join("ui.toml");
        let _ = std::fs::remove_file(&path);
        UiPrefs::change(&path, true, Some("low-light".into()), None).unwrap();
        let prefs = UiPrefs::load(&path);
        assert!(prefs.intro_due(IntroSetting::Once, "0.9.3"));
        assert!(prefs.intro_due(IntroSetting::Always, "0.9.3"));
        assert!(!prefs.intro_due(IntroSetting::Never, "0.9.3"));
        UiPrefs::mark_intro_seen(&path, "0.9.3").unwrap();
        let prefs = UiPrefs::load(&path);
        assert_eq!(prefs.theme.as_deref(), Some("low-light"));
        assert!(prefs.show_thinking);
        assert!(!prefs.intro_due(IntroSetting::Once, "0.9.4"));
        assert!(prefs.intro_due(IntroSetting::Once, "0.10.0"));
        // Choosing a theme keeps it.
        UiPrefs::change(&path, true, Some("mono".into()), None).unwrap();
        assert_eq!(UiPrefs::load(&path).intro_seen.as_deref(), Some("0.9"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
