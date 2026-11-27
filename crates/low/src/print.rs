//! `low -p`: one prompt, streamed to stdout.

use crate::cli::{Cli, OutputFormat};
use futures_util::StreamExt;
use low_core::wiring::Target;
use low_providers::{CancellationToken, ChatRequest};
use low_types::{ContentBlock, Message, ProviderKind, ReasoningLevel, StopReason, StreamEvent};
use serde_json::json;
use std::io::{IsTerminal, Write};
use std::process::ExitCode;
use std::sync::Arc;

pub async fn run_plain(cli: &Cli, target: Target, prompt: String) -> anyhow::Result<ExitCode> {
    let mut req = ChatRequest::simple(target.model.clone(), vec![Message::user_text(prompt)]);
    if let Some(s) = &cli.system {
        req.system = Arc::from(s.as_str());
    }
    req.max_output = cli.max_tokens;
    req.reasoning.level = cli.effort;
    if target.kind == ProviderKind::LlamaServer {
        if let Some(kw) = low_core::engine::template_kwargs(target.thinking.as_ref(), cli.effort) {
            req.extra
                .insert("chat_template_kwargs".into(), serde_json::Value::Object(kw));
        }
        let thinking_off = cli.effort == Some(ReasoningLevel::Off);
        req.sampling = if thinking_off {
            target.sampling.plain.clone()
        } else {
            target.sampling.thinking.clone()
        };
    }

    let cancel = CancellationToken::new();
    {
        let cancel = cancel.clone();
        tokio::spawn(async move {
            if tokio::signal::ctrl_c().await.is_ok() {
                cancel.cancel();
            }
        });
    }

    let mut stream = target.provider.stream(req, cancel.clone()).await?;
    let tty_err = std::io::stderr().is_terminal();
    let mut stdout = std::io::stdout().lock();
    let mut text = String::new();
    let mut thinking = String::new();
    let mut showed_progress = false;
    let mut in_thinking = false;
    let mut finish = None;

    while let Some(ev) = stream.next().await {
        let ev = match ev {
            Ok(ev) => ev,
            Err(low_providers::ProviderError::Cancelled) => {
                eprintln!("\ninterrupted");
                return Ok(ExitCode::from(130));
            }
            Err(e) => return Err(e.into()),
        };
        if cli.output_format == OutputFormat::StreamJson {
            writeln!(stdout, "{}", serde_json::to_string(&ev)?)?;
            stdout.flush()?;
        }
        match &ev {
            StreamEvent::ReadProgress {
                processed,
                total,
                cached,
                ..
            } => {
                if tty_err && cli.output_format == OutputFormat::Text && *total > 0 {
                    eprint!(
                        "\r\x1b[2mreading {processed}/{total} tokens ({cached} cached)\x1b[0m\x1b[K"
                    );
                    showed_progress = true;
                }
            }
            StreamEvent::ThinkingDelta { text: t, .. } => {
                thinking.push_str(t);
                if cli.show_thinking && cli.output_format == OutputFormat::Text {
                    if showed_progress {
                        eprint!("\r\x1b[K");
                        showed_progress = false;
                    }
                    if !in_thinking {
                        in_thinking = true;
                    }
                    eprint!("\x1b[2m{t}\x1b[0m");
                }
            }
            StreamEvent::TextDelta { text: t, .. } => {
                if showed_progress {
                    eprint!("\r\x1b[K");
                    showed_progress = false;
                }
                if in_thinking {
                    eprintln!();
                    in_thinking = false;
                }
                text.push_str(t);
                if cli.output_format == OutputFormat::Text {
                    write!(stdout, "{t}")?;
                    stdout.flush()?;
                }
            }
            StreamEvent::Finished {
                stop,
                usage,
                timings,
                ..
            } => {
                finish = Some((stop.clone(), usage.clone(), timings.clone()));
            }
            StreamEvent::BlockStop {
                block: ContentBlock::ToolUse { name, .. },
                ..
            } => {
                eprintln!(
                    "\n(model asked for tool `{name}`; tools run in the agent loop, not in -p yet)"
                );
            }
            _ => {}
        }
    }
    if showed_progress {
        eprint!("\r\x1b[K");
    }

    let (stop, usage, timings) =
        finish.ok_or_else(|| anyhow::anyhow!("stream ended without a finish event"))?;
    match cli.output_format {
        OutputFormat::Text => {
            if !text.ends_with('\n') {
                writeln!(stdout)?;
            }
            if tty_err {
                eprintln!(
                    "\x1b[2m{}\x1b[0m",
                    stats_line(&target.label, &usage, timings.as_ref())
                );
            }
        }
        OutputFormat::Json => {
            let out = json!({
                "result": text,
                "thinking": thinking,
                "model": target.label,
                "stop_reason": stop.label(),
                "usage": usage,
                "timings": timings,
                "is_error": false,
            });
            writeln!(stdout, "{}", serde_json::to_string_pretty(&out)?)?;
        }
        OutputFormat::StreamJson => {}
    }
    Ok(match stop {
        StopReason::Refusal { .. } => ExitCode::from(3),
        _ => ExitCode::SUCCESS,
    })
}

pub fn stats_line(
    label: &str,
    usage: &low_types::Usage,
    timings: Option<&low_types::Timings>,
) -> String {
    let mut parts = vec![label.to_string()];
    if let Some(t) = timings {
        let read = match t.read_tps() {
            Some(tps) => format!(
                "read {} tok in {:.1}s ({tps:.0}/s)",
                t.prompt_n,
                t.prompt_ms / 1000.0
            ),
            None => format!("read {} tok", t.prompt_n),
        };
        parts.push(if t.cache_n > 0 {
            format!("{read}, {} cached", t.cache_n)
        } else {
            read
        });
        if let Some(g) = t.gen_tps() {
            parts.push(format!("wrote {} tok at {g:.1}/s", t.predicted_n));
        }
    } else {
        parts.push(format!(
            "{} in / {} out tokens",
            usage.prompt_total(),
            usage.output
        ));
    }
    parts.join(" · ")
}
