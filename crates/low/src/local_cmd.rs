//! `low local ...`

use crate::cli::LocalCmd;
use anyhow::bail;
use low_core::catalog;
use low_core::config::edit::Added;
use low_core::config::{Config, Paths};
use low_core::local::{self, FitOverrides};
use low_core::models::{self, PullProgress};
use low_local::fit::Verdict;
use low_local::hf::{Hub, Progress};
use low_local::shape::{KvType, LayerKind, ModelShape};
use low_local::{MIB, gguf, human_bytes};
use low_types::ServerEvent;
use std::io::{IsTerminal, Write};
use std::path::PathBuf;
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
        // Uses the model's server when it runs (another LOW's too), else starts one for the
        // measurement and stops it after.
        LocalCmd::Bench { model } => {
            let cancel = low_providers::CancellationToken::new();
            let r = low_core::bench::run(paths, cfg, &model, &cancel).await?;
            println!(
                "{}: reads {:.0} tokens/s, writes {:.1} tokens/s",
                r.model, r.read_tps, r.gen_tps
            );
            Ok(ExitCode::SUCCESS)
        }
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
        // The log lines say as much; the terminal does not draw the stages.
        ServerEvent::Stage { .. } => {}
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
    row("chat template", models::template_summary(&s.template));
    Ok(ExitCode::SUCCESS)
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
    // The arguments `local::start` gives the server: its slots, projector and extra ones.
    let mc = p.model.config.as_ref();
    let mut args = p.plan.server_args_slots(
        &p.model.path,
        mc.and_then(|c| c.mmproj.as_deref()),
        Some(&p.probe),
        p.slots,
    );
    args.extend(mc.map(|c| c.extra_args.clone()).unwrap_or_default());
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

/// Download a model (asking which file when it matters) and register it. Returns the
/// model id when it was added to (or already in) config.toml.
pub async fn pull_model(
    paths: &Paths,
    cfg: &Config,
    args: PullArgs,
) -> anyhow::Result<Option<String>> {
    let hub = Hub::from_env();
    let listed = models::find(&hub, &args.repo, args.rev.as_deref()).await?;
    println!(
        "{} @ {}",
        listed.repo,
        &listed.commit[..listed.commit.len().min(7)]
    );
    let status = std::io::stderr().is_terminal();
    if status {
        eprint!("reading the model header to see how it fits this machine…");
    }
    let plan = models::assess(cfg, &hub, listed, None).await;
    if status {
        eprint!("\r\x1b[2K");
    }
    if let Some(e) = &plan.assess_error {
        eprintln!("note: could not judge the fit ({e}); showing sizes only");
    }
    if let Some(a) = &plan.assessment {
        let name = a.shape.name.clone().unwrap_or_else(|| a.shape.arch.clone());
        row("model", format!("{name} · {}", a.shape.summary()));
        row("chat template", models::template_summary(&a.shape.template));
        row(
            "this machine",
            format!(
                "{} ({} MiB kept free)",
                a.machine.about, cfg.local.gpu_headroom_mib
            ),
        );
    }
    let rec = plan.recommended;
    let width = plan
        .choices
        .iter()
        .map(|c| c.label.len())
        .max()
        .unwrap_or(4)
        .max(4);
    println!();
    println!("      {:<width$}  {:>9}  on this machine", "file", "size");
    for (i, c) in plan.choices.iter().enumerate() {
        let mark = if rec == Some(i) { '*' } else { ' ' };
        let fit = c
            .fit
            .as_ref()
            .map(models::fit_label)
            .unwrap_or_else(|| "?".into());
        println!(
            "  {mark}{:>2} {:<width$}  {:>9}  {fit}",
            i + 1,
            c.label,
            human_bytes(c.size)
        );
    }
    if rec.is_some() {
        println!("  (* recommended for this machine)");
    }
    println!();
    if args.list {
        return Ok(None);
    }

    let n = plan.choices.len();
    let interactive = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    let choice = if n == 1 || args.yes {
        Some(plan.choose(None)?)
    } else if interactive {
        ask_choice(rec, n)?
    } else {
        bail!(
            "{} has {} model files; pick one with `low local pull {}:<QUANT>`, or pass --yes \
             to take the recommended one",
            plan.repo,
            n,
            plan.repo
        );
    };
    let Some(i) = choice else {
        println!("nothing downloaded");
        return Ok(None);
    };
    let chosen = &plan.choices[i];
    if chosen
        .fit
        .as_ref()
        .is_some_and(|p| p.verdict == Verdict::NoFit)
    {
        eprintln!(
            "warning: {} is probably too big for this machine",
            chosen.label
        );
    }

    let mut bar: Option<Bar> = None;
    let got = models::download(paths, &hub, &plan, i, &mut |ev| match ev {
        PullProgress::File {
            index, parts, name, ..
        } => {
            let label = if parts > 1 {
                format!("{name} ({}/{parts})", index + 1)
            } else {
                name
            };
            bar = Some(Bar::new(label));
        }
        PullProgress::Checking { bytes } => {
            if let Some(b) = bar.as_mut() {
                b.update(Progress::Checking { bytes });
            }
        }
        PullProgress::Bytes { done, total } => {
            if let Some(b) = bar.as_mut() {
                b.update(Progress::Bytes { done, total });
            }
        }
        PullProgress::Saved { name, reused, .. } => {
            if let Some(b) = bar.take() {
                b.finish();
            }
            if reused {
                println!("  {name} was already downloaded");
            }
        }
    })
    .await;
    if let Some(b) = bar.take() {
        b.finish();
    }
    let pulled = got?;
    println!("saved {}", Paths::pretty(&pulled.path));
    if args.no_register {
        println!("  run:   low local run {}", pulled.path.display());
        return Ok(None);
    }
    let id = args
        .id
        .clone()
        .unwrap_or_else(|| pulled.suggested_id.clone());
    Ok(match models::register(paths, &id, &pulled) {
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
                models::entry_text(&id, &pulled)
            );
            None
        }
    })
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
    let found = models::downloads(paths);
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
