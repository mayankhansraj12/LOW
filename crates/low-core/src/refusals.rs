//! Refused optional request fields, kept across processes (L-02): by provider instance,
//! model and field in `<state>/refusals.toml`, with LOW's version, so an update asks once
//! more. The providers read it through [`low_providers::Refusals`].
//!
//! ```toml
//! version = "0.9.0"
//!
//! [refused.chatgpt]
//! "gpt-6-luna" = ["prompt_cache_options"]
//! "*" = ["content-encoding"]
//!
//! [refused.anthropic]
//! "claude-fable-5" = ["messages.output_config"]
//! ```
//!
//! The model `*` holds what a route refuses for every model (a compressed body). A file
//! written by another LOW version, or one that does not parse, counts as empty and is
//! replaced at the next refusal. Each refusal replaces the file whole (written beside it,
//! then renamed), so a reader never sees half of one.

use crate::config::Paths;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The LOW version a file must carry to be read.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The file's contents.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Store {
    #[serde(default)]
    version: String,
    /// Provider id → model → refused fields.
    #[serde(default)]
    refused: BTreeMap<String, BTreeMap<String, BTreeSet<String>>>,
}

/// The refusals store over `<state>/refusals.toml`.
#[derive(Clone, Debug)]
pub struct FileRefusals {
    path: PathBuf,
}

impl FileRefusals {
    pub fn new(paths: &Paths) -> Self {
        Self::at(paths.state.join("refusals.toml"))
    }

    /// A store over `path`.
    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    /// The file it keeps.
    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    /// What the file holds for this version of LOW; empty when it is missing, does not
    /// parse or was written by another version.
    /// The models `provider` refused `field` for (not the route-wide `*`), sorted.
    pub fn models_refusing(&self, provider: &str, field: &str) -> Vec<String> {
        self.read()
            .refused
            .get(provider)
            .map(|models| {
                models
                    .iter()
                    .filter(|(m, f)| m.as_str() != "*" && f.contains(field))
                    .map(|(m, _)| m.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn read(&self) -> Store {
        read(&self.path)
            .filter(|s| s.version == VERSION)
            .unwrap_or_else(|| Store {
                version: VERSION.to_string(),
                refused: BTreeMap::new(),
            })
    }

    fn write(&self, store: &Store) -> std::io::Result<()> {
        let text = toml::to_string(store).map_err(std::io::Error::other)?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self
            .path
            .with_extension(format!("toml.{}.tmp", std::process::id()));
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &self.path)
    }
}

fn read(path: &Path) -> Option<Store> {
    let text = std::fs::read_to_string(path).ok()?;
    toml::from_str(&text).ok()
}

impl low_providers::Refusals for FileRefusals {
    fn load(&self, provider: &str, model: &str) -> Vec<String> {
        self.read()
            .refused
            .get(provider)
            .and_then(|m| m.get(model))
            .map(|f| f.iter().cloned().collect())
            .unwrap_or_default()
    }

    fn remember(&self, provider: &str, model: &str, field: &str) {
        let mut store = self.read();
        let fresh = store
            .refused
            .entry(provider.to_string())
            .or_default()
            .entry(model.to_string())
            .or_default()
            .insert(field.to_string());
        if fresh && let Err(e) = self.write(&store) {
            // Only costs one refused request in a later process.
            tracing::warn!(path = %self.path.display(), "cannot keep a refused field: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_providers::Refusals;
    use low_providers::anthropic::{Anthropic, FIELD_MESSAGE_EFFORT, FIELD_UPDATES};
    use low_providers::http::Secret;
    use std::sync::Arc;

    fn paths(tag: &str) -> Paths {
        let root = std::env::temp_dir().join(format!("low-refusals-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        Paths {
            config: root.join("config"),
            data: root.join("data"),
            state: root.join("state"),
            cache: root.join("cache"),
        }
    }

    #[test]
    fn a_refusal_is_kept_by_provider_model_and_field() {
        let p = paths("kept");
        let a = FileRefusals::new(&p);
        assert!(a.load("chatgpt", "gpt-6-luna").is_empty());
        a.remember("chatgpt", "gpt-6-luna", "prompt_cache_options");
        a.remember("chatgpt", "gpt-6-luna", "prompt_cache_options");
        a.remember("chatgpt", "*", "content-encoding");
        a.remember("work", "gpt-6-luna", "include");
        // Another store over the same file, as a later process has.
        let b = FileRefusals::new(&p);
        assert_eq!(b.load("chatgpt", "gpt-6-luna"), ["prompt_cache_options"]);
        assert_eq!(b.load("chatgpt", "*"), ["content-encoding"]);
        assert_eq!(b.load("work", "gpt-6-luna"), ["include"]);
        assert!(b.load("chatgpt", "gpt-6.2-sol").is_empty());
        let text = std::fs::read_to_string(b.path()).unwrap();
        assert!(text.contains(&format!("version = \"{VERSION}\"")), "{text}");
    }

    #[test]
    fn the_models_that_refused_a_field_are_listed() {
        let p = paths("models");
        let s = FileRefusals::new(&p);
        assert!(s.models_refusing("chatgpt", "web_search").is_empty());
        s.remember("chatgpt", "gpt-6-luna", "web_search");
        s.remember("chatgpt", "gpt-6.2-sol", "include");
        s.remember("chatgpt", "*", "web_search");
        s.remember("work", "gpt-6.2-sol", "web_search");
        assert_eq!(s.models_refusing("chatgpt", "web_search"), ["gpt-6-luna"]);
        assert_eq!(s.models_refusing("work", "web_search"), ["gpt-6.2-sol"]);
    }

    #[test]
    fn another_version_s_file_asks_once_more() {
        let p = paths("version");
        std::fs::create_dir_all(&p.state).unwrap();
        let file = p.state.join("refusals.toml");
        std::fs::write(
            &file,
            "version = \"0.0.1\"\n[refused.chatgpt]\n\"gpt-6-luna\" = [\"include\"]\n",
        )
        .unwrap();
        let s = FileRefusals::new(&p);
        assert!(s.load("chatgpt", "gpt-6-luna").is_empty());
        s.remember("chatgpt", "gpt-6-luna", "reasoning.summary");
        assert_eq!(s.load("chatgpt", "gpt-6-luna"), ["reasoning.summary"]);
    }

    #[test]
    fn a_file_that_does_not_parse_starts_over() {
        let p = paths("broken");
        std::fs::create_dir_all(&p.state).unwrap();
        std::fs::write(p.state.join("refusals.toml"), "[refused\n").unwrap();
        let s = FileRefusals::new(&p);
        assert!(s.load("chatgpt", "m").is_empty());
        s.remember("chatgpt", "m", "include");
        assert_eq!(s.load("chatgpt", "m"), ["include"]);
    }

    #[test]
    fn a_new_provider_over_the_same_file_honours_a_refusal() {
        let p = paths("provider");
        let first = FileRefusals::new(&p);
        first.remember("anthropic", "claude-fable-5", FIELD_MESSAGE_EFFORT);
        let provider = Anthropic::new("anthropic", Secret::new("k"), None, false)
            .with_refusals(Arc::new(FileRefusals::new(&p)));
        let o = provider.options("claude-fable-5");
        assert!(!o.message_effort && o.updates);
        // Another model, and another provider id, keep every feature.
        assert!(provider.options("claude-opus-5-5").message_effort);
        let other = Anthropic::new("work", Secret::new("k"), None, false)
            .with_refusals(Arc::new(FileRefusals::new(&p)));
        assert!(other.options("claude-fable-5").message_effort);
        first.remember("anthropic", "claude-opus-5-5", FIELD_UPDATES);
        let later = Anthropic::new("anthropic", Secret::new("k"), None, false)
            .with_refusals(Arc::new(FileRefusals::new(&p)));
        assert!(!later.options("claude-opus-5-5").updates);
    }
}
