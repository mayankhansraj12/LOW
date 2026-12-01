//! "Add a model from Hugging Face" (ui-spec.md 6.5): the address a person pastes or types,
//! read the way the host reads a pull spec (`low_local::hf::parse_spec`), and what the
//! dialog says about it while it is typed, looked up, found, or not found.
//!
//! The terminal, the egui app and the Mac app each draw the dialog; its words are
//! [`crate::words`]' shared ones (`tests/fixtures/ui/words.json`), and
//! `tests/fixtures/ui/hf-address.json` lists the addresses and the failures, so the Mac's
//! own reader says the same.

use super::models::{FileList, LOOKUP, ModelsState};
use crate::words;

/// A Hugging Face model address, read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HfAddress {
    /// `owner/name`.
    pub repo: String,
    /// A file of the repository the address names (a `/blob/…` or `/resolve/…` link), or a
    /// quantisation after a `:` (`owner/name:Q4_K_M`).
    pub file: Option<String>,
    /// What the host is asked to look up: the repository, or a file under it.
    pub spec: String,
}

impl HfAddress {
    /// "Qwen/Qwen3-VL-4B-Instruct-GGUF", with " · file.gguf" when it names a file.
    pub fn shown(&self) -> String {
        match &self.file {
            Some(f) => format!("{} · {f}", self.repo),
            None => self.repo.clone(),
        }
    }
}

/// The hosts that serve Hugging Face's model pages.
const HOSTS: [&str; 3] = ["huggingface.co", "www.huggingface.co", "hf.co"];

/// The first parts of huggingface.co paths that are not models.
const NOT_MODELS: [&str; 9] = [
    "datasets",
    "spaces",
    "docs",
    "blog",
    "papers",
    "collections",
    "organizations",
    "settings",
    "models",
];

/// A part of a repository id: letters, digits, `-`, `_` and `.`, not starting with a dot.
fn part(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 96
        && !p.starts_with('.')
        && !p.contains("..")
        && p.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

/// Read a Hugging Face model address: a huggingface.co (or hf.co) link to a model's page,
/// to its files (`/tree/<rev>`), or to one file (`/blob/<rev>/<file>`, `/resolve/…`); or
/// `owner/name`, `owner/name:QUANT`. `None` for anything else: words, another site, a
/// dataset or a Space.
pub fn parse(text: &str) -> Option<HfAddress> {
    let t = text.trim();
    if t.is_empty() || t.chars().any(char::is_whitespace) {
        return None;
    }
    let t = t.split(['?', '#']).next().unwrap_or(t);
    let (rest, scheme) = match t
        .strip_prefix("https://")
        .or_else(|| t.strip_prefix("http://"))
    {
        Some(r) => (r, true),
        None => (t, false),
    };
    let (path, linked) = match HOSTS
        .iter()
        .find_map(|h| rest.strip_prefix(h).and_then(|r| r.strip_prefix('/')))
    {
        Some(p) => (p, true),
        None if scheme => return None,
        None => (rest, false),
    };
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() < 2 || (linked && NOT_MODELS.contains(&parts[0])) {
        return None;
    }
    let (name, quant) = match parts[1].split_once(':') {
        Some((n, q)) if !q.is_empty() && parts.len() == 2 => (n, Some(q)),
        Some(_) => return None,
        None => (parts[1], None),
    };
    if !part(parts[0]) || !part(name) {
        return None;
    }
    let repo = format!("{}/{name}", parts[0]);
    if let Some(q) = quant {
        return Some(HfAddress {
            spec: format!("{repo}:{q}"),
            file: Some(q.to_string()),
            repo,
        });
    }
    let plain = |repo: String| HfAddress {
        spec: repo.clone(),
        file: None,
        repo,
    };
    match parts.get(2..).unwrap_or_default() {
        [] => Some(plain(repo)),
        [kind @ ("tree" | "blob" | "resolve"), rev, file @ ..] => {
            let file = file.join("/");
            if file.is_empty() {
                // The files of a branch: the model, at that branch when it is not main.
                return Some(if *rev == "main" || *kind != "tree" {
                    plain(repo)
                } else {
                    HfAddress {
                        spec: format!("{repo}/tree/{rev}"),
                        file: None,
                        repo,
                    }
                });
            }
            Some(HfAddress {
                spec: format!("{repo}/blob/{rev}/{file}"),
                file: Some(file.rsplit('/').next().unwrap_or(&file).to_string()),
                repo,
            })
        }
        // Any other page of a model (its discussions, its commits) is the model.
        _ if linked => Some(plain(repo)),
        _ => None,
    }
}

/// Where the dialog is, for what it says under the field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HfCheck {
    /// Nothing typed yet.
    Empty,
    /// What is typed is not an address.
    NotAddress,
    /// An address, not looked up yet.
    Ready(HfAddress),
    /// The host reads its file list.
    Looking(HfAddress),
    /// The lookup failed: the dialog's words for why ([`failure`]).
    Failed(HfAddress, String),
    /// Its files are listed: how many.
    Found(HfAddress, usize),
}

/// How [`HfCheck::line`] is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HfTone {
    Muted,
    Good,
    Busy,
    Problem,
}

impl HfCheck {
    /// The line under the field: "✓ owner/name", "That isn't a Hugging Face model
    /// address", "Looking up…", why it failed, "✓ owner/name · 5 GGUF files"; empty when
    /// nothing is typed.
    pub fn line(&self) -> String {
        match self {
            HfCheck::Empty => String::new(),
            HfCheck::NotAddress => words::HF_NOT_ADDRESS.into(),
            HfCheck::Ready(a) => format!("✓ {}", a.shown()),
            HfCheck::Looking(_) => words::HF_LOOKING.into(),
            HfCheck::Failed(_, why) => why.clone(),
            HfCheck::Found(a, n) => format!("✓ {} · {}", a.shown(), files_words(*n)),
        }
    }

    pub fn tone(&self) -> HfTone {
        match self {
            HfCheck::Empty | HfCheck::NotAddress => HfTone::Muted,
            HfCheck::Ready(_) | HfCheck::Found(..) => HfTone::Good,
            HfCheck::Looking(_) => HfTone::Busy,
            HfCheck::Failed(..) => HfTone::Problem,
        }
    }

    /// The address, when what is typed is one.
    pub fn address(&self) -> Option<&HfAddress> {
        match self {
            HfCheck::Empty | HfCheck::NotAddress => None,
            HfCheck::Ready(a)
            | HfCheck::Looking(a)
            | HfCheck::Failed(a, _)
            | HfCheck::Found(a, _) => Some(a),
        }
    }

    /// Enter can look it up: an address not being looked up already.
    pub fn can_look_up(&self) -> bool {
        matches!(
            self,
            HfCheck::Ready(_) | HfCheck::Failed(..) | HfCheck::Found(..)
        )
    }
}

/// "1 GGUF file", "5 GGUF files".
pub fn files_words(n: usize) -> String {
    match n {
        1 => words::HF_FILES_ONE.into(),
        n => words::fill(words::HF_FILES, &[("n", &n.to_string())]),
    }
}

/// The dialog's words for a lookup that failed, from the host's: no GGUF files, no such
/// model (or a private one), no such file, Hugging Face out of reach; else the host's own
/// words as a sentence.
pub fn failure(repo: &str, error: &str) -> String {
    let e = error.to_lowercase();
    let fill = |w: &str| words::fill(w, &[("repo", repo)]);
    if e.contains("no gguf") {
        fill(words::HF_NO_GGUF)
    } else if e.contains("no model repo") || e.contains("cannot open") || e.contains("not a valid")
    {
        fill(words::HF_NO_REPO)
    } else if e.contains("nothing in") && e.contains("matches") {
        fill(words::HF_NO_FILE)
    } else if e.contains("cannot reach")
        || e.contains("returned http")
        || e.contains("unexpected reply")
        || e.contains("timed out")
        || e.contains("connect")
    {
        words::HF_UNREACHABLE.into()
    } else {
        let mut c = error.trim().chars();
        let mut s: String = match c.next() {
            Some(f) => f.to_uppercase().chain(c).collect(),
            None => return words::HF_UNREACHABLE.into(),
        };
        if !s.ends_with('.') {
            s.push('.');
        }
        s
    }
}

impl ModelsState {
    /// Where "Add a model from Hugging Face" is with `text` in its field: the address
    /// read, and the lookup of it ([`ModelsAction::LookUp`](super::ModelsAction::LookUp)).
    pub fn hf_check(&self, text: &str) -> HfCheck {
        if text.trim().is_empty() {
            return HfCheck::Empty;
        }
        let Some(a) = parse(text) else {
            return HfCheck::NotAddress;
        };
        if self.lookup != a.spec {
            return HfCheck::Ready(a);
        }
        match self.files.get(LOOKUP) {
            Some(FileList::Reading) => HfCheck::Looking(a),
            Some(FileList::Failed(e)) => {
                let why = failure(&a.repo, e);
                HfCheck::Failed(a, why)
            }
            Some(FileList::Ready(f)) => {
                let n = f.files.len();
                HfCheck::Found(a, n)
            }
            None => HfCheck::Ready(a),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn spec(text: &str) -> Option<(String, Option<String>, String)> {
        parse(text).map(|a| (a.repo, a.file, a.spec))
    }

    #[test]
    fn links_files_and_names_read_as_addresses() {
        let q = "Qwen/Qwen3-VL-4B-Instruct-GGUF";
        let whole = |file: Option<&str>, spec: &str| {
            Some((q.to_string(), file.map(str::to_string), spec.to_string()))
        };
        for text in [
            q,
            "  Qwen/Qwen3-VL-4B-Instruct-GGUF  ",
            "https://huggingface.co/Qwen/Qwen3-VL-4B-Instruct-GGUF",
            "https://huggingface.co/Qwen/Qwen3-VL-4B-Instruct-GGUF/",
            "http://www.huggingface.co/Qwen/Qwen3-VL-4B-Instruct-GGUF",
            "huggingface.co/Qwen/Qwen3-VL-4B-Instruct-GGUF",
            "hf.co/Qwen/Qwen3-VL-4B-Instruct-GGUF",
            "https://huggingface.co/Qwen/Qwen3-VL-4B-Instruct-GGUF?library=llama-cpp",
            "https://huggingface.co/Qwen/Qwen3-VL-4B-Instruct-GGUF#use",
            "https://huggingface.co/Qwen/Qwen3-VL-4B-Instruct-GGUF/tree/main",
            "https://huggingface.co/Qwen/Qwen3-VL-4B-Instruct-GGUF/discussions/3",
        ] {
            assert_eq!(spec(text), whole(None, q), "{text}");
        }
        let file = "Qwen3VL-4B-Instruct-Q4_K_M.gguf";
        assert_eq!(
            spec(&format!("https://huggingface.co/{q}/blob/main/{file}")),
            whole(Some(file), &format!("{q}/blob/main/{file}"))
        );
        assert_eq!(
            spec(&format!(
                "https://huggingface.co/{q}/resolve/main/{file}?download=true"
            )),
            whole(Some(file), &format!("{q}/blob/main/{file}"))
        );
        assert_eq!(
            spec(&format!("{q}/tree/v2")),
            whole(None, &format!("{q}/tree/v2"))
        );
        assert_eq!(
            spec(&format!("{q}:Q4_K_M")),
            whole(Some("Q4_K_M"), &format!("{q}:Q4_K_M"))
        );
        for no in [
            "",
            "   ",
            "qwen",
            "qwen 4b",
            "Qwen/Qwen3 VL",
            "https://example.com/Qwen/Qwen3",
            "https://huggingface.co/Qwen",
            "https://huggingface.co/datasets/a/b",
            "https://huggingface.co/spaces/a/b",
            "https://huggingface.co/models?search=qwen",
            "a/b/c",
            ".a/b",
            "a/b:",
        ] {
            assert_eq!(spec(no), None, "{no:?}");
        }
    }

    #[test]
    fn the_check_follows_the_text_and_the_lookup() {
        let mut s = ModelsState::default();
        assert_eq!(s.hf_check(" "), HfCheck::Empty);
        assert_eq!(s.hf_check("").line(), "");
        let not = s.hf_check("qwen 4b");
        assert_eq!(not.line(), "That isn't a Hugging Face model address");
        assert_eq!(not.tone(), HfTone::Muted);
        let url = "https://huggingface.co/Qwen/Qwen3-VL-4B-Instruct-GGUF";
        let ready = s.hf_check(url);
        assert_eq!(ready.line(), "✓ Qwen/Qwen3-VL-4B-Instruct-GGUF");
        assert!(ready.can_look_up());
        s.lookup = "Qwen/Qwen3-VL-4B-Instruct-GGUF".into();
        s.files.insert(LOOKUP.into(), FileList::Reading);
        let looking = s.hf_check(url);
        assert_eq!(looking.line(), "Looking up…");
        assert_eq!(looking.tone(), HfTone::Busy);
        assert!(!looking.can_look_up());
        s.files.insert(
            LOOKUP.into(),
            FileList::Failed(
                "Qwen/Qwen3-VL-4B-Instruct-GGUF has no GGUF model files; LOW runs GGUF models"
                    .into(),
            ),
        );
        assert_eq!(
            s.hf_check(url).line(),
            "Qwen/Qwen3-VL-4B-Instruct-GGUF has no GGUF files, so LOW can't run it. Look for \
             a version whose name ends in -GGUF."
        );
        assert_eq!(s.hf_check(url).tone(), HfTone::Problem);
        // Another address is not the one looked up.
        assert!(matches!(s.hf_check("a/b"), HfCheck::Ready(_)));
        s.files.insert(
            LOOKUP.into(),
            FileList::Ready(low_types::overview::RepoFiles {
                repo: "Qwen/Qwen3-VL-4B-Instruct-GGUF".into(),
                files: Vec::new(),
                recommended: None,
                target_ctx: None,
            }),
        );
        assert_eq!(
            s.hf_check(url).line(),
            "✓ Qwen/Qwen3-VL-4B-Instruct-GGUF · 0 GGUF files"
        );
        assert_eq!(files_words(1), "1 GGUF file");
    }

    fn ui_fixture(name: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/ui")
            .join(name)
    }

    /// `tests/fixtures/ui/hf-address.json`: the addresses and the failures, as this module
    /// reads them (LOW_BLESS=1 writes it), for the Mac's reader to say the same.
    #[test]
    fn the_fixture_is_this_reader_s() {
        let q = "Qwen/Qwen3-VL-4B-Instruct-GGUF";
        let file = "Qwen3VL-4B-Instruct-Q4_K_M.gguf";
        let texts = [
            q.to_string(),
            format!("https://huggingface.co/{q}"),
            format!("https://huggingface.co/{q}/"),
            format!("hf.co/{q}"),
            format!("https://huggingface.co/{q}?library=llama-cpp"),
            format!("https://huggingface.co/{q}/tree/main"),
            format!("https://huggingface.co/{q}/tree/v2"),
            format!("https://huggingface.co/{q}/blob/main/{file}"),
            format!("https://huggingface.co/{q}/resolve/main/{file}?download=true"),
            format!("https://huggingface.co/{q}/discussions/3"),
            format!("{q}:Q4_K_M"),
            "qwen 4b".into(),
            "qwen".into(),
            "a/b/c".into(),
            "https://example.com/a/b".into(),
            "https://huggingface.co/datasets/a/b".into(),
            "https://huggingface.co/spaces/a/b".into(),
        ];
        let addresses: Vec<Value> = texts
            .iter()
            .map(|t| match parse(t) {
                Some(a) => json!({"text": t, "repo": a.repo, "file": a.file, "spec": a.spec,
                                  "line": format!("✓ {}", a.shown())}),
                None => json!({"text": t, "repo": null, "file": null, "spec": null,
                               "line": words::HF_NOT_ADDRESS}),
            })
            .collect();
        let errors = [
            format!(
                "{q} has no GGUF model files; LOW runs GGUF models (look for a repo ending in -GGUF)"
            ),
            format!("no model repo `{q}` with revision `main`"),
            format!("cannot open `{q}`: check the name; private or gated models need HF_TOKEN"),
            format!("nothing in {q} matches `Q9`; it has a.gguf"),
            "cannot reach https://huggingface.co: error sending request".into(),
            "https://huggingface.co returned HTTP 503".into(),
            "the disk is full".into(),
        ];
        let failures: Vec<Value> = errors
            .iter()
            .map(|e| json!({"repo": q, "error": e, "words": failure(q, e)}))
            .collect();
        let doc = json!({
            "about": "Hugging Face addresses as low_view::app::hf reads them, and its words for \
                      a lookup that failed. Written by low_view's hf fixture test (LOW_BLESS=1).",
            "addresses": addresses,
            "failures": failures,
        });
        let mut text = serde_json::to_string_pretty(&doc).unwrap();
        text.push('\n');
        let path = ui_fixture("hf-address.json");
        if std::env::var_os("LOW_BLESS").is_some() {
            std::fs::write(&path, &text).unwrap();
        }
        assert_eq!(
            std::fs::read_to_string(&path).unwrap_or_default(),
            text,
            "LOW_BLESS=1 writes {}",
            path.display()
        );
    }
}
