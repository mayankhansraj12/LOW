//! Getting local models: what a Hugging Face repo offers, how each file would run on this
//! machine and which one to take ([`plan`]), then the download that puts it in
//! config.toml ([`download`], [`register`]).
//!
//! Shared by `low local pull`, `low setup` and the app's pull jobs. Nothing here prints
//! or reads stdin: progress goes to a callback.

use crate::catalog;
use crate::config::edit::{self, Added};
use crate::config::{Config, ConfigError, Paths};
use crate::local;
use anyhow::bail;
use low_local::fit::{self, FitPlan, Verdict};
use low_local::hf::{self, Candidate, Hub, Progress, RepoFile};
use low_local::shape::{KvType, ModelShape, TemplateInfo};
use serde::Serialize;
use std::path::{Component, Path, PathBuf};

mod overview;
pub use overview::{
    Devices, OverviewError, PlanError, cached_fit, cached_shape, memory, overview, plan_for,
    repo_files, shape,
};

/// GPU memory to plan with, and a description such as `12123 MiB free on Apple M5`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Machine {
    pub free_mib: u64,
    pub about: String,
}

impl Machine {
    /// Probe this machine (asking llama-server for its devices when one is installed).
    pub async fn probe(cfg: &Config) -> Self {
        let (free_mib, about) = local::machine_budget(cfg).await;
        Self { free_mib, about }
    }
}

/// `bonsai-2.5-27b` or `bonsai-2.5-27b:Q2_0` (catalog ids) as Hugging Face specs; anything
/// with a `/` is passed through.
pub fn expand_catalog(input: &str) -> anyhow::Result<String> {
    if input.contains('/') {
        return Ok(input.to_string());
    }
    let (id, sel) = match input.split_once(':') {
        Some((id, sel)) => (id, Some(sel)),
        None => (input, None),
    };
    match catalog::find(id) {
        Some(m) => Ok(match sel {
            Some(sel) => format!("{}:{sel}", m.repo),
            None => m.repo.clone(),
        }),
        None => bail!(
            "`{input}` is neither a catalog model (see `low local catalog`) nor a Hugging Face \
             repo (owner/name)"
        ),
    }
}

/// A repo listed at a fixed commit, with the model files to choose from.
#[derive(Clone, Debug)]
pub struct Listed {
    pub repo: String,
    /// Every file comes from this commit, so all parts match.
    pub commit: String,
    /// Smallest first; only those matching a `:QUANT` or file in the spec.
    pub candidates: Vec<Candidate>,
    /// Every file of the repo at `commit`, where a vision model's projector is found.
    pub listing: Vec<RepoFile>,
}

impl Listed {
    /// The image projector to download with `c`, when the repo has one (plan-attachments
    /// 6.4).
    pub fn projector(&self, c: &Candidate) -> Option<RepoFile> {
        hf::projector_for(&self.listing, c)
    }
}

/// List the model files of a catalog id, `owner/name`, `owner/name:QUANT`, `owner/name:FILE`
/// or huggingface.co link. `rev` (a branch, tag or commit) wins over one in a link.
pub async fn find(hub: &Hub, input: &str, rev: Option<&str>) -> anyhow::Result<Listed> {
    let spec = hf::parse_spec(&expand_catalog(input)?)?;
    let rev = rev
        .map(str::to_string)
        .or(spec.rev.clone())
        .unwrap_or_else(|| "main".into());
    let listing = hub.list(&spec.repo, &rev).await?;
    let commit = listing.commit.clone().unwrap_or_else(|| rev.clone());
    let all = hf::candidates(&listing.files);
    if all.is_empty() {
        bail!(
            "{} has no GGUF model files; LOW runs GGUF models (look for a repo ending in -GGUF)",
            spec.repo
        );
    }
    let candidates = match spec.select.as_deref() {
        Some(sel) => {
            let m: Vec<Candidate> = hf::select(&all, sel).into_iter().cloned().collect();
            if m.is_empty() {
                let names: Vec<&str> = all.iter().map(|c| c.first().name()).collect();
                bail!(
                    "nothing in {} matches `{sel}`; it has {}",
                    spec.repo,
                    names.join(", ")
                );
            }
            m
        }
        None => all,
    };
    Ok(Listed {
        repo: spec.repo,
        commit,
        candidates,
        listing: listing.files,
    })
}

/// How the files of one repo would run here.
#[derive(Clone, Debug, Serialize)]
pub struct Assessment {
    pub shape: ModelShape,
    pub machine: Machine,
    /// One plan per candidate, in order.
    pub plans: Vec<FitPlan>,
    /// The context LOW aims for by default with this model.
    pub target_ctx: u32,
    /// Smallest context worth recommending (an agent's tools and prompt alone take ~8K).
    pub min_ctx: u32,
}

/// Read one remote GGUF header (a few MB) and plan every candidate against `machine`
/// (probed when `None`).
pub async fn judge(
    cfg: &Config,
    hub: &Hub,
    listed: &Listed,
    machine: Option<Machine>,
) -> anyhow::Result<Assessment> {
    let cands = &listed.candidates;
    // Every quantisation of a model shares its architecture, so the header of the smallest
    // single-file model (a few MB, read with a ranged request) speaks for all of them.
    let probe = cands
        .iter()
        .find(|c| c.files.len() == 1)
        .unwrap_or(&cands[0]);
    let header = hub.header(&listed.repo, &listed.commit, probe.first());
    let (meta, machine) = match machine {
        Some(m) => (header.await, m),
        None => tokio::join!(header, Machine::probe(cfg)),
    };
    let shape = ModelShape::from_meta(&meta?);
    let prefs = local::base_prefs(cfg);
    let ratio = shape.gpu_weights_bytes as f64 / shape.file_size.max(1) as f64;
    let plans = cands
        .iter()
        .map(|c| {
            let mut s = shape.clone();
            s.file_size = c.size();
            s.gpu_weights_bytes = (c.size() as f64 * ratio) as u64;
            let projector = listed.projector(c).map_or(0, |f| f.size);
            fit::plan_with(&s, machine.free_mib, &prefs, projector)
        })
        .collect();
    let target_ctx = fit::default_target(&shape, None);
    Ok(Assessment {
        shape,
        machine,
        plans,
        target_ctx,
        min_ctx: 32_768.min(target_ctx),
    })
}

/// The largest file that runs comfortably with a useful context, then with little margin,
/// then at any context. Passed over when an alternative exists: unquantised files, and
/// files with MTP layers (extra weights for speculative decoding, which LOW does not set
/// up yet).
pub fn recommend(cands: &[Candidate], a: &Assessment) -> Option<usize> {
    let mtp = |c: &Candidate| c.first().name().to_ascii_lowercase().contains("mtp");
    let unq = |c: &Candidate| hf::is_unquantized(c.first().name());
    let any_plain = cands.iter().any(|c| !mtp(c));
    let any_quant = cands.iter().any(|c| !unq(c));
    let pool: Vec<usize> = (0..cands.len())
        .filter(|&i| !(any_plain && mtp(&cands[i])) && !(any_quant && unq(&cands[i])))
        .collect();
    // Bigger weights are not worth a shorter context or a 4-bit KV cache: an agent
    // re-reads its whole context every turn. When memory is tight, take the most margin.
    let comfortable = |p: &FitPlan| p.verdict == Verdict::Fits;
    type Tier<'a> = (&'a dyn Fn(&FitPlan) -> bool, bool);
    let tiers: [Tier; 5] = [
        (
            &|p| comfortable(p) && p.n_ctx >= a.target_ctx && p.ctk != KvType::Q4_0,
            true,
        ),
        (&|p| comfortable(p) && p.n_ctx >= a.min_ctx, true),
        (
            &|p| p.verdict == Verdict::Tight && p.n_ctx >= a.min_ctx,
            false,
        ),
        (&|p| comfortable(p), true),
        (&|p| p.verdict == Verdict::Tight, false),
    ];
    tiers.iter().find_map(|(ok, largest)| {
        let hits = pool.iter().copied().filter(|&i| ok(&a.plans[i]));
        if *largest {
            hits.max_by_key(|&i| cands[i].size())
        } else {
            hits.min_by_key(|&i| cands[i].size())
        }
    })
}

/// One file (or split set) to download.
#[derive(Clone, Debug, Serialize)]
pub struct PullChoice {
    /// `file.gguf`, or `first-part.gguf (3 parts)`.
    pub label: String,
    /// Bytes to download: the model's files and its projector.
    pub size: u64,
    /// Repo paths of its files.
    pub files: Vec<String>,
    /// A vision model's image projector, downloaded with it.
    #[serde(skip)]
    pub projector: Option<RepoFile>,
    /// How it would run here; `None` when the fit could not be judged.
    pub fit: Option<FitPlan>,
    #[serde(skip)]
    pub candidate: Candidate,
}

/// What a repo offers, how each file would run here, and the one LOW recommends.
#[derive(Clone, Debug, Serialize)]
pub struct PullPlan {
    pub repo: String,
    pub commit: String,
    pub choices: Vec<PullChoice>,
    /// `None` when the model header could not be read (sizes only).
    pub assessment: Option<Assessment>,
    /// Why the fit could not be judged.
    pub assess_error: Option<String>,
    /// An index into `choices`.
    pub recommended: Option<usize>,
}

/// Judge a listed repo. Never fails: without a readable header the plan has sizes only.
pub async fn assess(cfg: &Config, hub: &Hub, listed: Listed, machine: Option<Machine>) -> PullPlan {
    let judged = judge(cfg, hub, &listed, machine).await;
    let (assessment, assess_error) = match judged {
        Ok(a) => (Some(a), None),
        Err(e) => (None, Some(format!("{e:#}"))),
    };
    let recommended = assessment
        .as_ref()
        .and_then(|a| recommend(&listed.candidates, a));
    let choices = listed
        .candidates
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let projector = listed.projector(c);
            PullChoice {
                label: c.label(),
                size: c.size() + projector.as_ref().map_or(0, |f| f.size),
                files: c.files.iter().map(|f| f.path.clone()).collect(),
                projector,
                fit: assessment.as_ref().map(|a| a.plans[i].clone()),
                candidate: c.clone(),
            }
        })
        .collect();
    PullPlan {
        repo: listed.repo,
        commit: listed.commit,
        choices,
        assessment,
        assess_error,
        recommended,
    }
}

/// [`find`] and [`assess`] in one go.
pub async fn plan(
    cfg: &Config,
    hub: &Hub,
    input: &str,
    rev: Option<&str>,
    machine: Option<Machine>,
) -> anyhow::Result<PullPlan> {
    let listed = find(hub, input, rev).await?;
    Ok(assess(cfg, hub, listed, machine).await)
}

impl PullPlan {
    /// The choice to download: the one named by `file` (its label, a file path or name, or
    /// a quantisation tag such as `Q4_K_M`), otherwise the only one or the recommended one.
    pub fn choose(&self, file: Option<&str>) -> anyhow::Result<usize> {
        let Some(sel) = file.map(str::trim).filter(|s| !s.is_empty()) else {
            if self.choices.len() == 1 {
                return Ok(0);
            }
            return match self.recommended {
                Some(r) => Ok(r),
                None => bail!("none of these files is likely to run on this machine"),
            };
        };
        if let Some(i) = self.choices.iter().position(|c| {
            c.label == sel
                || c.candidate
                    .files
                    .iter()
                    .any(|f| f.path.eq_ignore_ascii_case(sel) || f.name().eq_ignore_ascii_case(sel))
        }) {
            return Ok(i);
        }
        let cands: Vec<Candidate> = self.choices.iter().map(|c| c.candidate.clone()).collect();
        let hits = hf::select(&cands, sel);
        match hits.as_slice() {
            [one] => Ok(self
                .choices
                .iter()
                .position(|x| &x.candidate == *one)
                .expect("selected from the choices")),
            [] => {
                let names: Vec<&str> = self.choices.iter().map(|c| c.label.as_str()).collect();
                bail!(
                    "nothing in {} matches `{sel}`; it has {}",
                    self.repo,
                    names.join(", ")
                )
            }
            many => {
                let names: Vec<String> = many.iter().map(|c| c.label()).collect();
                bail!("`{sel}` matches {}; name one", names.join(", "))
            }
        }
    }
}

/// `64K` for 65536.
pub fn ctx_k(n: u32) -> String {
    if n >= 1024 {
        format!("{}K", n / 1024)
    } else {
        n.to_string()
    }
}

/// `fits · 64K context · q8_0 KV`, `tight · 32K context`, `too big (needs ~9000 MiB)`.
pub fn fit_label(p: &FitPlan) -> String {
    let kv = if p.ctk == KvType::F16 {
        String::new()
    } else {
        format!(" · {} KV", p.ctk.as_str())
    };
    match p.verdict {
        Verdict::Fits => format!("fits · {} context{kv}", ctx_k(p.n_ctx)),
        Verdict::Tight => format!("tight · {} context{kv}", ctx_k(p.n_ctx)),
        Verdict::NoFit => format!("too big (needs ~{:.0} MiB)", p.est.gpu_mib),
    }
}

/// `tool calls · reasoning_effort (low, high) · enable_thinking`, or why tools may not work.
pub fn template_summary(t: &TemplateInfo) -> String {
    if !t.present {
        return "none (tool calls unlikely to work)".into();
    }
    let mut feats = Vec::new();
    if t.tools {
        feats.push("tool calls".to_string());
    }
    if t.reasoning_effort {
        feats.push(format!("reasoning_effort ({})", t.effort_levels.join(", ")));
    }
    if t.enable_thinking {
        feats.push("enable_thinking".into());
    }
    if feats.is_empty() {
        "plain (no tool calls)".into()
    } else {
        feats.join(" · ")
    }
}

/// `x-00001-of-00003.gguf` registers as `x`.
pub fn model_id_for(c: &Candidate) -> String {
    let name = c.first().name();
    let base = match hf::split_part(name) {
        Some((prefix, _, n)) if n > 1 => format!("{prefix}.gguf"),
        _ => name.to_string(),
    };
    local::id_from_path(Path::new(&base))
}

/// Where a repo's files go: `<data>/models/<owner>/<name>/`.
pub fn model_dir(paths: &Paths, repo: &str) -> PathBuf {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    paths.models_dir().join(owner).join(name)
}

/// `root/rel` when `rel` is a plain relative path (no `..`, no hidden parts).
fn safe_join(root: &Path, rel: &str) -> Option<PathBuf> {
    let p = Path::new(rel);
    let clean = !rel.is_empty()
        && p.components().all(|c| match c {
            Component::Normal(s) => !s.to_string_lossy().starts_with('.'),
            _ => false,
        });
    clean.then(|| root.join(p))
}

/// Where the files of a choice will be saved, its projector last (their `.part` files sit
/// beside them).
pub fn destinations(paths: &Paths, plan: &PullPlan, choice: usize) -> Vec<PathBuf> {
    let root = model_dir(paths, &plan.repo);
    let c = &plan.choices[choice];
    c.files
        .iter()
        .chain(c.projector.as_ref().map(|f| &f.path))
        .filter_map(|f| safe_join(&root, f))
        .collect()
}

/// `path.part` and `path.part.id`, the downloader's work in progress for `path`.
pub fn partial_files(path: &Path) -> [PathBuf; 2] {
    let with = |suffix: &str| {
        let mut s = path.as_os_str().to_owned();
        s.push(suffix);
        PathBuf::from(s)
    };
    [with(".part"), with(".part.id")]
}

/// Bytes of `path` on disk: the whole file, or what its `.part` holds so far.
pub fn bytes_on_disk(path: &Path) -> u64 {
    std::fs::metadata(path)
        .or_else(|_| std::fs::metadata(&partial_files(path)[0]))
        .map(|m| m.len())
        .unwrap_or(0)
}

/// Download progress.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PullProgress {
    /// Starting file `index` (from 0) of `parts`: the model's files, then its projector.
    File {
        index: usize,
        parts: usize,
        name: String,
        size: u64,
    },
    /// Hashing the part downloaded earlier before resuming it.
    Checking { bytes: u64 },
    /// Bytes of the current file.
    Bytes { done: u64, total: u64 },
    /// The current file is in place; `reused` when it was complete already.
    Saved {
        name: String,
        path: PathBuf,
        reused: bool,
    },
}

/// A downloaded model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pulled {
    pub repo: String,
    /// The model file (the first part of a split model).
    pub path: PathBuf,
    pub files: Vec<PathBuf>,
    /// A vision model's image projector, saved beside it.
    pub mmproj: Option<PathBuf>,
    /// Bytes of the model's files and its projector.
    pub size: u64,
    /// Bytes fetched by this call.
    pub fetched: u64,
    /// The file's Hugging Face page at the commit it came from.
    pub source: String,
    /// The id it registers under unless another is asked for.
    pub suggested_id: String,
}

/// Download every file of `plan.choices[choice]`, and its projector when it has one,
/// resuming `.part` files left by an earlier attempt and checking each against its SHA-256.
/// Dropping the future (to cancel) keeps what was fetched, so the next call resumes.
pub async fn download(
    paths: &Paths,
    hub: &Hub,
    plan: &PullPlan,
    choice: usize,
    progress: &mut (dyn FnMut(PullProgress) + Send),
) -> anyhow::Result<Pulled> {
    let Some(c) = plan.choices.get(choice) else {
        bail!("there is no file #{} in {}", choice + 1, plan.repo);
    };
    let cand = &c.candidate;
    let root = model_dir(paths, &plan.repo);
    let all: Vec<&RepoFile> = cand.files.iter().chain(&c.projector).collect();
    let parts = all.len();
    let mut files = Vec::with_capacity(parts);
    let mut fetched = 0;
    for (index, f) in all.into_iter().enumerate() {
        progress(PullProgress::File {
            index,
            parts,
            name: f.name().to_string(),
            size: f.size,
        });
        let got = hub
            .download(&plan.repo, &plan.commit, f, &root, &mut |p| {
                progress(match p {
                    Progress::Checking { bytes } => PullProgress::Checking { bytes },
                    Progress::Bytes { done, total } => PullProgress::Bytes { done, total },
                })
            })
            .await?;
        fetched += got.fetched;
        progress(PullProgress::Saved {
            name: f.name().to_string(),
            path: got.path.clone(),
            reused: got.reused,
        });
        files.push(got.path);
    }
    let mmproj = c.projector.is_some().then(|| files.pop()).flatten();
    Ok(Pulled {
        repo: plan.repo.clone(),
        path: files[0].clone(),
        mmproj,
        size: c.size,
        fetched,
        source: format!(
            "{}/{}/blob/{}/{}",
            hub.endpoint(),
            plan.repo,
            plan.commit,
            cand.first().path
        ),
        suggested_id: model_id_for(cand),
        files,
    })
}

/// Add a downloaded model to config.toml as `local/<id>` (comments kept), with its
/// projector as `mmproj`. A model configured before gets the projector when its entry has
/// none.
pub fn register(paths: &Paths, id: &str, pulled: &Pulled) -> Result<Added, ConfigError> {
    let added = edit::add_local_model(paths, id, &pulled.path, Some(&pulled.source))?;
    if let Some(mmproj) = &pulled.mmproj {
        let (Added::New(id) | Added::Existing(id)) = &added;
        set_mmproj(paths, id, mmproj)?;
    }
    Ok(added)
}

/// The `[[local.models]]` entry [`register`] writes, for adding it by hand.
pub fn entry_text(id: &str, pulled: &Pulled) -> String {
    let mut b = edit::local_model_block(id, &pulled.path, Some(&pulled.source));
    if let Some(p) = &pulled.mmproj {
        b.push_str(&mmproj_line(p));
    }
    b
}

fn mmproj_line(path: &Path) -> String {
    let value = toml::Value::String(path.to_string_lossy().into_owned());
    format!("mmproj = {value}\n")
}

/// Give local model `id`'s entry `mmproj = <path>` after its own keys, unless it names a
/// projector already (the user's choice stays).
fn set_mmproj(paths: &Paths, id: &str, mmproj: &Path) -> Result<(), ConfigError> {
    let file =
        low_types::fs::canonicalize(paths.config_file()).unwrap_or_else(|_| paths.config_file());
    let shown = file.display().to_string();
    let io = |source| ConfigError::Io {
        path: shown.clone(),
        source,
    };
    let text = std::fs::read_to_string(&file).map_err(&io)?;
    let before = crate::config::parse(&text, &file)?;
    if before.local_model(id).is_none_or(|m| m.mmproj.is_some()) {
        return Ok(());
    }
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let unchanged = || ConfigError::Parse {
        path: shown.clone(),
        message: format!("could not add `mmproj` to the entry of {id}; add it by hand"),
    };
    let (start, keys_end, _) = local_model_span(&lines, id).ok_or_else(&unchanged)?;
    // After its last key, before the blank lines and comments that lead to the next table.
    let at = (start + 1..keys_end)
        .rev()
        .find(|&j| !bare(lines[j]).is_empty())
        .map_or(start + 1, |j| j + 1);
    let mut new: String = lines[..at].concat();
    if !new.ends_with('\n') {
        new.push('\n');
    }
    new.push_str(&mmproj_line(mmproj));
    new.push_str(&lines[at..].concat());
    let after = crate::config::parse(&new, &file)?;
    if after.local_model(id).and_then(|m| m.mmproj.as_deref()) != Some(mmproj)
        || after.local.models.len() != before.local.models.len()
    {
        return Err(unchanged());
    }
    replace_file(&file, &new).map_err(io)
}

fn scan(dir: &Path, depth: usize, out: &mut Vec<(PathBuf, u64)>) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            scan(&p, depth + 1, out);
            continue;
        }
        let n = p.to_string_lossy().to_string();
        let later_part = hf::split_part(&n).is_some_and(|(_, k, _)| k > 1);
        // A projector is part of its model, not a model.
        let projector = e
            .file_name()
            .to_string_lossy()
            .to_ascii_lowercase()
            .contains("mmproj");
        if (n.ends_with(".gguf") || n.ends_with(".gguf.part"))
            && !later_part
            && !projector
            && let Ok(md) = e.metadata()
        {
            out.push((p, md.len()));
        }
    }
}

/// GGUF files under the models folder, and partial downloads (`.gguf.part`), with their
/// sizes, sorted by path. Later parts of split models and projectors are left out.
pub fn downloads(paths: &Paths) -> Vec<(PathBuf, u64)> {
    let mut found = Vec::new();
    scan(&paths.models_dir(), 0, &mut found);
    found.sort();
    found
}

// ---------------------------------------------------------------------------------------
// Server logs, memory remedies and removing a model
// ---------------------------------------------------------------------------------------

/// The log llama-server writes for local model `id`, the latest one: `running` (the log of
/// its server running now) when given, else the newest `server-<id>-<time>.log` in the
/// logs folder.
pub fn server_log_file(paths: &Paths, id: &str, running: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = running.filter(|p| p.is_file()) {
        return Some(p.to_path_buf());
    }
    let safe: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_.".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let prefix = format!("server-{safe}-");
    let rd = std::fs::read_dir(paths.logs_dir()).ok()?;
    rd.flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let time: u64 = name
                .strip_prefix(&prefix)?
                .strip_suffix(".log")
                .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))?
                .parse()
                .ok()?;
            Some((time, e.path()))
        })
        .max()
        .map(|(_, p)| p)
}

/// The last `lines` lines of local model `id`'s server log (see [`server_log_file`]),
/// oldest first, read from the end of the file; empty when it has no log.
pub fn server_log(paths: &Paths, id: &str, running: Option<&Path>, lines: usize) -> Vec<String> {
    use std::io::{Read, Seek, SeekFrom};
    const WINDOW: u64 = 256 * 1024;
    if lines == 0 {
        return Vec::new();
    }
    let Some(file) = server_log_file(paths, id, running) else {
        return Vec::new();
    };
    let read = || -> std::io::Result<(String, bool)> {
        let mut f = std::fs::File::open(&file)?;
        let len = f.metadata()?.len();
        f.seek(SeekFrom::Start(len.saturating_sub(WINDOW)))?;
        let mut buf = Vec::new();
        f.read_to_end(&mut buf)?;
        Ok((String::from_utf8_lossy(&buf).into_owned(), len > WINDOW))
    };
    let Ok((text, cut)) = read() else {
        return Vec::new();
    };
    let all: Vec<&str> = text.lines().collect();
    // A window that starts inside the file may start inside a line.
    let from = all.len().saturating_sub(lines).max(usize::from(cut));
    all.get(from..)
        .unwrap_or_default()
        .iter()
        .map(|l| l.to_string())
        .collect()
}

/// "Not enough memory" for local model `id` with `free_mib` of memory to plan with: what it
/// needs as configured and what is available (both in MiB), and what would make it fit,
/// in the order to offer them: a smaller context, a quantised KV cache, a smaller file,
/// closing other applications. `None` when the model or its header cannot be read, or
/// when it fits in `free_mib` after all.
pub fn no_memory(
    cfg: &Config,
    paths: &Paths,
    id: &str,
    free_mib: u64,
) -> Option<low_types::SessionProblem> {
    use low_types::MemoryRemedy;
    let resolved = local::resolve_model(cfg, id).ok()?;
    let shape = shape(paths, &resolved.path)?;
    let m = resolved.config.as_ref();
    let prefs = low_local::fit::FitPrefs {
        want_ctx: m.and_then(|c| c.ctx.fixed()),
        kv: m.and_then(|c| c.kv.as_deref()).and_then(KvType::parse),
        read_tps: m.and_then(|c| c.read_tps),
        headroom_mib: cfg.local.gpu_headroom_mib,
        flash_attn: true,
    };
    let plan = fit::plan(&shape, free_mib, &prefs);
    if plan.verdict != Verdict::NoFit {
        // It fits now (memory was freed since): not this problem.
        return None;
    }
    let mb = |v: f64| v.max(0.0).round() as u64;
    let budget = plan.budget_mib as f64;
    let checkpoints = plan.ctx_checkpoints.unwrap_or(0);
    let est = |ctx: u32, kv: KvType| {
        fit::estimate(
            &shape,
            ctx,
            kv,
            kv,
            plan.n_ubatch,
            prefs.flash_attn,
            checkpoints,
        )
        .gpu_mib
    };
    let mut remedies = Vec::new();
    let smaller = [131_072, 65_536, 32_768, 16_384, 8_192, 4_096];
    if let Some(ctx) = smaller
        .into_iter()
        .filter(|&c| c < plan.n_ctx)
        .find(|&c| est(c, plan.ctk) <= budget)
    {
        remedies.push(MemoryRemedy::Context {
            ctx,
            needed_mb: mb(est(ctx, plan.ctk)),
        });
    }
    if plan.ctk == KvType::F16
        && let Some(kv) = [KvType::Q8_0, KvType::Q4_0]
            .into_iter()
            .find(|&k| est(plan.n_ctx, k) <= budget)
    {
        remedies.push(MemoryRemedy::KvCache {
            kv: kv.as_str().to_string(),
            needed_mb: mb(est(plan.n_ctx, kv)),
        });
    }
    remedies.extend([MemoryRemedy::SmallerFile, MemoryRemedy::CloseApps]);
    Some(low_types::SessionProblem::NoMemory {
        model: resolved.id,
        needed_mb: mb(plan.est.gpu_mib),
        available_mb: plan.budget_mib,
        remedies,
    })
}

/// Take local model `id`'s `[[local.models]]` entry out of config.toml, keeping the rest
/// of the file as it is (comments included), and return the entry as it was. The entry's
/// own tables (`[local.models.sampling]` and the like) go with it. The result must parse
/// and have one model less before it replaces the file.
pub fn remove_local_model(
    paths: &Paths,
    id: &str,
) -> Result<crate::config::LocalModel, ConfigError> {
    let file =
        low_types::fs::canonicalize(paths.config_file()).unwrap_or_else(|_| paths.config_file());
    let shown = file.display().to_string();
    let text = std::fs::read_to_string(&file).map_err(|source| ConfigError::Io {
        path: shown.clone(),
        source,
    })?;
    let before = crate::config::parse(&text, &file)?;
    let Some(entry) = before.local_model(id).cloned() else {
        return Err(ConfigError::Parse {
            path: shown,
            message: format!("there is no local model {id}"),
        });
    };
    let new = without_local_model(&text, id).ok_or_else(|| ConfigError::Parse {
        path: shown.clone(),
        message: format!("the entry of {id} is not a [[local.models]] table; remove it by hand"),
    })?;
    let after = crate::config::parse(&new, &file)?;
    if after.local_model(id).is_some() || after.local.models.len() + 1 != before.local.models.len()
    {
        return Err(ConfigError::Parse {
            path: shown,
            message: format!("the entry of {id} could not be removed; remove it by hand"),
        });
    }
    replace_file(&file, &new).map_err(|source| ConfigError::Io {
        path: shown,
        source,
    })?;
    Ok(entry)
}

/// Write `text` to `file` through a temporary file beside it, keeping its permissions.
fn replace_file(file: &Path, text: &str) -> std::io::Result<()> {
    let tmp = file.with_extension("toml.tmp");
    std::fs::write(&tmp, text)?;
    if let Ok(meta) = std::fs::metadata(file) {
        let _ = std::fs::set_permissions(&tmp, meta.permissions());
    }
    std::fs::rename(&tmp, file)
}

/// A line of TOML without its comment, trimmed.
fn bare(l: &str) -> String {
    l.split('#').next().unwrap_or(l).trim().to_string()
}

/// `text` without the `[[local.models]]` block whose `id` is `id`: from its header to the
/// next table that is not one of its own. `None` when there is no such block.
fn without_local_model(text: &str, id: &str) -> Option<String> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let (start, _, end) = local_model_span(&lines, id)?;
    let mut out: String = lines[..start].concat();
    out.push_str(&lines[end..].concat());
    Some(out)
}

/// Where the `[[local.models]]` block whose `id` is `id` sits in `lines`: its header, the
/// end of its own keys (its first own table, or its end), and its end (the next table that
/// is not one of its own).
fn local_model_span(lines: &[&str], id: &str) -> Option<(usize, usize, usize)> {
    let header = |l: &str| bare(l).starts_with('[');
    let entry = |l: &str| bare(l).replace(' ', "") == "[[local.models]]";
    let own = |l: &str| {
        let b = bare(l).replace(' ', "");
        b.starts_with("[local.models.") || b.starts_with("[[local.models.")
    };
    let wanted = |l: &str| {
        let b = bare(l);
        let Some((k, v)) = b.split_once('=') else {
            return false;
        };
        k.trim() == "id" && v.trim().trim_matches(|c| c == '"' || c == '\'') == id
    };
    let mut i = 0;
    while i < lines.len() {
        if !entry(lines[i]) {
            i += 1;
            continue;
        }
        let mut end = i + 1;
        while end < lines.len() && (!header(lines[end]) || own(lines[end])) {
            end += 1;
        }
        // Its id is among its own keys, before any of its tables.
        let keys_end = (i + 1..end).find(|&j| header(lines[j])).unwrap_or(end);
        if lines[i + 1..keys_end].iter().any(|l| wanted(l)) {
            return Some((i, keys_end, end));
        }
        i = end;
    }
    None
}

/// Delete a model file, and the other parts of a split one.
pub fn delete_model_file(path: &Path) -> std::io::Result<()> {
    let name = path.to_string_lossy().into_owned();
    match hf::split_part(&name) {
        Some((prefix, _, count)) => {
            for k in 1..=count {
                let part = PathBuf::from(format!("{prefix}-{k:05}-of-{count:05}.gguf"));
                match std::fs::remove_file(&part) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                    _ => {}
                }
            }
            Ok(())
        }
        None => std::fs::remove_file(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testserver::{self, REPO};
    use low_local::hf::RepoFile;

    fn cand(name: &str, size: u64) -> Candidate {
        Candidate {
            files: vec![RepoFile {
                path: name.into(),
                size,
                sha256: None,
            }],
        }
    }

    fn fit(verdict: Verdict, n_ctx: u32, ctk: KvType) -> FitPlan {
        FitPlan {
            n_ctx,
            ctk,
            ctv: ctk,
            n_ubatch: 512,
            flash_attn_on: true,
            ctx_checkpoints: None,
            budget_mib: 10_000,
            est: Default::default(),
            verdict,
            notes: Vec::new(),
        }
    }

    fn assessment(plans: Vec<FitPlan>) -> Assessment {
        let meta = low_local::gguf::read_from(
            std::io::Cursor::new(testserver::model_bytes(0)),
            testserver::model_bytes(0).len() as u64,
        )
        .unwrap();
        Assessment {
            shape: ModelShape::from_meta(&meta),
            machine: Machine {
                free_mib: 12_000,
                about: "test".into(),
            },
            plans,
            target_ctx: 65_536,
            min_ctx: 32_768,
        }
    }

    #[test]
    fn recommends_the_largest_file_with_full_context() {
        let cands = [
            cand("M-Q2_K.gguf", 100),
            cand("M-Q4_K.gguf", 200),
            cand("M-Q4_K-mtp.gguf", 210),
            cand("M-Q8_0.gguf", 400),
            cand("M-BF16.gguf", 800),
        ];
        let a = assessment(vec![
            fit(Verdict::Fits, 65_536, KvType::F16),
            fit(Verdict::Fits, 65_536, KvType::Q8_0),
            fit(Verdict::Fits, 65_536, KvType::Q8_0),
            fit(Verdict::Fits, 32_768, KvType::Q8_0),
            fit(Verdict::Fits, 65_536, KvType::F16),
        ]);
        // Q8_0 only gets 32K, MTP and BF16 are passed over: Q4_K wins.
        assert_eq!(recommend(&cands, &a), Some(1));
        // Nothing comfortable: the tight file with the most margin.
        let tight = assessment(vec![
            fit(Verdict::Tight, 32_768, KvType::Q8_0),
            fit(Verdict::Tight, 32_768, KvType::Q8_0),
            fit(Verdict::NoFit, 8_192, KvType::Q4_0),
            fit(Verdict::NoFit, 8_192, KvType::Q4_0),
            fit(Verdict::NoFit, 8_192, KvType::Q4_0),
        ]);
        assert_eq!(recommend(&cands, &tight), Some(0));
        let none = assessment(vec![fit(Verdict::NoFit, 4_096, KvType::Q4_0); 5]);
        assert_eq!(recommend(&cands, &none), None);
    }

    #[test]
    fn labels_ids_and_catalog_names() {
        assert_eq!(
            fit_label(&fit(Verdict::Fits, 65_536, KvType::Q8_0)),
            "fits · 64K context · q8_0 KV"
        );
        assert_eq!(
            fit_label(&fit(Verdict::Tight, 32_768, KvType::F16)),
            "tight · 32K context"
        );
        assert_eq!(ctx_k(512), "512");
        let split = Candidate {
            files: vec![RepoFile {
                path: "Q8/Big-Q8_0-00001-of-00002.gguf".into(),
                size: 1,
                sha256: None,
            }],
        };
        assert_eq!(model_id_for(&split), "big-q8_0");
        assert_eq!(
            expand_catalog("bonsai-2.5-27b:Q2_0").unwrap(),
            "prism-ml/Ternary-Bonsai-2.5-27B-GGUF:Q2_0"
        );
        assert_eq!(expand_catalog("o/r").unwrap(), "o/r");
        assert!(expand_catalog("no-such-model").is_err());
        assert!(safe_join(Path::new("/m"), "../x.gguf").is_none());
        assert!(safe_join(Path::new("/m"), "sub/x.gguf").is_some());
        let t = TemplateInfo {
            present: true,
            tools: true,
            enable_thinking: true,
            ..Default::default()
        };
        assert_eq!(template_summary(&t), "tool calls · enable_thinking");
    }

    fn scratch(tag: &str) -> Paths {
        let home = std::env::temp_dir().join(format!("low-models-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        Paths::from_env(move |k| (k == "LOW_HOME").then(|| home.clone()), None)
    }

    #[tokio::test]
    async fn plans_downloads_and_registers_a_model() {
        let fake = testserver::fake_hub().await;
        let hub = fake.hub();
        let paths = scratch("pull");
        let cfg = Config::default();
        let machine = Machine {
            free_mib: 16_000,
            about: "a test machine".into(),
        };
        let plan = plan(&cfg, &hub, REPO, None, Some(machine.clone()))
            .await
            .unwrap();
        assert_eq!(plan.commit, "c0ffee");
        let labels: Vec<&str> = plan.choices.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["Model-Q4_K.gguf", "Model-Q8_0.gguf"]);
        let a = plan.assessment.as_ref().expect("the header was read");
        assert_eq!(a.machine, machine);
        assert_eq!(a.shape.name.as_deref(), Some("Tiny Test"));
        assert!(plan.choices.iter().all(|c| c.fit.is_some()));
        // Both fit with the full context, so the larger one is recommended.
        assert_eq!(plan.recommended, Some(1));
        assert_eq!(plan.choose(None).unwrap(), 1);
        assert_eq!(plan.choose(Some("q4_k")).unwrap(), 0);
        assert_eq!(plan.choose(Some("Model-Q8_0.gguf")).unwrap(), 1);
        assert!(plan.choose(Some("Q5_K")).is_err());

        let mut events = Vec::new();
        let pulled = download(&paths, &hub, &plan, 0, &mut |e| events.push(e))
            .await
            .unwrap();
        assert_eq!(std::fs::read(&pulled.path).unwrap(), *fake.small);
        assert_eq!(pulled.path, destinations(&paths, &plan, 0)[0]);
        assert_eq!(pulled.fetched, fake.small.len() as u64);
        assert_eq!(pulled.suggested_id, "model-q4_k");
        assert!(
            pulled
                .source
                .ends_with("/org/Model-GGUF/blob/c0ffee/Model-Q4_K.gguf")
        );
        assert!(matches!(
            events.first(),
            Some(PullProgress::File {
                index: 0,
                parts: 1,
                ..
            })
        ));
        assert!(matches!(
            events.last(),
            Some(PullProgress::Saved { reused: false, .. })
        ));
        assert_eq!(
            register(&paths, "tiny", &pulled).unwrap(),
            Added::New("tiny".into())
        );
        let cfg = crate::config::load_user(&paths).unwrap();
        assert_eq!(cfg.local_model("tiny").unwrap().path, pulled.path);
        assert_eq!(
            downloads(&paths),
            vec![(pulled.path.clone(), fake.small.len() as u64)]
        );
        assert_eq!(bytes_on_disk(&pulled.path), fake.small.len() as u64);

        // Again: nothing is fetched.
        let again = download(&paths, &hub, &plan, 0, &mut |_| {}).await.unwrap();
        assert_eq!(again.fetched, 0);
        let _ = std::fs::remove_dir_all(paths.config.parent().unwrap());
    }

    #[tokio::test]
    async fn a_dropped_download_keeps_its_part_and_resumes() {
        let fake = testserver::fake_hub().await;
        let hub = fake.hub();
        let paths = scratch("resume");
        let machine = Machine {
            free_mib: 16_000,
            about: "a test machine".into(),
        };
        let plan = plan(&Config::default(), &hub, REPO, None, Some(machine))
            .await
            .unwrap();
        let cut = fake.large.len() / 3;
        fake.stall_after(Some(cut));
        let mut quiet = |_: PullProgress| {};
        let first = download(&paths, &hub, &plan, 1, &mut quiet);
        tokio::select! {
            r = first => panic!("the download should stall: {r:?}"),
            _ = async {
                while !fake.has_stalled() {
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            } => {}
        }
        let dest = destinations(&paths, &plan, 1).remove(0);
        let have = std::fs::metadata(&partial_files(&dest)[0]).unwrap().len();
        assert!(have > 0 && have <= cut as u64, "kept {have} of {cut} bytes");
        assert_eq!(bytes_on_disk(&dest), have);

        fake.stall_after(None);
        let mut events = Vec::new();
        let pulled = download(&paths, &hub, &plan, 1, &mut |e| events.push(e))
            .await
            .unwrap();
        assert_eq!(std::fs::read(&pulled.path).unwrap(), *fake.large);
        assert_eq!(pulled.fetched, fake.large.len() as u64 - have);
        assert!(events.contains(&PullProgress::Checking { bytes: have }));
        let wanted = format!("bytes={have}-");
        assert!(
            fake.seen()
                .iter()
                .any(|r| r.header("range") == Some(wanted.as_str())),
            "resumed with a range request"
        );
        assert!(partial_files(&dest).iter().all(|p| !p.exists()));
        let _ = std::fs::remove_dir_all(paths.config.parent().unwrap());
    }

    /// `org/Vision-GGUF` at commit `beef`: one model file and two projectors.
    async fn vision_hub() -> (testserver::TestServer, Vec<u8>, Vec<u8>) {
        use testserver::{Request, Response};
        let model = testserver::model_bytes(0);
        let q8 = vec![7u8; 3_000];
        let f16 = vec![9u8; 6_000];
        let sha = |b: &[u8]| {
            use sha2::{Digest, Sha256};
            let d = Sha256::digest(b);
            d.iter().map(|x| format!("{x:02x}")).collect::<String>()
        };
        let entry = |name: &str, data: &[u8]| {
            format!(
                r#"{{"rfilename":"{name}","size":{n},"lfs":{{"sha256":"{s}","size":{n}}}}}"#,
                n = data.len(),
                s = sha(data)
            )
        };
        let listing = format!(
            r#"{{"sha":"beef","siblings":[{},{},{}]}}"#,
            entry("Vision-Q4_K.gguf", &model),
            entry("mmproj-Vision-F16.gguf", &f16),
            entry("mmproj-Vision-Q8_0.gguf", &q8)
        );
        let (m, p, g) = (model.clone(), q8.clone(), f16.clone());
        let server = testserver::serve(move |req: &Request| {
            let file = match req.path.as_str() {
                "/api/models/org/Vision-GGUF/revision/main?blobs=true" => {
                    return Response::json(&listing);
                }
                "/org/Vision-GGUF/resolve/beef/Vision-Q4_K.gguf" => &m,
                "/org/Vision-GGUF/resolve/beef/mmproj-Vision-Q8_0.gguf" => &p,
                "/org/Vision-GGUF/resolve/beef/mmproj-Vision-F16.gguf" => &g,
                _ => return Response::status(404),
            };
            let len = file.len();
            match req.header("range").and_then(|r| r.strip_prefix("bytes=")) {
                Some(r) => {
                    let (a, b) = r.split_once('-').unwrap_or((r, ""));
                    let start: usize = a.parse().unwrap_or(0);
                    let end = b.parse().unwrap_or(len - 1).min(len - 1);
                    Response::new(206, file[start..=end].to_vec())
                        .header("content-range", format!("bytes {start}-{end}/{len}"))
                }
                None => Response::new(200, file.to_vec()),
            }
        })
        .await;
        (server, model, q8)
    }

    #[tokio::test]
    async fn a_vision_model_downloads_and_registers_its_projector() {
        let (server, model, q8) = vision_hub().await;
        let hub = Hub::new(&server.url, None);
        let paths = scratch("vision");
        let machine = Machine {
            free_mib: 16_000,
            about: "a test machine".into(),
        };
        let plan = plan(
            &Config::default(),
            &hub,
            "org/Vision-GGUF",
            None,
            Some(machine),
        )
        .await
        .unwrap();
        // Projectors are not models; the Q4_K file gets the Q8_0 projector, whose size is
        // part of the download.
        let labels: Vec<&str> = plan.choices.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["Vision-Q4_K.gguf"]);
        let c = &plan.choices[0];
        assert_eq!(
            c.projector.as_ref().map(|f| f.path.as_str()),
            Some("mmproj-Vision-Q8_0.gguf")
        );
        assert_eq!(c.size, (model.len() + q8.len()) as u64);
        assert_eq!(repo_files(&plan).files[0].size, c.size);
        let dest = destinations(&paths, &plan, 0);
        assert_eq!(dest.len(), 2);
        assert!(dest[1].ends_with("mmproj-Vision-Q8_0.gguf"));

        let mut events = Vec::new();
        let pulled = download(&paths, &hub, &plan, 0, &mut |e| events.push(e))
            .await
            .unwrap();
        let starts: Vec<(usize, usize, String)> = events
            .iter()
            .filter_map(|e| match e {
                PullProgress::File {
                    index, parts, name, ..
                } => Some((*index, *parts, name.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(
            starts,
            [
                (0, 2, "Vision-Q4_K.gguf".to_string()),
                (1, 2, "mmproj-Vision-Q8_0.gguf".to_string())
            ]
        );
        assert_eq!(pulled.path, dest[0]);
        assert_eq!(pulled.files, [dest[0].clone()]);
        assert_eq!(pulled.mmproj.as_deref(), Some(dest[1].as_path()));
        assert_eq!(std::fs::read(&dest[1]).unwrap(), q8);
        assert_eq!(pulled.size, c.size);
        assert_eq!(pulled.fetched, c.size);
        // The models folder lists the model, not its projector.
        assert_eq!(
            downloads(&paths),
            vec![(dest[0].clone(), model.len() as u64)]
        );
        assert!(entry_text("v", &pulled).contains("mmproj = "));

        // A model configured before without its projector gets it; one with a projector
        // keeps its own.
        let bare_pull = Pulled {
            mmproj: None,
            ..pulled.clone()
        };
        assert_eq!(
            register(&paths, "v", &bare_pull).unwrap(),
            Added::New("v".into())
        );
        let text = std::fs::read_to_string(paths.config_file()).unwrap();
        std::fs::write(
            paths.config_file(),
            format!("{text}\n# next\n[providers.x]\ntype = \"ollama\"\n"),
        )
        .unwrap();
        assert_eq!(
            register(&paths, "other", &pulled).unwrap(),
            Added::Existing("v".into())
        );
        let cfg = crate::config::load_user(&paths).unwrap();
        let m = cfg.local_model("v").unwrap();
        assert_eq!(m.mmproj.as_deref(), Some(dest[1].as_path()));
        assert!(cfg.providers.contains_key("x"));
        let text = std::fs::read_to_string(paths.config_file()).unwrap();
        assert!(
            text.contains(&format!("{}\"\nmmproj = ", pulled.source)),
            "after its own keys: {text}"
        );
        let mine = Pulled {
            mmproj: Some("/elsewhere/mmproj.gguf".into()),
            ..pulled.clone()
        };
        register(&paths, "v", &mine).unwrap();
        let cfg = crate::config::load_user(&paths).unwrap();
        assert_eq!(
            cfg.local_model("v").unwrap().mmproj.as_deref(),
            Some(dest[1].as_path())
        );

        // Again: nothing is fetched.
        let again = download(&paths, &hub, &plan, 0, &mut |_| {}).await.unwrap();
        assert_eq!(again.fetched, 0);
        let _ = std::fs::remove_dir_all(paths.config.parent().unwrap());
    }

    /// A Windows user's model folder: `\U`, `\A`, `\t`, `\u` and a quote would each break
    /// or change a basic TOML string written without escaping.
    #[test]
    fn a_windows_path_is_written_as_valid_toml() {
        let paths = scratch("windows-path");
        let dir = r"C:\Users\O'Neil\AppData\Local\low\models\unsloth\tiny";
        let pulled = Pulled {
            repo: "org/Tiny-GGUF".into(),
            path: PathBuf::from(format!(r"{dir}\tiny-Q4_K.gguf")),
            files: vec![PathBuf::from(format!(r"{dir}\tiny-Q4_K.gguf"))],
            mmproj: Some(PathBuf::from(format!(r"{dir}\mmproj-tiny-F16.gguf"))),
            size: 1,
            fetched: 1,
            source: "https://huggingface.co/org/Tiny-GGUF/blob/beef/tiny-Q4_K.gguf".into(),
            suggested_id: "tiny".into(),
        };
        let by_hand: Config = toml::from_str(&entry_text("tiny", &pulled)).unwrap();
        let m = by_hand.local_model("tiny").unwrap();
        assert_eq!(m.path, pulled.path);
        assert_eq!(m.mmproj, pulled.mmproj);

        std::fs::create_dir_all(&paths.config).unwrap();
        std::fs::write(paths.config_file(), "# mine\n[context]\nwarn_pct = 40\n").unwrap();
        assert_eq!(
            register(&paths, "tiny", &pulled).unwrap(),
            Added::New("tiny".into())
        );
        let server = r"C:\Program Files\llama.cpp\llama-server.exe";
        crate::settings::set(
            &paths,
            "local.server_binary",
            toml::Value::String(server.into()),
        )
        .unwrap();
        let cfg = crate::config::load_user(&paths).unwrap();
        let m = cfg.local_model("tiny").unwrap();
        assert_eq!(m.path, pulled.path);
        assert_eq!(m.mmproj, pulled.mmproj);
        assert_eq!(cfg.local.server_binary.as_deref(), Some(Path::new(server)));
        assert_eq!(cfg.context.warn_pct, 40);
        // Registered again, it is the same model.
        assert_eq!(
            register(&paths, "other", &pulled).unwrap(),
            Added::Existing("tiny".into())
        );
        let _ = std::fs::remove_dir_all(paths.config.parent().unwrap());
    }

    #[tokio::test]
    async fn explains_bad_specs() {
        let fake = testserver::fake_hub().await;
        let hub = fake.hub();
        let e = find(&hub, "org/Model-GGUF:Q5_K", None).await.unwrap_err();
        assert!(
            e.to_string().contains("nothing in org/Model-GGUF matches"),
            "{e}"
        );
        let e = find(&hub, "org/Missing", None).await.unwrap_err();
        assert!(e.to_string().contains("org/Missing"), "{e}");
        let only = find(&hub, "org/Model-GGUF:Q8_0", None).await.unwrap();
        assert_eq!(only.candidates.len(), 1);
    }

    /// A model file whose KV cache is large: 0.25 MiB a token at f16.
    fn big_cache_model(path: &Path) {
        use low_local::gguf::builder::{Builder, V};
        let data = Builder::new()
            .kv("general.architecture", V::Str("llama".into()))
            .kv("llama.block_count", V::U32(64))
            .kv("llama.context_length", V::U32(131_072))
            .kv("llama.embedding_length", V::U32(8192))
            .kv("llama.attention.head_count", V::U32(64))
            .kv("llama.attention.head_count_kv", V::U32(8))
            .kv(
                "tokenizer.ggml.tokens",
                V::ArrStr(vec!["a".into(), "b".into()]),
            )
            .tensor("token_embd.weight", &[8192, 2], 0, 4096)
            .build();
        std::fs::write(path, data).unwrap();
    }

    #[test]
    fn not_enough_memory_offers_a_smaller_context_and_cache_then_the_rest() {
        use low_types::{MemoryRemedy, SessionProblem};
        let paths = scratch("no-memory");
        std::fs::create_dir_all(&paths.cache).unwrap();
        let file = paths.cache.join("big.gguf");
        big_cache_model(&file);
        let cfg: Config = toml::from_str(&format!(
            "[local]\ngpu_headroom_mib = 0\n[[local.models]]\nid = \"big\"\npath = {}\nctx = 32768\nkv = \"f16\"\n",
            toml::Value::String(file.display().to_string())
        ))
        .unwrap();
        let Some(SessionProblem::NoMemory {
            model,
            needed_mb,
            available_mb,
            remedies,
        }) = no_memory(&cfg, &paths, "big", 2_000)
        else {
            panic!("no problem");
        };
        assert_eq!((model.as_str(), available_mb), ("big", 2_000));
        assert!(needed_mb > available_mb, "{needed_mb}");
        let fits = |n: &u64| *n <= available_mb;
        assert!(
            matches!(&remedies[0], MemoryRemedy::Context { ctx, needed_mb } if *ctx < 32_768 && fits(needed_mb)),
            "{remedies:?}"
        );
        assert!(
            matches!(&remedies[1], MemoryRemedy::KvCache { kv, needed_mb } if kv.starts_with('q') && fits(needed_mb)),
            "{remedies:?}"
        );
        assert_eq!(
            remedies[2..],
            [MemoryRemedy::SmallerFile, MemoryRemedy::CloseApps]
        );
        assert!(no_memory(&cfg, &paths, "ghost", 2_000).is_none());
        assert!(no_memory(&cfg, &paths, "big", 64_000).is_none(), "it fits");
        let _ = std::fs::remove_dir_all(&paths.cache);
    }

    #[test]
    fn a_models_entry_goes_with_its_own_tables_and_nothing_else() {
        let text = "# top\n[local]\nport = 1\n\n[[local.models]]\nid = \"a\"\npath = \"/a.gguf\"\n[local.models.sampling.plain]\ntemperature = 0.1\n\n[[local.models]]\nid = 'b' # mine\npath = \"/b.gguf\"\n\n[providers.x]\ntype = \"ollama\"\n";
        let without_b = without_local_model(text, "b").unwrap();
        assert_eq!(
            without_b,
            "# top\n[local]\nport = 1\n\n[[local.models]]\nid = \"a\"\npath = \"/a.gguf\"\n[local.models.sampling.plain]\ntemperature = 0.1\n\n[providers.x]\ntype = \"ollama\"\n"
        );
        let without_a = without_local_model(text, "a").unwrap();
        assert!(
            without_a.starts_with("# top\n[local]\nport = 1\n\n[[local.models]]\nid = 'b'"),
            "{without_a}"
        );
        assert!(!without_a.contains("temperature"));
        assert_eq!(without_local_model(text, "c"), None);
    }

    #[test]
    fn deleting_a_split_model_deletes_every_part() {
        let paths = scratch("split-delete");
        std::fs::create_dir_all(&paths.cache).unwrap();
        let part = |k: u32| paths.cache.join(format!("m-{k:05}-of-00003.gguf"));
        for k in [1, 3] {
            std::fs::write(part(k), "x").unwrap();
        }
        delete_model_file(&part(1)).unwrap();
        assert!(!part(1).exists() && !part(3).exists());
        assert!(delete_model_file(&paths.cache.join("none.gguf")).is_err());
        let _ = std::fs::remove_dir_all(&paths.cache);
    }
}
