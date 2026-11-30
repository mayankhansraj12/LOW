//! The built-in list of suggested local models (`catalog.toml`).

use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct CatalogModel {
    pub id: String,
    /// Hugging Face repo, `owner/name`.
    pub repo: String,
    pub name: String,
    pub about: String,
    pub license: String,
    /// Smallest quantised file, in GB (10^9 bytes).
    pub smallest_gb: f64,
    /// Filter tags from the file (`coding`); see [`CatalogModel::tags`] for all of them.
    #[serde(default)]
    pub tags: Vec<String>,
    /// The context LOW suggests starting with, in tokens.
    #[serde(default)]
    pub ctx: Option<u32>,
    /// A `vision` model's image projector: the file LOW picks for the smallest model file,
    /// and its size in GB.
    #[serde(default)]
    pub mmproj: Option<String>,
    #[serde(default)]
    pub mmproj_gb: Option<f64>,
}

/// A model whose smallest file is at most this many GB is `small`.
pub const SMALL_GB: f64 = 4.0;

impl CatalogModel {
    /// The Discover page's filter tags: the file's, and `small` for a small model.
    pub fn tags(&self) -> Vec<String> {
        let mut t = Vec::new();
        if self.smallest_gb <= SMALL_GB {
            t.push("small".to_string());
        }
        t.extend(self.tags.iter().filter(|x| *x != "small").cloned());
        t
    }

    /// A quick guess before reading the model header: the smallest file plus room for a
    /// modest context fits in `budget_mib`.
    pub fn likely_fits(&self, budget_mib: u64) -> bool {
        let need_mib = self.smallest_gb * 1e9 / (1024.0 * 1024.0) + 1536.0;
        need_mib <= budget_mib as f64
    }
}

#[derive(Deserialize)]
struct File {
    model: Vec<CatalogModel>,
}

/// Suggested models, smallest first.
pub fn models() -> &'static [CatalogModel] {
    static MODELS: OnceLock<Vec<CatalogModel>> = OnceLock::new();
    MODELS.get_or_init(|| {
        let mut m = toml::from_str::<File>(include_str!("catalog.toml"))
            .expect("catalog.toml is valid")
            .model;
        m.sort_by(|a, b| a.smallest_gb.total_cmp(&b.smallest_gb));
        m
    })
}

pub fn find(id: &str) -> Option<&'static CatalogModel> {
    models().iter().find(|m| m.id.eq_ignore_ascii_case(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_parses_with_unique_ids_and_valid_repos() {
        let m = models();
        assert!(m.len() >= 10);
        let mut ids: Vec<&str> = m.iter().map(|x| x.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), m.len(), "duplicate ids");
        for x in m {
            assert!(low_local::hf::validate_repo(&x.repo).is_ok(), "{}", x.repo);
            assert!(!x.id.contains('/'), "{}", x.id);
        }
        assert!(m.windows(2).all(|w| w[0].smallest_gb <= w[1].smallest_gb));
        assert_eq!(
            find("Bonsai-2.5-27B").unwrap().repo,
            "prism-ml/Ternary-Bonsai-2.5-27B-GGUF"
        );
        assert!(find("bonsai-2.5-27b").unwrap().likely_fits(12_123));
        // Tags and a suggested context on every entry; `small` from the size alone.
        for x in m {
            assert!(x.ctx.is_some_and(|c| c >= 8192), "{}", x.id);
            for t in x.tags() {
                assert!(["small", "coding", "vision"].contains(&t.as_str()), "{t}");
            }
        }
        // A vision model names its projector.
        for x in m.iter().filter(|x| x.tags.iter().any(|t| t == "vision")) {
            assert!(
                x.mmproj.as_deref().is_some_and(|p| p.contains("mmproj")),
                "{}",
                x.id
            );
            assert!(x.mmproj_gb.is_some_and(|g| g > 0.0), "{}", x.id);
        }
        assert_eq!(find("granite-4.2-3b").unwrap().tags(), ["small"]);
        assert_eq!(find("bonsai-2.5-27b").unwrap().tags(), ["coding"]);
        assert!(!find("gpt-oss-120b").unwrap().likely_fits(12_123));
    }
}
