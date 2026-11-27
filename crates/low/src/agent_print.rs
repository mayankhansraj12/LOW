//! `low -p` through the agent engine (tools, permissions, context management).

use crate::cli::{Cli, OutputFormat};
use crate::wiring::Target;
use anyhow::bail;
use low_core::config::{Config, Paths};
use low_core::engine::{self, EngineConfig};
use low_types::{Event, Level, ModelRef, Op, Origin, PermissionMode, StopReason, TurnStats};
use serde_json::json;
use std::io::{IsTerminal, Read, Write};
use std::process::ExitCode;

const DIM: &str = "\x1b[2m";
const RESET: &str = "\x1b[0m";

/// Whether stdin has data (or EOF) to read without blocking forever.
/// Regular files are read; pipes and sockets are read only if they deliver data or close
/// within a short wait, so a stdin that stays open but empty (cron, CI, IDE tasks) can't hang.
fn stdin_ready() -> bool {
    #[cfg(unix)]
    unsafe {
        let mut st: libc::stat = std::mem::zeroed();
        if libc::fstat(0, &mut st) != 0 {
            return false;
        }
        let kind = st.st_mode & libc::S_IFMT;
        if kind == libc::S_IFREG || kind == libc::S_IFCHR {
            return true;
        }
        let mut pfd = libc::pollfd {
            fd: 0,
            events: libc::POLLIN,
            revents: 0,
        };
        let n = libc::poll(&mut pfd, 1, 200);
        n > 0 && (pfd.revents & (libc::POLLIN | libc::POLLHUP)) != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Read piped stdin (if any) and append it to the prompt.
pub fn with_stdin(prompt: String) -> anyhow::Result<String> {
    if std::io::stdin().is_terminal() || !stdin_ready() {
        return Ok(prompt);
    }
    let mut piped = String::new();
    std::io::stdin().read_to_string(&mut piped)?;
    Ok(if piped.trim().is_empty() {
        prompt
    } else {
        format!("{prompt}\n\n{}", piped.trim_end())
    })
}

pub fn engine_config(
    cli: &Cli,
    cfg: &Config,
    paths: &Paths,
    target: &Target,
    headless: bool,
    resume: Option<low_core::session::LoadedSession>,
) -> anyhow::Result<EngineConfig> {
    let mut config = cfg.clone();
    config.permissions.allow.extend(cli.allow.iter().cloned());
    let mode = cli.mode.unwrap_or(config.permissions.default_mode);
    if mode == PermissionMode::Auto && !cli.dangerously_auto {
        bail!("auto mode needs --dangerously-auto (LOW has no OS sandbox yet)");
    }
    let model_ref: ModelRef = target
        .label
        .parse()
        .unwrap_or_else(|_| ModelRef::new("local", target.model.clone()));
    Ok(EngineConfig {
        provider: target.provider.clone(),
        model: target.model.clone(),
        model_ref,
        kind: target.kind,
        window: target.window,
        max_output: cli.max_tokens,
        thinking: target.thinking.clone(),
        sampling: target.sampling.clone(),
        reasoning: cli.effort,
        mode,
        auto_allowed: cli.dangerously_auto,
        cwd: std::env::current_dir()?,
        config,
        paths: paths.clone(),
        headless,
        max_steps: cli.max_steps,
        read_tps: target.read_tps,
        strict_history: target.kind == low_types::ProviderKind::Anthropic,
        system_extra: cli.system.clone(),
        server: target.server.clone(),
        resume,
        pricing: target.pricing.clone(),
    })
}

fn stats_line(label: &str, s: &TurnStats) -> String {
    let mut parts = vec![
        label.to_string(),
        format!(
            "{} request{}",
            s.requests,
            if s.requests == 1 { "" } else { "s" }
        ),
    ];
    parts.push(format!(
        "read {} tok ({} cached) in {:.1}s",
        s.usage.prompt_total(),
        s.usage.cache_read,
        s.read_ms / 1000.0
    ));
    if s.gen_ms > 0.0 {
        parts.push(format!(
            "wrote {} tok at {:.1}/s",
            s.usage.output,
            s.usage.output as f64 / (s.gen_ms / 1000.0)
        ));
    }
    if s.tool_ms > 0 {
        parts.push(format!("tools {:.1}s", s.tool_ms as f64 / 1000.0));
    }
    parts.push(format!("{:.1}s total", s.wall_ms as f64 / 1000.0));
    parts.join(" · ")
}

pub async fn run(
    cli: &Cli,
    cfg: &Config,
    paths: &Paths,
    target: Target,
    prompt: String,
    resume: Option<low_core::session::LoadedSession>,
) -> anyhow::Result<ExitCode> {
    let ec = engine_config(cli, cfg, paths, &target, true, resume)?;
    let handle = engine::spawn(ec);
    let Some((snapshot, mut rx)) = handle.attach().await else {
        bail!("the engine stopped unexpectedly")
    };
    {
        let h = handle.clone();
        tokio::spawn(async move {
            if tokio::signal::ctrl_c().await.is_ok() {
                h.send(Op::Interrupt);
                if tokio::signal::ctrl_c().await.is_ok() {
                    std::process::exit(130);
                }
            }
        });
    }
    handle.send(Op::UserMessage { text: prompt });

    let tty = std::io::stderr().is_terminal();
    let (dim, reset) = if tty { (DIM, RESET) } else { ("", "") };
    let fmt = cli.output_format;
    let mut out = std::io::stdout().lock();
    let mut last_text = String::new();
    let mut progress_shown = false;
    let mut needs_permission = 0u32;
    let mut at_line_start = true;
    let mut finished: Option<(StopReason, TurnStats)> = None;
    while let Some(ev) = rx.recv().await {
        if fmt == OutputFormat::StreamJson {
            writeln!(out, "{}", serde_json::to_string(&ev)?)?;
            out.flush()?;
        }
        let clear = |shown: &mut bool| {
            if *shown {
                eprint!("\r\x1b[K");
                *shown = false;
            }
        };
        match &ev {
            Event::ReadProgress(p) if fmt == OutputFormat::Text && tty && p.total > 0 => {
                eprint!(
                    "\r{dim}reading {}/{} tokens ({} cached){reset}\x1b[K",
                    p.processed, p.total, p.cached
                );
                progress_shown = true;
            }
            Event::TextDelta { text, .. } => {
                clear(&mut progress_shown);
                if fmt == OutputFormat::Text {
                    write!(out, "{text}")?;
                    out.flush()?;
                    at_line_start = text.ends_with('\n');
                }
            }
            Event::ThinkingDelta { text, .. } if fmt == OutputFormat::Text && cli.show_thinking => {
                clear(&mut progress_shown);
                eprint!("{dim}{text}{reset}");
            }
            Event::ToolStarted { title, .. } if fmt == OutputFormat::Text => {
                clear(&mut progress_shown);
                if !at_line_start {
                    writeln!(out)?;
                    at_line_start = true;
                }
                eprintln!("{dim}› {title}{reset}");
            }
            Event::ToolFinished { summary, .. } => {
                if summary.detail.as_deref() == Some("needs permission") {
                    needs_permission += 1;
                }
                if fmt == OutputFormat::Text {
                    let mark = if summary.ok { "✓" } else { "✗" };
                    let detail = summary.detail.clone().unwrap_or_default();
                    eprintln!(
                        "{dim}  {mark} {detail}{}{} · {:.1}s{reset}",
                        if summary.tokens > 0 {
                            format!(" · {} tok", summary.tokens)
                        } else {
                            String::new()
                        },
                        if summary.spilled.is_some() {
                            " · capped"
                        } else {
                            ""
                        },
                        summary.elapsed_ms as f64 / 1000.0
                    );
                }
            }
            Event::Notice { level, text } if fmt == OutputFormat::Text => {
                clear(&mut progress_shown);
                let tag = match level {
                    Level::Info => "",
                    Level::Warn => "warning: ",
                    Level::Error => "error: ",
                };
                eprintln!("{dim}{tag}{text}{reset}");
            }
            Event::ItemCommitted(item) if item.origin == Origin::Assistant => {
                let t = item.message.text();
                if !t.trim().is_empty() {
                    last_text = t;
                }
            }
            Event::TurnFinished { reason, stats } => {
                finished = Some((reason.clone(), stats.clone()));
                break;
            }
            _ => {}
        }
    }
    clear_progress(progress_shown);
    handle.send(Op::Shutdown);
    let Some((reason, stats)) = finished else {
        bail!("the engine stopped before finishing the turn")
    };
    match fmt {
        OutputFormat::Text => {
            if !at_line_start {
                writeln!(out)?;
            }
            if tty {
                eprintln!("{dim}{}{reset}", stats_line(&target.label, &stats));
            }
        }
        OutputFormat::Json => {
            let v = json!({
                "result": last_text,
                "session_id": snapshot.session.id,
                "model": target.label,
                "stop_reason": reason.label(),
                "num_requests": stats.requests,
                "usage": stats.usage,
                "timings": stats.timings,
                "duration_ms": stats.wall_ms,
                "permission_denials": needs_permission,
                "is_error": matches!(reason, StopReason::Other { .. } | StopReason::ContextOverflow),
            });
            writeln!(out, "{}", serde_json::to_string_pretty(&v)?)?;
        }
        OutputFormat::StreamJson => {}
    }
    Ok(match reason {
        StopReason::Interrupted => ExitCode::from(130),
        StopReason::Other { .. } | StopReason::ContextOverflow => ExitCode::from(1),
        _ if needs_permission > 0 => ExitCode::from(2),
        _ => ExitCode::SUCCESS,
    })
}

fn clear_progress(shown: bool) {
    if shown {
        eprint!("\r\x1b[K");
    }
}
