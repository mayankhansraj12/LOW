//! The other pages' effects against a real host: MCP servers (the list with each server's
//! log, a server off, its tools asked for, its key), Usage (the summary, the records, an
//! export, the prices, and "Check for latest prices" in a build with no address),
//! Projects with Allow everything, the sandbox's check, skills, a theme, and the dialogs
//! the terminal answers as cancelled.

mod support;

use low_types::{ExportFormat, ExportWhat, ProjectFlags, UsageQuery, UsageRecordsQuery};
use low_view::app::mcp::{McpEffect, McpOutcome};
use low_view::app::permissions::{PermissionsEffect, PermissionsOutcome};
use low_view::app::settings::{SettingsEffect, SettingsOutcome};
use low_view::app::usage::{UsageEffect, UsageOutcome};
use low_view::app::{ApiKey, Effect, HostChange, Outcome, TerminalEffect, TerminalOutcome};
use support::{Home, folder, start};

#[tokio::test(flavor = "multi_thread")]
async fn mcp_servers_are_listed_turned_off_refreshed_and_given_a_key() {
    let home = Home::new("mcp");
    home.config(
        "[mcp.servers.echo]\ncommand = \"sh\"\nargs = [\"-c\", \"echo hello-from-echo >&2; exit 3\"]\n",
    );
    let (fx, sunk) = start(home.host_config(), None);
    let mcp = |o: Outcome| match o {
        Outcome::Mcp(m) => m,
        other => panic!("an MCP outcome, not {other:?}"),
    };

    fx.run(Effect::Mcp(McpEffect::List { project: None }));
    let McpOutcome::Listed(Ok(servers)) = mcp(sunk.outcome()) else {
        panic!("the list");
    };
    let echo = servers.iter().find(|s| s.name == "echo").expect("echo");
    assert!(echo.enabled);

    // Its tools asked for: the server ends at once, and what it said is its log.
    fx.run(Effect::Mcp(McpEffect::Refresh {
        server: "echo".into(),
        project: None,
    }));
    let o = mcp(sunk.outcome());
    assert!(
        matches!(&o, McpOutcome::Refreshed { server, result: Err(_) } if server == "echo"),
        "{o:?}"
    );
    fx.run(Effect::Mcp(McpEffect::List { project: None }));
    let McpOutcome::Listed(Ok(servers)) = mcp(sunk.outcome()) else {
        panic!("the list");
    };
    let echo = servers.iter().find(|s| s.name == "echo").unwrap();
    assert!(echo.error.is_some(), "{echo:?}");
    assert!(
        echo.log.iter().any(|l| l.contains("hello-from-echo")),
        "the log: {:?}",
        echo.log
    );

    fx.run(Effect::Mcp(McpEffect::SetKey {
        server: "echo".into(),
        project: None,
        key: Some(ApiKey::new("mcp-secret-7")),
    }));
    let o = mcp(sunk.outcome());
    assert!(
        matches!(o, McpOutcome::Done { result: Ok(()), .. }),
        "{o:?}"
    );
    assert!(!home.read_config().contains("mcp-secret-7"));

    fx.run(Effect::Mcp(McpEffect::SetEnabled {
        server: "echo".into(),
        project: None,
        on: false,
    }));
    let o = mcp(sunk.outcome());
    assert!(
        matches!(o, McpOutcome::Done { result: Ok(()), .. }),
        "{o:?}"
    );
    assert!(home.read_config().contains("enabled = false"));
    let seen = sunk.seen.lock().unwrap();
    assert!(seen.iter().all(|a| !a.contains("mcp-secret-7")));
}

#[tokio::test(flavor = "multi_thread")]
async fn usage_is_read_exported_and_priced() {
    let home = Home::new("usage");
    let (fx, sunk) = start(home.host_config(), None);
    let usage = |o: Outcome| match o {
        Outcome::Usage(u) => u,
        other => panic!("a usage outcome, not {other:?}"),
    };
    fx.run(Effect::Usage(UsageEffect::Summary(UsageQuery::default())));
    assert!(matches!(
        usage(sunk.outcome()),
        UsageOutcome::Summary(Ok(_))
    ));
    fx.run(Effect::Usage(UsageEffect::Records(
        UsageRecordsQuery::default(),
    )));
    assert!(matches!(
        usage(sunk.outcome()),
        UsageOutcome::Records(Ok(_))
    ));
    fx.run(Effect::Usage(UsageEffect::Prices));
    let UsageOutcome::Prices(Ok(prices)) = usage(sunk.outcome()) else {
        panic!("the prices");
    };
    // This build has no address to ask: the host's own words, as the apps say them.
    fx.run(Effect::Usage(UsageEffect::UpdatePrices));
    let UsageOutcome::PricesUpdated(Err(said)) = usage(sunk.outcome()) else {
        panic!("no prices address");
    };
    assert!(!prices.can_update);
    assert!(!said.is_empty());

    let file = home.dir.join("usage.csv");
    fx.run(Effect::Usage(UsageEffect::Export {
        query: UsageQuery::default(),
        what: ExportWhat::Rows,
        format: ExportFormat::Csv,
        path: file.display().to_string(),
    }));
    let o = usage(sunk.outcome());
    assert!(matches!(o, UsageOutcome::Exported(Ok(_))), "{o:?}");
    assert!(file.is_file());

    fx.run(Effect::Usage(UsageEffect::PickExport {
        what: ExportWhat::Records,
        format: ExportFormat::Json,
        name: "usage.json".into(),
    }));
    assert!(matches!(
        usage(sunk.outcome()),
        UsageOutcome::ExportPicked { path: None, .. }
    ));
    fx.run(Effect::Usage(UsageEffect::OpenConfig));
    assert!(matches!(usage(sunk.outcome()), UsageOutcome::Reveal(_)));
}

#[tokio::test(flavor = "multi_thread")]
async fn projects_allow_everything_sandbox_skills_and_a_theme() {
    let home = Home::new("projects");
    let api = folder(&home.dir, "api");
    let (fx, sunk) = start(home.host_config(), Some(api.clone()));

    fx.run(Effect::AddProject(api.clone()));
    let Outcome::ProjectAdded(Ok(p)) = sunk.outcome() else {
        panic!("added");
    };
    fx.run(Effect::LoadProjects);
    let Outcome::Projects(list) = sunk.outcome() else {
        panic!("the projects");
    };
    assert!(list.iter().any(|q| q.id == p.id));

    // Allow everything, confirmed and forgotten.
    fx.run(Effect::Permissions(PermissionsEffect::Info {
        project: p.id.clone(),
    }));
    assert!(matches!(
        sunk.outcome(),
        Outcome::Permissions(PermissionsOutcome::Info { result: Ok(_), .. })
    ));
    fx.run(Effect::Permissions(PermissionsEffect::Ack {
        project: p.id.clone(),
    }));
    assert!(matches!(
        sunk.outcome(),
        Outcome::Permissions(PermissionsOutcome::Acked { result: Ok(()), .. })
    ));
    fx.run(Effect::Terminal(TerminalEffect::Acks));
    assert!(matches!(
        sunk.outcome(),
        Outcome::Terminal(TerminalOutcome::Acks(1))
    ));
    fx.run(Effect::Permissions(PermissionsEffect::Forget));
    assert!(matches!(
        sunk.outcome(),
        Outcome::Permissions(PermissionsOutcome::Forgot(Ok(())))
    ));

    // A name, then removed.
    fx.run(Effect::Settings(SettingsEffect::UpdateProject {
        id: p.id.clone(),
        flags: ProjectFlags {
            pinned: Some(true),
            ..Default::default()
        },
    }));
    fx.run(Effect::RemoveProject(p.id.clone()));
    let o = sunk.outcome();
    assert!(
        matches!(
            &o,
            Outcome::Changed {
                what: HostChange::Remove,
                result: Ok(()),
                ..
            }
        ),
        "{o:?}"
    );

    fx.run(Effect::Settings(SettingsEffect::CheckSandbox));
    let o = sunk.outcome();
    assert!(
        matches!(&o, Outcome::Settings(SettingsOutcome::Sandbox(_))),
        "{o:?}"
    );
    assert!(matches!(
        fx.run(Effect::LoadSkills(None)),
        Some(Outcome::Skills { project: None, .. })
    ));

    fx.run(Effect::Settings(SettingsEffect::Prefs {
        theme: Some("low-light".into()),
        show_thinking: None,
    }));
    assert!(matches!(
        sunk.outcome(),
        Outcome::Settings(SettingsOutcome::Prefs(Ok(())))
    ));
    fx.run(Effect::Settings(SettingsEffect::Load));
    let Outcome::Settings(SettingsOutcome::Loaded(l)) = sunk.outcome() else {
        panic!("loaded");
    };
    if std::env::var_os("NO_COLOR").is_none() {
        assert_eq!(l.theme, "low-light");
    }

    // No dialogs in the terminal: as cancelled.
    assert!(matches!(
        fx.run(Effect::PickFolder),
        Some(Outcome::FolderPicked(None))
    ));
    assert!(matches!(
        fx.run(Effect::Settings(SettingsEffect::PickProgram)),
        Some(Outcome::Settings(SettingsOutcome::ProgramPicked(None)))
    ));
}
