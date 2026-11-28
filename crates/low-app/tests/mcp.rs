//! Settings › MCP servers in the egui app: the page lists the host's servers, and Refresh
//! tools, the Enabled toggle and Set key… reach the host. One test drives the page through
//! its accessibility tree over a stand-in host; the other runs the effects through the real
//! host against a fake MCP server on 127.0.0.1. Run with
//! `cargo test -p low-app --no-default-features`.

use egui::accesskit::Role;
use egui::{Key, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use low_app::ui::UiCache;
use low_app::ui::pages::settings::settings_page;
use low_app::ui::theme::{self, Look};
use low_types::{McpCounts, McpKeySource, McpProfile, McpServerInfo, McpState, McpToolInfo};
use low_view::app::mcp::{McpAction, McpEffect, McpOutcome};
use low_view::app::settings::{Section, SettingsAction};
use low_view::app::{AppAction, AppModel, Effect, Outcome, UiAction};

struct Page {
    model: AppModel,
    cache: UiCache,
    effects: Vec<McpEffect>,
}

impl Page {
    fn frame(&mut self, ui: &mut egui::Ui) {
        let mut out = Vec::new();
        settings_page(ui, &self.model, &mut self.cache, &mut out);
        for a in out {
            let fx = self.model.apply(AppAction::Ui(a));
            self.run(fx);
        }
    }

    /// Answer as the host would.
    fn run(&mut self, fx: Vec<Effect>) {
        for e in fx {
            let Effect::Mcp(e) = e else { continue };
            self.effects.push(e.clone());
            let o = match e {
                McpEffect::List { .. } => McpOutcome::Listed(Ok(servers())),
                McpEffect::Refresh { server, .. } => McpOutcome::Refreshed {
                    result: Ok(Box::new(McpServerInfo {
                        state: McpState::Running,
                        ..servers().remove(0)
                    })),
                    server,
                },
                McpEffect::SetEnabled { server, .. } | McpEffect::SetKey { server, .. } => {
                    McpOutcome::Done {
                        server,
                        result: Ok(()),
                    }
                }
            };
            let more = self.model.apply(AppAction::Done(Outcome::Mcp(o)));
            self.run(more);
        }
    }
}

fn servers() -> Vec<McpServerInfo> {
    vec![McpServerInfo {
        name: "tracker".into(),
        transport: low_types::McpTransport::Http,
        target: "https://mcp.example.com/mcp".into(),
        enabled: true,
        state: McpState::Listed,
        key: McpKeySource::Missing,
        tools_total: 1,
        offered: McpCounts { full: 1, lean: 1 },
        spec_tokens: McpCounts { full: 90, lean: 60 },
        tools: vec![McpToolInfo {
            name: "create_issue".into(),
            exposed: "mcp__tracker__create_issue".into(),
            description: Some("Open an issue.".into()),
            offered: vec![McpProfile::Full, McpProfile::Lean],
            hints: vec!["destructive".into()],
            ..Default::default()
        }],
        ..Default::default()
    }]
}

fn harness() -> Harness<'static, Page> {
    let mut model = AppModel::new(true);
    model.apply(AppAction::Ui(UiAction::Settings(SettingsAction::Open(
        None,
    ))));
    Harness::builder()
        .with_size(vec2(1200.0, 1600.0))
        .with_max_steps(24)
        .with_context_setup(|ctx| theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
        .build_ui_state(
            |ui, p: &mut Page| p.frame(ui),
            Page {
                model,
                cache: UiCache::default(),
                effects: Vec::new(),
            },
        )
}

#[test]
fn the_page_lists_refreshes_toggles_and_takes_a_key() {
    let mut h = harness();
    h.run();
    h.get_by_role_and_label(Role::Button, Section::Mcp.title())
        .click();
    h.run();
    assert_eq!(
        h.state().effects,
        [McpEffect::List { project: None }],
        "opening the section lists"
    );
    h.get_by_label("tracker");
    h.get_by_label("https://mcp.example.com/mcp");
    h.get_by_label("1 tool · 1 offered to local models · about 90 tokens in every prompt");

    h.get_by_role_and_label(Role::Button, "Refresh tools")
        .click();
    h.run();
    assert!(matches!(
        h.state().effects.last(),
        Some(McpEffect::Refresh { server, .. }) if server == "tracker"
    ));
    assert_eq!(h.state().model.mcp.servers[0].state, McpState::Running);

    h.get_by_role_and_label(Role::Switch, "Enabled").click();
    h.run();
    assert!(matches!(
        h.state().effects.last(),
        Some(McpEffect::SetEnabled { server, on: false, .. }) if server == "tracker"
    ));

    h.get_by_role_and_label(Role::Button, "Set key…").click();
    h.run();
    assert!(
        h.state().model.mcp.key_edit.is_some(),
        "{:?}",
        h.state().effects
    );
    h.get_by_role_and_label(Role::PasswordInput, "Key for tracker")
        .focus();
    h.run();
    h.get_by_role_and_label(Role::PasswordInput, "Key for tracker")
        .type_text("tk-123");
    h.run();
    h.key_press(Key::Enter);
    h.run();
    match h.state().effects.last() {
        Some(McpEffect::SetKey {
            server,
            key: Some(k),
            ..
        }) => {
            assert_eq!(server, "tracker");
            assert_eq!(k.expose(), "tk-123");
        }
        other => panic!("{other:?}"),
    }
    assert!(h.state().model.mcp.key_edit.is_none());

    h.get_by_label("Tools (1)").click();
    h.run();
    h.get_by_label("says destructive");
}

#[test]
fn the_effects_reach_the_real_host() {
    use low_app::effects::{Executor, NoPicker};
    use low_app::setup::Setup;
    use low_core::config::Paths;
    use low_core::host::{Host, HostConfig};
    use low_core::mcp::fake::{Fake, FakeEra};
    use low_core::secrets::{Keys, MemoryKeyStore};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let home = std::env::temp_dir().join(format!("low-app-mcp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let h = home.clone();
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
    std::fs::create_dir_all(&paths.config).unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let fake = Arc::new(Fake::new(FakeEra::Modern));
    let url = rt.block_on(fake.clone().serve_http());
    std::fs::write(
        paths.config_file(),
        format!("# mine\n[mcp.servers.tracker]\nurl = \"{url}/mcp\"\n"),
    )
    .unwrap();
    let store = Arc::new(MemoryKeyStore::new());
    let mut hc = HostConfig::new(paths.clone());
    hc.key_store = Some(store.clone());
    let (host, _events) = {
        let _g = rt.enter();
        Host::start(hc)
    };
    let keys = Keys::with_store(&paths, Some(store.clone())).with_env(|_| None);
    let setup = Arc::new(Setup::new(paths.clone(), keys));
    let (bus, inbox) = low_app::bus::Bus::new();
    let exec = Executor::new(
        host.clone(),
        rt.handle().clone(),
        bus,
        setup,
        Arc::new(NoPicker),
    );
    let ctx = egui::Context::default();
    let mut m = AppModel::new(true);
    let act = |m: &mut AppModel, a: McpAction, done: &dyn Fn(&AppModel) -> bool| {
        let mut fx = m.apply(AppAction::Ui(UiAction::Mcp(a)));
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            for e in std::mem::take(&mut fx) {
                if let Some(o) = exec.run(e, &ctx) {
                    fx.extend(m.apply(AppAction::Done(o)));
                }
            }
            if done(m) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out");
            if let Ok(low_app::bus::Inbound::Action(a)) =
                inbox.recv_timeout(Duration::from_millis(50))
            {
                fx.extend(m.apply(a));
            }
        }
    };
    act(&mut m, McpAction::Load, &|m| m.mcp.loaded);
    assert_eq!(m.mcp.servers[0].state, McpState::NeverListed);
    assert!(fake.seen().is_empty(), "listing starts nothing");
    act(&mut m, McpAction::Refresh("tracker".into()), &|m| {
        m.mcp.refreshing.is_empty()
    });
    assert_eq!(m.mcp.failed, None);
    let s = &m.mcp.servers[0];
    assert_eq!((s.state, s.tools_total), (McpState::Running, 1));
    assert_eq!(s.protocol.as_deref(), Some("2026-07-28"));

    act(&mut m, McpAction::EditKey("tracker".into()), &|_| true);
    act(
        &mut m,
        McpAction::KeyDraft(low_view::app::ApiKey::new("tk-app")),
        &|_| true,
    );
    act(&mut m, McpAction::SaveKey, &|_| {
        store.saved("mcp.tracker").is_some()
    });
    assert!(store.saved("mcp.tracker").unwrap().contains("tk-app"));

    act(
        &mut m,
        McpAction::SetEnabled {
            server: "tracker".into(),
            on: false,
        },
        &|_| {
            std::fs::read_to_string(paths.config_file())
                .is_ok_and(|t| t.contains("enabled = false"))
        },
    );
    let text = std::fs::read_to_string(paths.config_file()).unwrap();
    assert!(text.starts_with("# mine"), "{text}");
    let deadline = Instant::now() + Duration::from_secs(10);
    while host.config().mcp.servers["tracker"].enabled {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    rt.block_on(host.shutdown());
    let _ = std::fs::remove_dir_all(&home);
}
