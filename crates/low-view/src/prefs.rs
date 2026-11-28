//! UI preferences LOW keeps in `<state>/ui.toml`, shared by the TUI and the GUI
//! (separate from the user's own `config.toml`, which LOW never rewrites).

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UiPrefs {
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub show_thinking: bool,
}

impl UiPrefs {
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
        let mut prefs = if path.exists() {
            UiPrefs::load(path)
        } else {
            UiPrefs {
                theme: None,
                show_thinking: show_thinking_now,
            }
        };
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
