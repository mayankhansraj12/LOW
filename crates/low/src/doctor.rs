//! `low doctor`: what LOW can see on this machine ([`low_core::diagnostics::report`], the
//! same text the apps' "Copy diagnostics" copies), then the OS sandbox, checked again
//! (its probe battery runs every time), the last prompt-cache misses nothing explains, and
//! the MCP servers.

use low_core::config::{Config, Paths};
use low_core::mcp::Manager;
use low_core::secrets::Keys;
use low_types::SandboxState;
use std::process::ExitCode;

pub async fn run(paths: &Paths, cfg: &Config) -> anyhow::Result<ExitCode> {
    print!("{}", low_core::diagnostics::report(paths, cfg).await);
    print!("{}", shell(cfg));
    print!("{}", sandbox(paths, cfg).await);
    print!("{}", usage(paths, cfg));
    print!(
        "{}",
        cache_misses(&unknown_misses(&low_core::usage::Store::open(paths).dir()))
    );
    let manager = Manager::new(paths.clone(), Keys::new(paths));
    let cwd = std::env::current_dir().ok();
    let project = cwd
        .as_ref()
        .map(|c| (c.as_path(), low_core::trust::is_trusted(paths, c)));
    let servers = manager.servers(cfg, project);
    if servers.is_empty() {
        println!("mcp: no servers");
    }
    for s in servers {
        println!("mcp: {} · {:?} · {}", s.name, s.state, s.target);
    }
    Ok(ExitCode::SUCCESS)
}

/// `shell: Git Bash 2.47.1 · C:\Program Files\Git\bin\bash.exe`, and the shell
/// `[shell] windows` chose when it was not found.
fn shell(cfg: &Config) -> String {
    let spec = low_core::shell::ShellSpec::resolve(&cfg.shell);
    shell_line(&spec, spec.version().as_deref())
}

fn shell_line(spec: &low_core::shell::ShellSpec, version: Option<&str>) -> String {
    let info = spec.info();
    let mut out = format!("shell: {}", spec.name());
    if let Some(v) = version {
        out.push_str(&format!(" {v}"));
    }
    out.push_str(&format!(" · {}\n", info.path));
    if let Some(m) = spec.missing {
        let chosen = serde_json::to_value(m)
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_default();
        out.push_str(&format!(
            "  [shell] windows = \"{chosen}\" was not found; set [shell] path to where it is\n"
        ));
    }
    out
}

/// `sandbox: seatbelt · verified (14 probes) · network off`, each failing probe, and what
/// to do.
async fn sandbox(paths: &Paths, cfg: &Config) -> String {
    // Checked as if on, so the line says whether turning it on would work.
    let mut on = cfg.clone();
    on.sandbox.enabled = true;
    let s = low_core::sandbox::check(&on, paths).await;
    let mut out = format!(
        "sandbox: {}",
        allowlist_detail(&low_core::sandbox::summary(&s), &cfg.sandbox)
    );
    if !cfg.sandbox.enabled {
        out.push_str(" · off in config.toml ([sandbox] enabled = false)");
    }
    out.push('\n');
    // How the attached-file readers are held (checks once: at most one short process).
    out.push_str(&format!("readers: {}\n", low_attach::jail::describe()));
    if let Some(d) = &s.detail {
        out.push_str(&format!("  {d}\n"));
    }
    for p in s.probes.iter().filter(|p| !p.ok) {
        out.push_str(&format!(
            "  failed: {}{}\n",
            p.name,
            p.detail
                .as_deref()
                .map(|d| format!(" ({d})"))
                .unwrap_or_default()
        ));
    }
    if s.state != SandboxState::Verified
        && let Some(r) = &s.remedy
    {
        out.push_str(&format!("  {r}\n"));
    }
    out
}

/// The summary's `network allowlist` with what the allowlist takes:
/// `network allowlist (2 sets, 3 domains)`.
fn allowlist_detail(summary: &str, sb: &low_core::config::SandboxConfig) -> String {
    match summary.strip_suffix("network allowlist") {
        Some(head) => format!(
            "{head}{}",
            low_view::words::fill(
                low_view::words::NETWORK_ALLOWLIST,
                &[
                    ("sets", &sb.allow_sets.len().to_string()),
                    ("domains", &sb.allow_domains.len().to_string()),
                ],
            )
        ),
        None => summary.to_string(),
    }
}

/// `usage: <folder> · 1.2 MB in 3 months · 4,120 requests · prices as of 29 Nov 2026
/// (shipped with LOW)`, then the problems of the `[[prices]]` rows.
fn usage(paths: &Paths, cfg: &Config) -> String {
    use low_core::usage::Store;
    use low_view::{format, usage as words};
    let store = Store::open(paths);
    let dir = store.dir();
    let (mut bytes, mut months) = (0u64, 0u32);
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
        months += u32::from(
            e.file_name().to_string_lossy().ends_with(".jsonl") && e.file_name() != "prices.jsonl",
        );
    }
    let (book, problems) = low_core::pricing::PriceBook::load(cfg, paths);
    let mut out = format!("usage: {}", dir.display());
    if months == 0 {
        out.push_str(" · nothing recorded yet");
    } else {
        out.push_str(&format!(
            " · {} in {months} {}",
            format::bytes(bytes),
            if months == 1 { "month" } else { "months" }
        ));
        let all = low_types::UsageQuery {
            range: Some(low_types::UsageRange::All),
            ..Default::default()
        };
        match store.summary(&all, &book, &low_core::usage::today()) {
            Ok(s) => {
                out.push_str(&format!(" · {} requests", format::count(s.total.requests)));
                if let Some(n) = s.skipped {
                    out.push_str(&format!(" · {n} lines skipped"));
                }
                if !s.imported {
                    out.push_str(" · older sessions not read yet");
                }
            }
            Err(e) => out.push_str(&format!(" · cannot be read: {e}")),
        }
    }
    if !cfg.usage.record {
        out.push_str(" · off in config.toml ([usage] record = false)");
    }
    let info = book.info();
    if let Some(a) = &info.as_of {
        out.push_str(&format!(
            "\n  {}",
            words::prices_as_of(a, info.updated.as_deref(), &low_core::usage::today())
        ));
    }
    out.push('\n');
    for p in problems {
        out.push_str(&format!("  {p}\n"));
    }
    out
}

/// How many `unknown` cache misses `low doctor` lists.
const MISSES_SHOWN: usize = 10;

/// The last [`MISSES_SHOWN`] requests of the usage history in `dir` that read less from
/// the provider's cache than the one before them left there, with nothing LOW did to
/// explain it (`cache_miss: "unknown"`, plan-frontier 3.4.5), oldest first.
fn unknown_misses(dir: &std::path::Path) -> Vec<low_types::UsageRecord> {
    let mut months: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                n.ends_with(".jsonl") && n.as_bytes().first().is_some_and(u8::is_ascii_digit)
            })
        })
        .collect();
    months.sort();
    let mut out = Vec::new();
    // Newest month first, until there are enough.
    for month in months.iter().rev() {
        let Ok((records, _)) = low_core::usage::ledger::read_ledger(month) else {
            continue;
        };
        let mut found: Vec<_> = records
            .into_iter()
            .filter(|r| r.cache_miss == Some(low_types::CacheMiss::Unknown))
            .collect();
        found.append(&mut out);
        out = found;
        if out.len() >= MISSES_SHOWN {
            break;
        }
    }
    out.sort_by_key(|r| r.at_ms);
    let skip = out.len().saturating_sub(MISSES_SHOWN);
    out.split_off(skip)
}

/// `cache: no unknown misses`, or each one: `2026-11-28 · chatgpt/gpt-6-luna · session
/// 20261128-1934-xxwned #17 · read 0 of 43,703 expected`, and what to do.
fn cache_misses(misses: &[low_types::UsageRecord]) -> String {
    use low_view::format;
    if misses.is_empty() {
        return "cache: no unknown misses\n".to_string();
    }
    let mut out = format!(
        "cache: the last {} {} that read less than expected from the provider's cache, for no reason LOW knows of\n",
        misses.len(),
        if misses.len() == 1 {
            "request"
        } else {
            "requests"
        }
    );
    for r in misses {
        let session = r
            .session
            .as_ref()
            .map(|s| format!(" · session {} #{}", s.0, r.seq))
            .unwrap_or_default();
        out.push_str(&format!(
            "  {} · {}/{}{session} · read {} of {} expected\n",
            r.day,
            r.provider,
            r.model,
            format::count(r.usage.cache_read),
            format::count(r.cache_expect)
        ));
    }
    out.push_str(
        "  Nothing in LOW's requests changed before these; on the ChatGPT plan the server \
         side misses this way (docs/caching.md).\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::{Billing, CacheMiss, ModelRef, SessionId, Usage, UsageKind, UsageRecord};

    fn record(day: &str, at_ms: i64, seq: u32, miss: Option<CacheMiss>) -> UsageRecord {
        let m = ModelRef::new("chatgpt", "gpt-6-luna");
        UsageRecord {
            agent: None,
            at_ms,
            day: day.into(),
            session: Some(SessionId("s1".into())),
            seq,
            turn: Some(1),
            parent: None,
            project: "/p".into(),
            provider: m.provider,
            model: m.model,
            served: None,
            kind: UsageKind::Turn,
            billing: Billing::Plan,
            usage: Usage {
                input: 43_703,
                ..Default::default()
            },
            cost_usd: None,
            api_equiv_usd: None,
            price: None,
            wall_ms: 0,
            ttft_ms: None,
            retries: 0,
            requests: 1,
            approx: false,
            partial: false,
            cache_expect: 43_593,
            cache_miss: miss,
        }
    }

    #[test]
    fn the_doctor_lists_the_last_ten_unknown_misses_across_months() {
        let dir = std::env::temp_dir().join(format!(
            "low-doctor-misses-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(
            cache_misses(&unknown_misses(&dir)),
            "cache: no unknown misses\n"
        );
        let write = |month: &str, records: &[UsageRecord]| {
            let lines: String = records
                .iter()
                .map(|r| serde_json::to_string(r).unwrap() + "\n")
                .collect();
            std::fs::write(dir.join(format!("{month}.jsonl")), lines).unwrap();
        };
        // Eight unknown in October, with an expired one; five in November.
        let mut oct: Vec<UsageRecord> = (1..=8)
            .map(|i| record("2026-10-30", i, i as u32, Some(CacheMiss::Unknown)))
            .collect();
        oct.push(record("2026-10-31", 9, 9, Some(CacheMiss::Expired)));
        write("2026-10", &oct);
        let mut nov: Vec<UsageRecord> = (20..25)
            .map(|i| record("2026-11-28", i, i as u32, Some(CacheMiss::Unknown)))
            .collect();
        nov.push(record("2026-11-28", 30, 30, None));
        write("2026-11", &nov);
        std::fs::write(dir.join("prices.jsonl"), "not a record\n").unwrap();
        let found = unknown_misses(&dir);
        let seqs: Vec<u32> = found.iter().map(|r| r.seq).collect();
        assert_eq!(seqs, [4, 5, 6, 7, 8, 20, 21, 22, 23, 24]);
        let text = cache_misses(&found);
        assert!(
            text.starts_with("cache: the last 10 requests that read less"),
            "{text}"
        );
        assert!(
            text.contains(
                "  2026-11-28 · chatgpt/gpt-6-luna · session s1 #24 · read 0 of 43,593 expected\n"
            ),
            "{text}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_shell_line_names_the_shell_its_version_and_a_choice_not_found() {
        use low_core::config::ShellConfig;
        use low_core::shell::{ShellSpec, detect::FakeEnv};
        use low_types::ShellChoice;
        let mac =
            ShellSpec::resolve_in(&ShellConfig::default(), &FakeEnv::unix().file("/bin/bash"));
        assert_eq!(
            shell_line(&mac, Some("5.2.37")),
            "shell: bash 5.2.37 · /bin/bash\n"
        );
        let cfg = ShellConfig {
            windows: ShellChoice::Pwsh,
            ..ShellConfig::default()
        };
        let win = FakeEnv::windows().file(r"C:\Windows\System32\cmd.exe");
        let spec = ShellSpec::resolve_in(&cfg, &win);
        assert_eq!(
            shell_line(&spec, None),
            "shell: cmd · C:\\Windows\\System32\\cmd.exe\n  [shell] windows = \"pwsh\" was not found; set [shell] path to where it is\n"
        );
    }

    #[test]
    fn the_allowlist_says_how_many_sets_and_domains_it_takes() {
        let sb = low_core::config::SandboxConfig {
            allow_sets: vec!["rust".into(), "npm".into()],
            allow_domains: vec!["a.example".into(), "b.example".into(), "c.example".into()],
            ..Default::default()
        };
        assert_eq!(
            allowlist_detail("seatbelt · verified (14 probes) · network allowlist", &sb),
            "seatbelt · verified (14 probes) · network allowlist (2 sets, 3 domains)"
        );
        assert_eq!(
            allowlist_detail("seatbelt · verified (14 probes) · network off", &sb),
            "seatbelt · verified (14 probes) · network off"
        );
    }
}
