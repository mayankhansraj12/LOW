//! `low -p`: one prompt, streamed to stdout.

use crate::cli::{Cli, OutputFormat};
use futures_util::StreamExt;
use low_core::config::{Config, Paths};
use low_core::pricing::PriceBook;
use low_core::wiring::Target;
use low_providers::{CancellationToken, ChatRequest};
use low_types::{
    Billing, ContentBlock, Message, ModelRef, ProviderKind, ReasoningLevel, StopReason,
    StreamEvent, Usage, UsageKind, UsageRecord,
};
use serde_json::json;
use std::io::{IsTerminal, Write};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

/// What `low -p` without tools knows of its one request when it ends.
struct Ended {
    served: Option<String>,
    usage: Usage,
    wall_ms: u64,
    ttft_ms: Option<u64>,
    partial: bool,
}

/// The request as a `turn` record of no session, in `cwd`, priced by the model that
/// answered (a fixed rate first), with the rate it was priced at.
fn plain_record(
    cfg: &Config,
    book: &PriceBook,
    target: &Target,
    cwd: &str,
    end: Ended,
) -> (UsageRecord, Option<low_types::Rate>) {
    let model: ModelRef = target
        .label
        .parse()
        .unwrap_or_else(|_| ModelRef::new("local", target.model.clone()));
    let served = end.served.filter(|m| *m != target.model);
    let billing = match &target.pricing {
        Some(_) => Billing::Metered,
        None => low_core::pricing::billing(cfg, &model, target.kind),
    };
    let rate = match (billing, &target.pricing) {
        (Billing::Metered, Some(fixed)) => Some(fixed.clone()),
        (Billing::Metered, None) => {
            low_core::pricing::rate_for(book, cfg, &model, served.as_deref())
        }
        _ => None,
    };
    let cost_usd = rate.as_ref().and_then(|r| r.cost(&end.usage));
    let api_equiv_usd = match billing {
        Billing::Plan => book
            .api_equiv(&model.model, served.as_deref())
            .and_then(|r| r.cost(&end.usage)),
        _ => None,
    };
    let rate = rate.filter(|_| cost_usd.is_some());
    let at_ms = low_core::usage::now_ms();
    let r = UsageRecord {
        agent: None,
        at_ms,
        day: low_core::usage::day_of(at_ms),
        session: None,
        seq: 0,
        turn: None,
        parent: None,
        project: cwd.to_string(),
        provider: model.provider,
        model: model.model,
        served,
        kind: UsageKind::Turn,
        billing,
        partial: end.partial || end.usage.is_empty(),
        usage: end.usage,
        cost_usd,
        api_equiv_usd,
        price: rate.as_ref().map(|r| r.id.clone()),
        wall_ms: end.wall_ms,
        ttft_ms: end.ttft_ms,
        retries: 0,
        requests: 1,
        approx: false,
        cache_expect: 0,
        cache_miss: None,
    };
    (r, rate)
}

/// Write the request to the usage ledger (`[usage] record` decides), and its price to the
/// price journal.
fn record(cfg: &Config, paths: &Paths, target: &Target, end: Ended) {
    let (book, _) = PriceBook::load(cfg, paths);
    let cwd = std::env::current_dir()
        .map(|d| d.display().to_string())
        .unwrap_or_default();
    let (r, rate) = plain_record(cfg, &book, target, &cwd, end);
    let sink = low_core::usage::ledger_sink(paths, cfg);
    if let Some(rate) = &rate {
        let source = book.source_of(&rate.id);
        sink.price(&r.provider, &r.model, rate, source.as_deref());
    }
    sink.record(&r);
}

/// The output tokens a `-p` request asks for: `--max-tokens` as given, else the route's
/// default ([`low_core::wiring::default_output`]).
fn max_output(cli: &Cli, target: &Target) -> u32 {
    cli.max_tokens
        .unwrap_or_else(|| low_core::wiring::default_output(target.kind, &target.model))
}

pub async fn run_plain(
    cli: &Cli,
    cfg: &Config,
    paths: &Paths,
    target: Target,
    prompt: String,
) -> anyhow::Result<ExitCode> {
    let max_output = max_output(cli, &target);
    // `--attach`: staged and planned before the request, then expanded into it as the
    // engine would (plan-attachments 7.13).
    let (messages, attached) = if cli.attach.is_empty() {
        (
            vec![Message::user_text(prompt)],
            crate::attach_cmd::Attached::default(),
        )
    } else {
        let store = low_core::attach::Store::open(paths, &cfg.attachments);
        let limits = target.provider.input_limits(&target.model, None);
        let room = low_types::Room {
            model: target.model.clone(),
            free_tokens: target.window.saturating_sub(max_output),
            bytes_per_token: 4.0,
            read_tps: target.read_tps,
            input_usd_per_mtok: target.pricing.as_ref().map(|r| r.input),
            files_bytes: 0,
            files_room: limits.files_room,
        };
        let cwd = std::env::current_dir()?;
        let attached =
            match crate::attach_cmd::stage_all(&store, &cli.attach, &cwd, &limits, &room).await {
                Ok(a) => a,
                Err(why) => {
                    eprintln!("{why}");
                    return Ok(ExitCode::from(2));
                }
            };
        let mut content: Vec<ContentBlock> = attached
            .blocks
            .iter()
            .cloned()
            .map(ContentBlock::File)
            .collect();
        content.push(ContentBlock::Text { text: prompt });
        let item = low_types::TranscriptItem {
            id: low_types::ItemId(1),
            epoch: 0,
            turn: 1,
            origin: low_types::Origin::User,
            message: Message::new(low_types::Role::User, content),
            tokens: Default::default(),
            shown: Default::default(),
        };
        let messages = low_core::attach::expand(&[item], &limits, &target.model, &store).await;
        (messages, attached)
    };
    let mut req = ChatRequest::simple(target.model.clone(), messages);
    if let Some(s) = &cli.system {
        req.system = Arc::from(s.as_str());
    }
    req.max_output = max_output;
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

    let begun = Instant::now();
    let mut stream = target.provider.stream(req, cancel.clone()).await?;
    // From here the request is billed: it is recorded however it ends.
    let mut served: Option<String> = None;
    let mut counted = Usage::default();
    let mut ttft_ms: Option<u64> = None;
    let cut = |served: Option<String>, usage: Usage, ttft_ms: Option<u64>| Ended {
        served,
        usage,
        wall_ms: begun.elapsed().as_millis() as u64,
        ttft_ms,
        partial: true,
    };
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
                record(cfg, paths, &target, cut(served, counted, ttft_ms));
                eprintln!("\ninterrupted");
                return Ok(ExitCode::from(130));
            }
            Err(e) => {
                record(cfg, paths, &target, cut(served, counted, ttft_ms));
                return Err(e.into());
            }
        };
        if cli.output_format == OutputFormat::StreamJson {
            writeln!(stdout, "{}", serde_json::to_string(&ev)?)?;
            stdout.flush()?;
        }
        match &ev {
            StreamEvent::Started { model, .. } => served = Some(model.clone()),
            StreamEvent::PromptUsage { usage } => counted = usage.clone(),
            StreamEvent::BlockStart { .. } => {
                ttft_ms.get_or_insert(begun.elapsed().as_millis() as u64);
            }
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
                eprintln!("\n(the model asked for the tool `{name}`, but --no-tools runs none)");
            }
            _ => {}
        }
    }
    if showed_progress {
        eprint!("\r\x1b[K");
    }

    let Some((stop, usage, timings)) = finish else {
        record(cfg, paths, &target, cut(served, counted, ttft_ms));
        anyhow::bail!("stream ended without a finish event");
    };
    let end = Ended {
        served,
        usage: usage.clone(),
        wall_ms: begun.elapsed().as_millis() as u64,
        ttft_ms,
        partial: false,
    };
    record(cfg, paths, &target, end);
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
            let mut out = json!({
                "result": text,
                "thinking": thinking,
                "model": target.label,
                "stop_reason": stop.label(),
                "usage": usage,
                "timings": timings,
                "is_error": false,
            });
            if !attached.is_empty() {
                out["files"] = attached.json();
            }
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
                "input {} tok in {:.1}s ({tps:.0}/s)",
                t.prompt_n,
                t.prompt_ms / 1000.0
            ),
            None => format!("input {} tok", t.prompt_n),
        };
        parts.push(if t.cache_n > 0 {
            format!("{read}, {} cached", t.cache_n)
        } else {
            read
        });
        if let Some(g) = t.gen_tps() {
            parts.push(format!("output {} tok at {g:.1}/s", t.predicted_n));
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

#[cfg(test)]
mod tests {
    use super::*;
    use low_providers::mock::MockProvider;

    fn target(label: &str, kind: ProviderKind, pricing: Option<low_types::Rate>) -> Target {
        Target {
            provider: Arc::new(MockProvider::new([])),
            model: label.split_once('/').unwrap().1.to_string(),
            kind,
            label: label.into(),
            thinking: None,
            sampling: Default::default(),
            window: 32_768,
            read_tps: None,
            server: None,
            owned_server: None,
            pricing,
        }
    }

    #[test]
    fn max_tokens_is_honoured_as_given_else_the_routes_default() {
        use clap::Parser;
        let claude = target("anthropic/claude-sonnet-4-5", ProviderKind::Anthropic, None);
        let other = target("mock/mock-model", ProviderKind::Mock, None);
        let plain = Cli::parse_from(["low"]);
        assert_eq!(max_output(&plain, &claude), low_core::wiring::CLAUDE_OUTPUT);
        assert_eq!(max_output(&plain, &other), low_core::wiring::DEFAULT_OUTPUT);
        let asked = Cli::parse_from(["low", "--max-tokens", "8192"]);
        assert_eq!(max_output(&asked, &claude), 8192);
        assert_eq!(max_output(&asked, &other), 8192);
    }

    fn ended(usage: Usage) -> Ended {
        Ended {
            served: None,
            usage,
            wall_ms: 900,
            ttft_ms: Some(120),
            partial: false,
        }
    }

    #[test]
    fn a_plain_request_is_a_turn_of_no_session_in_its_folder() {
        let book = PriceBook::shipped();
        let usage = Usage {
            input: 1_000_000,
            output: 0,
            ..Default::default()
        };
        let t = target(
            "mock/mock-model",
            ProviderKind::Mock,
            Some(low_core::pricing::fixed(2.0, 4.0)),
        );
        let (r, rate) = plain_record(&Config::default(), book, &t, "/work/api", ended(usage));
        assert_eq!(
            (r.kind, r.session, r.seq, r.turn),
            (UsageKind::Turn, None, 0, None)
        );
        assert_eq!(r.project, "/work/api");
        assert_eq!(
            (r.provider.as_str(), r.model.as_str()),
            ("mock", "mock-model")
        );
        assert_eq!(r.billing, Billing::Metered);
        assert!((r.cost_usd.unwrap() - 2.0).abs() < 1e-9);
        assert_eq!(r.price, rate.map(|r| r.id));
        assert_eq!((r.wall_ms, r.ttft_ms, r.requests), (900, Some(120), 1));
        assert!(!r.partial);
    }

    #[test]
    fn a_shipped_price_applies_by_the_served_model_and_a_local_model_has_none() {
        let book = PriceBook::shipped();
        let usage = Usage {
            input: 1_000_000,
            output: 0,
            ..Default::default()
        };
        let t = target("anthropic/claude-sonnet-5-5", ProviderKind::Anthropic, None);
        let mut end = ended(usage.clone());
        end.served = Some("claude-opus-5-5".into());
        let (r, rate) = plain_record(&Config::default(), book, &t, "/w", end);
        assert_eq!(r.served.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(r.price.as_deref(), Some("shipped:2026-11-29:434e229b"));
        assert!((r.cost_usd.unwrap() - 4.0).abs() < 1e-9, "opus input");
        assert!(rate.is_some());

        let t = target("local/bonsai", ProviderKind::LlamaServer, None);
        let (r, rate) = plain_record(&Config::default(), book, &t, "/w", ended(Usage::default()));
        assert_eq!((r.billing, r.cost_usd, rate), (Billing::Local, None, None));
        assert!(r.partial, "no usage reported");
    }
}
