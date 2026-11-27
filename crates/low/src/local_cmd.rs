//! `low local ...`

use crate::cli::LocalCmd;
use anyhow::bail;
use low_core::config::{Config, Paths};
use low_core::local::{self, FitOverrides};
use low_local::fit::Verdict;
use low_local::shape::{KvType, LayerKind, ModelShape};
use low_local::{MIB, gguf, human_bytes};
use low_types::ServerEvent;
use std::io::Write;
use std::process::ExitCode;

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
    let t = &s.template;
    if t.present {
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
        row(
            "chat template",
            if feats.is_empty() {
                "plain".into()
            } else {
                feats.join(" · ")
            },
        );
    } else {
        row("chat template", "none (tool calls unlikely to work)");
    }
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
    let args = p.plan.server_args(&p.model.path, Some(&p.probe));
    row(
        "command",
        format!("{} {}", p.probe.path.display(), args.join(" ")),
    );
}
