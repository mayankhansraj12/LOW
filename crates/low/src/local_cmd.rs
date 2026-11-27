//! `low local ...`

use crate::cli::LocalCmd;
use anyhow::bail;
use low_core::catalog;
use low_core::config::edit::{self, Added};
use low_core::config::{Config, Paths};
use low_core::local::{self, FitOverrides};
use low_local::fit::{self, FitPlan, Verdict};
use low_local::hf::{self, Candidate, Hub, Progress};
use low_local::shape::{KvType, LayerKind, ModelShape};
use low_local::{MIB, gguf, human_bytes};
use low_types::ServerEvent;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

fn parse_kv(kv: Option<&str>) -> anyhow::Result<Option<KvType>> {
    match kv {
        None => Ok(None),
        Some(s) => KvType::parse(s)
            .map(Some)
            .ok_or_else(|| anyhow::anyhow!("unknown KV type `{s}` (use f16, q8_0 or q4_0)")),
    }
}

fn row(label: &str, value: impl AsRef<str>) {
    println!("  {label:<16}{}", value.as_ref());
}

pub async fn run(cmd: LocalCmd, paths: &Paths, cfg: &Config) -> anyhow::Result<ExitCode> {
    match cmd {
        LocalCmd::Inspect { model } => inspect(cfg, &model),
        LocalCmd::Plan { model, ctx, kv } => {
            let over = FitOverrides {
                ctx,
                kv: parse_kv(kv.as_deref())?,
            };
            let m = local::resolve_model(cfg, &model)?;
            let p = local::prepare(cfg, m, &over).await?;
            print_plan(&p);
            Ok(if p.plan.verdict == Verdict::NoFit {
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            })
        }
        LocalCmd::Run {
            model,
            ctx,
            kv,
            port,
        } => {
            let over = FitOverrides {
                ctx,
                kv: parse_kv(kv.as_deref())?,
            };
            let m = local::resolve_model(cfg, &model)?;
            let p = local::prepare(cfg, m, &over).await?;
            print_plan(&p);
            println!();
            let started = std::time::Instant::now();
            let (rec, _) = local::start(paths, &p, port.or(cfg.local.port), &progress).await?;
            println!(
                "\nready in {:.1}s · {} · context {}",
                started.elapsed().as_secs_f32(),
                rec.base_url,
                rec.n_ctx
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "?".into())
            );
            println!("  try:   low -p \"hello\" --model local/{}", rec.model_id);
            println!("  stop:  low local stop {}", rec.model_id);
            Ok(ExitCode::SUCCESS)
        }
        LocalCmd::Stop { model, all } => {
            let mgr = local::manager(paths);
            let ids: Vec<String> = match (model, all) {
                (_, true) => mgr.list().into_iter().map(|r| r.model_id).collect(),
                (Some(m), false) => vec![m],
                (None, false) => bail!("name a model to stop, or pass --all"),
            };
            if ids.is_empty() {
                println!("no models running");
            }
            for id in ids {
                if mgr.stop(&id).await? {
                    println!("stopped {id}");
                } else {
                    println!("{id} was not running");
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        LocalCmd::Pull {
            repo,
            rev,
            list,
            yes,
            id,
            no_register,
        } => {
            pull(
                paths,
                cfg,
                PullArgs {
                    repo,
                    rev,
                    list,
                    yes,
                    id,
                    no_register,
                },
            )
            .await
        }
        LocalCmd::List => list_models(paths, cfg),
        LocalCmd::Catalog => catalog_cmd(cfg).await,
        LocalCmd::Ps => {
            let list = local::manager(paths).list();
            if list.is_empty() {
                println!("no models running");
            }
            for r in list {
                println!(
                    "{:<32} pid {:<7} {}  ctx {}  log {}",
                    r.model_id,
                    r.pid,
                    r.base_url,
                    r.n_ctx.map(|n| n.to_string()).unwrap_or_else(|| "?".into()),
                    Paths::pretty(&r.log)
                );
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// Live startup progress on stderr.
pub fn progress(ev: ServerEvent) {
    let mut err = std::io::stderr();
    match ev {
        ServerEvent::Loading { model } => {
            let _ = writeln!(err, "starting llama-server for {model}…");
        }
        ServerEvent::Projection {
            needed_mib,
            free_mib,
        } => {
            let _ = writeln!(
                err,
                "server projects {needed_mib} MiB of {free_mib} MiB free GPU memory"
            );
        }
        ServerEvent::Ready { .. } => {}
        ServerEvent::Exited { code } => {
            let _ = writeln!(err, "llama-server exited (code {code:?})");
        }
        ServerEvent::Log { line } => {
            let _ = writeln!(err, "{line}");
        }
    }
}

fn inspect(cfg: &Config, name: &str) -> anyhow::Result<ExitCode> {
    let m = local::resolve_model(cfg, name)?;
    let meta = gguf::read_meta(&m.path)?;
    let s = ModelShape::from_meta(&meta);
    println!("{}", s.name.clone().unwrap_or_else(|| m.id.clone()));
    row(
        "file",
        format!("{} · {}", Paths::pretty(&m.path), human_bytes(s.file_size)),
    );
    row("architecture", format!("{} · {}", s.arch, s.summary()));
    row(
        "weights",
        format!("{:.0} MiB on GPU", s.gpu_weights_bytes as f64 / MIB as f64),
    );
    row("trained context", s.n_ctx_train.to_string());
    let per_tok = s.kv_bytes_per_token(KvType::F16, KvType::F16);
    row(
        "KV per token",
        format!(
            "{:.1} KiB (f16) · {:.1} KiB (q8_0) · {:.1} KiB (q4_0)",
            per_tok as f64 / 1024.0,
            s.kv_bytes_per_token(KvType::Q8_0, KvType::Q8_0) as f64 / 1024.0,
            s.kv_bytes_per_token(KvType::Q4_0, KvType::Q4_0) as f64 / 1024.0
        ),
    );
    for ctx in [32_768u64, 65_536, 131_072, 262_144] {
        if ctx as u32 <= s.n_ctx_train {
            row(
                &format!("KV at {}K", ctx / 1024),
                format!("{:.0} MiB (f16)", (per_tok * ctx) as f64 / MIB as f64),
            );
        }
    }
    if s.is_recurrent() {
        row(
            "recurrent state",
            format!(
                "{:.2} MiB per sequence",
                s.recurrent_state_bytes as f64 / MIB as f64
            ),
        );
    }
    if s.layers.contains(&LayerKind::Swa) {
        row(
            "sliding window",
            format!("{} tokens", s.swa_window.unwrap_or(0)),
        );
    }
    row("chat template", template_line(&s.template));
    Ok(ExitCode::SUCCESS)
}

fn template_line(t: &low_local::shape::TemplateInfo) -> String {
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

fn print_plan(p: &local::Prepared) {
    println!("{} on {}", p.model.id, p.probe.path.display());
    row(
        "GPU budget",
        format!(
            "{} MiB free − {} MiB headroom",
            p.gpu_free_mib,
            p.gpu_free_mib - p.plan.budget_mib
        ),
    );
    row("plan", p.plan.describe());
    row(
        "verdict",
        match p.plan.verdict {
            Verdict::Fits => "fits",
            Verdict::Tight => "fits, with little margin",
            Verdict::NoFit => "does not fit",
        },
    );
    for n in &p.plan.notes {
        row("note", n);
    }
    let args = p.plan.server_args(&p.model.path, Some(&p.probe));
    row(
        "command",
        format!("{} {}", p.probe.path.display(), args.join(" ")),
    );
}

pub struct PullArgs {
    pub repo: String,
    pub rev: Option<String>,
    pub list: bool,
    pub yes: bool,
    pub id: Option<String>,
    pub no_register: bool,
}

impl PullArgs {
    /// Interactive defaults: ask which file, then register it.
    pub fn new(repo: impl Into<String>) -> Self {
        Self {
            repo: repo.into(),
            rev: None,
            list: false,
            yes: false,
            id: None,
            no_register: false,
        }
    }
}

/// How the candidates of one repo would run here.
struct Assessment {
    shape: ModelShape,
    machine: String,
    plans: Vec<FitPlan>,
    /// The context LOW aims for by default with this model.
    target_ctx: u32,
    /// Smallest context worth recommending (an agent's tools and prompt alone take ~8K).
    min_ctx: u32,
}

async fn assess(
    cfg: &Config,
    hub: &Hub,
    repo: &str,
    rev: &str,
    cands: &[&Candidate],
) -> anyhow::Result<Assessment> {
    // Every quantisation of a model shares its architecture, so the header of the smallest
    // single-file model (a few MB, read with a ranged request) speaks for all of them.
    let probe = cands
        .iter()
        .find(|c| c.files.len() == 1)
        .unwrap_or(&cands[0]);
    let (meta, (free_mib, machine)) = tokio::join!(
        hub.header(repo, rev, probe.first()),
        local::machine_budget(cfg)
    );
    let shape = ModelShape::from_meta(&meta?);
    let prefs = local::base_prefs(cfg);
    let ratio = shape.gpu_weights_bytes as f64 / shape.file_size.max(1) as f64;
    let plans = cands
        .iter()
        .map(|c| {
            let mut s = shape.clone();
            s.file_size = c.size();
            s.gpu_weights_bytes = (c.size() as f64 * ratio) as u64;
            fit::plan(&s, free_mib, &prefs)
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
fn recommend(cands: &[&Candidate], a: &Assessment) -> Option<usize> {
    let mtp = |c: &Candidate| c.first().name().to_ascii_lowercase().contains("mtp");
    let unq = |c: &Candidate| hf::is_unquantized(c.first().name());
    let any_plain = cands.iter().any(|c| !mtp(c));
    let any_quant = cands.iter().any(|c| !unq(c));
    let pool: Vec<usize> = (0..cands.len())
        .filter(|&i| !(any_plain && mtp(cands[i])) && !(any_quant && unq(cands[i])))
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

fn ctx_k(n: u32) -> String {
    if n >= 1024 {
        format!("{}K", n / 1024)
    } else {
        n.to_string()
    }
}

fn fit_cell(p: &FitPlan) -> String {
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

fn ask_choice(rec: Option<usize>, n: usize) -> anyhow::Result<Option<usize>> {
    match rec {
        Some(r) => eprint!("download #{}? [Y/n, or another number] ", r + 1),
        None => eprint!("download which? [1-{n}, or n] "),
    }
    std::io::stderr().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let t = line.trim().to_ascii_lowercase();
    match t.as_str() {
        "" | "y" | "yes" if rec.is_some() => Ok(rec),
        "" | "n" | "no" | "q" => Ok(None),
        s => match s.trim_start_matches('#').parse::<usize>() {
            Ok(k) if (1..=n).contains(&k) => Ok(Some(k - 1)),
            _ => bail!("`{s}` is not one of the choices"),
        },
    }
}

/// `x-00001-of-00003.gguf` registers as `x`.
fn model_id_for(c: &Candidate) -> String {
    let name = c.first().name();
    let base = match hf::split_part(name) {
        Some((prefix, _, n)) if n > 1 => format!("{prefix}.gguf"),
        _ => name.to_string(),
    };
    local::id_from_path(Path::new(&base))
}

fn short_duration(secs: f64) -> String {
    let s = secs.round() as u64;
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m{:02}s", s / 60, s % 60),
        _ => format!("{}h{:02}m", s / 3600, (s % 3600) / 60),
    }
}

/// A one-line progress bar on stderr (or a line every 10% when stderr is not a terminal).
struct Bar {
    label: String,
    tty: bool,
    start: Instant,
    base: Option<u64>,
    last_pct: u64,
}

impl Bar {
    fn new(label: String) -> Self {
        Self {
            label,
            tty: std::io::stderr().is_terminal(),
            start: Instant::now(),
            base: None,
            last_pct: 0,
        }
    }

    fn update(&mut self, p: Progress) {
        match p {
            Progress::Checking { bytes } => {
                eprintln!("  checking the {} downloaded earlier…", human_bytes(bytes));
            }
            Progress::Bytes { done, total } => {
                let base = *self.base.get_or_insert(done);
                let secs = self.start.elapsed().as_secs_f64();
                let rate = if secs > 0.5 {
                    done.saturating_sub(base) as f64 / secs
                } else {
                    0.0
                };
                let pct = (done * 100).checked_div(total).unwrap_or(0);
                if self.tty {
                    let eta = if rate > 0.0 && total > done {
                        format!("  {} left", short_duration((total - done) as f64 / rate))
                    } else {
                        String::new()
                    };
                    eprint!(
                        "\r\x1b[2K  {}  {} / {}  {pct}%  {}/s{eta}",
                        self.label,
                        human_bytes(done),
                        human_bytes(total),
                        human_bytes(rate as u64)
                    );
                    let _ = std::io::stderr().flush();
                } else if pct >= self.last_pct + 10 || (done == total && pct != self.last_pct) {
                    eprintln!("  {}  {pct}%", self.label);
                    self.last_pct = pct;
                }
            }
        }
    }

    fn finish(&self) {
        if self.tty && self.base.is_some() {
            eprintln!();
        }
    }
}

async fn pull(paths: &Paths, cfg: &Config, args: PullArgs) -> anyhow::Result<ExitCode> {
    pull_model(paths, cfg, args)
        .await
        .map(|_| ExitCode::SUCCESS)
}

/// `bonsai-2.5-27b` or `bonsai-2.5-27b:Q2_0` (catalog ids) as Hugging Face specs.
fn expand_catalog(input: &str) -> anyhow::Result<String> {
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

/// Download a model (asking which file when it matters) and register it. Returns the
/// model id when it was added to (or already in) config.toml.
pub async fn pull_model(
    paths: &Paths,
    cfg: &Config,
    args: PullArgs,
) -> anyhow::Result<Option<String>> {
    let spec = hf::parse_spec(&expand_catalog(&args.repo)?)?;
    let rev = args
        .rev
        .clone()
        .or(spec.rev.clone())
        .unwrap_or_else(|| "main".into());
    let hub = Hub::from_env();
    let listing = hub.list(&spec.repo, &rev).await?;
    let commit = listing.commit.clone().unwrap_or_else(|| rev.clone());
    let all = hf::candidates(&listing.files);
    if all.is_empty() {
        bail!(
            "{} has no GGUF model files; LOW runs GGUF models (look for a repo ending in -GGUF)",
            spec.repo
        );
    }
    let cands: Vec<&Candidate> = match spec.select.as_deref() {
        Some(sel) => {
            let m = hf::select(&all, sel);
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
        None => all.iter().collect(),
    };

    println!("{} @ {}", spec.repo, &commit[..commit.len().min(7)]);
    let status = std::io::stderr().is_terminal();
    if status {
        eprint!("reading the model header to see how it fits this machine…");
    }
    let assessed = assess(cfg, &hub, &spec.repo, &commit, &cands).await;
    if status {
        eprint!("\r\x1b[2K");
    }
    let assessed = match assessed {
        Ok(a) => Some(a),
        Err(e) => {
            eprintln!("note: could not judge the fit ({e}); showing sizes only");
            None
        }
    };
    if let Some(a) = &assessed {
        let name = a.shape.name.clone().unwrap_or_else(|| a.shape.arch.clone());
        row("model", format!("{name} · {}", a.shape.summary()));
        row("chat template", template_line(&a.shape.template));
        row(
            "this machine",
            format!(
                "{} ({} MiB kept free)",
                a.machine, cfg.local.gpu_headroom_mib
            ),
        );
    }
    let rec = assessed.as_ref().and_then(|a| recommend(&cands, a));
    let width = cands
        .iter()
        .map(|c| c.label().len())
        .max()
        .unwrap_or(4)
        .max(4);
    println!();
    println!("      {:<width$}  {:>9}  on this machine", "file", "size");
    for (i, c) in cands.iter().enumerate() {
        let mark = if rec == Some(i) { '*' } else { ' ' };
        let fit = assessed
            .as_ref()
            .map(|a| fit_cell(&a.plans[i]))
            .unwrap_or_else(|| "?".into());
        println!(
            "  {mark}{:>2} {:<width$}  {:>9}  {fit}",
            i + 1,
            c.label(),
            human_bytes(c.size())
        );
    }
    if rec.is_some() {
        println!("  (* recommended for this machine)");
    }
    println!();
    if args.list {
        return Ok(None);
    }

    let interactive = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    let choice = if cands.len() == 1 {
        Some(0)
    } else if args.yes {
        match rec {
            Some(r) => Some(r),
            None => bail!("none of these files is likely to run on this machine"),
        }
    } else if interactive {
        ask_choice(rec, cands.len())?
    } else {
        bail!(
            "{} has {} model files; pick one with `low local pull {}:<QUANT>`, or pass --yes \
             to take the recommended one",
            spec.repo,
            cands.len(),
            spec.repo
        );
    };
    let Some(i) = choice else {
        println!("nothing downloaded");
        return Ok(None);
    };
    let cand = cands[i];
    if let Some(a) = &assessed
        && a.plans[i].verdict == Verdict::NoFit
    {
        eprintln!(
            "warning: {} is probably too big for this machine",
            cand.label()
        );
    }

    let (owner, name) = spec.repo.split_once('/').unwrap_or((&spec.repo, ""));
    let root = paths.models_dir().join(owner).join(name);
    let mut first: Option<PathBuf> = None;
    let parts = cand.files.len();
    for (k, f) in cand.files.iter().enumerate() {
        let label = if parts > 1 {
            format!("{} ({}/{parts})", f.name(), k + 1)
        } else {
            f.name().to_string()
        };
        let mut bar = Bar::new(label);
        let got = hub
            .download(&spec.repo, &commit, f, &root, &mut |p| bar.update(p))
            .await;
        bar.finish();
        let got = got?;
        if got.reused {
            println!("  {} was already downloaded", f.name());
        }
        first.get_or_insert(got.path);
    }
    let path = first.expect("a candidate has at least one file");
    println!("saved {}", Paths::pretty(&path));
    if args.no_register {
        println!("  run:   low local run {}", path.display());
        return Ok(None);
    }
    let id = args.id.clone().unwrap_or_else(|| model_id_for(cand));
    let source = format!(
        "{}/{}/blob/{}/{}",
        hub.endpoint(),
        spec.repo,
        commit,
        cand.first().path
    );
    Ok(
        match edit::add_local_model(paths, &id, &path, Some(&source)) {
            Ok(added) => {
                let id = match added {
                    Added::New(id) => {
                        println!(
                            "added local/{id} to {}",
                            Paths::pretty(&paths.config_file())
                        );
                        id
                    }
                    Added::Existing(id) => {
                        println!("already configured as local/{id}");
                        id
                    }
                };
                println!("  chat:  low -m local/{id}");
                println!("  plan:  low local plan {id}");
                Some(id)
            }
            Err(e) => {
                eprintln!(
                    "could not add the model to config.toml ({e}); add this by hand:\n\n{}",
                    edit::local_model_block(&id, &path, Some(&source))
                );
                None
            }
        },
    )
}

fn scan_models(dir: &Path, depth: usize, out: &mut Vec<(PathBuf, u64)>) {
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
            scan_models(&p, depth + 1, out);
            continue;
        }
        let n = p.to_string_lossy().to_string();
        let later_part = hf::split_part(&n).is_some_and(|(_, k, _)| k > 1);
        if (n.ends_with(".gguf") || n.ends_with(".gguf.part"))
            && !later_part
            && let Ok(md) = e.metadata()
        {
            out.push((p, md.len()));
        }
    }
}

fn list_models(paths: &Paths, cfg: &Config) -> anyhow::Result<ExitCode> {
    if cfg.local.models.is_empty() {
        println!("no local models configured");
    } else {
        println!("configured in {}:", Paths::pretty(&paths.config_file()));
    }
    let width = cfg
        .local
        .models
        .iter()
        .map(|m| m.id.len())
        .max()
        .unwrap_or(0);
    for m in &cfg.local.models {
        let size = std::fs::metadata(&m.path)
            .map(|md| human_bytes(md.len()))
            .unwrap_or_else(|_| "missing".into());
        println!("  {:<width$}  {size:>9}  {}", m.id, Paths::pretty(&m.path));
    }
    let mut found = Vec::new();
    scan_models(&paths.models_dir(), 0, &mut found);
    found.sort();
    let extra: Vec<&(PathBuf, u64)> = found
        .iter()
        .filter(|(p, _)| !cfg.local.models.iter().any(|m| &m.path == p))
        .collect();
    if !extra.is_empty() {
        println!("\nother files in {}:", Paths::pretty(&paths.models_dir()));
        for (p, len) in extra {
            let rel = p.strip_prefix(paths.models_dir()).unwrap_or(p);
            let note = if p.to_string_lossy().ends_with(".part") {
                "  (partial: run the same `low local pull` to resume)"
            } else {
                ""
            };
            println!("  {:>9}  {}{note}", human_bytes(*len), rel.display());
        }
    }
    if cfg.local.models.is_empty() && found.is_empty() {
        println!("  get one with `low local pull <owner/name>` (a Hugging Face GGUF repo)");
    }
    Ok(ExitCode::SUCCESS)
}

async fn catalog_cmd(cfg: &Config) -> anyhow::Result<ExitCode> {
    let (free_mib, machine) = local::machine_budget(cfg).await;
    let budget = free_mib.saturating_sub(cfg.local.gpu_headroom_mib);
    println!("Suggested models: official releases, not gated, with tool calls.");
    println!("this machine: {machine}\n");
    let width = catalog::models()
        .iter()
        .map(|m| m.id.len())
        .max()
        .unwrap_or(0);
    for m in catalog::models() {
        let fit = if m.likely_fits(budget) {
            "likely fits"
        } else {
            "too big here"
        };
        println!(
            "  {:<width$}  from {:>5.1} GB  {:<12}  {} · {} · {}",
            m.id, m.smallest_gb, fit, m.name, m.about, m.license
        );
    }
    println!("\nget one:  low local pull <id>   (picks the file that suits this machine)");
    Ok(ExitCode::SUCCESS)
}
