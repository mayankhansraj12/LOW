//! The state of the six mockup screens (ui-spec.md 12.4), built once, here, for both apps:
//! the egui app's outline tests draw it, and `low-bridge`'s `ui_fixtures` example writes it
//! in bridge form (`tests/fixtures/ui/screens/<screen>.jsonl`) for the macOS app to replay.
//! Behind the `fixtures` feature.
//!
//! Seam S4: each screen has its route and its projects so far; the parity work (plan 2.8,
//! FIX) fills in the rest of each mockup, and the outlines in `tests/fixtures/ui/` with it.

use crate::app::{AppModel, ModelsView, Route, SettingsSection, Step};
use crate::state::AppState;
use low_types::{Project, ProjectId, SessionId, SessionMeta};
use std::path::PathBuf;

/// A mockup screen, by the name of its outline file ([`crate::outline::SCREENS`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Screen {
    Workspace,
    Terminal,
    Onboarding,
    SettingsProviders,
    Models,
    Palette,
}

impl Screen {
    pub const ALL: [Screen; 6] = [
        Screen::Workspace,
        Screen::Terminal,
        Screen::Onboarding,
        Screen::SettingsProviders,
        Screen::Models,
        Screen::Palette,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Screen::Workspace => "workspace",
            Screen::Terminal => "terminal",
            Screen::Onboarding => "onboarding",
            Screen::SettingsProviders => "settings-providers",
            Screen::Models => "models",
            Screen::Palette => "palette",
        }
    }
}

/// What a screen shows: the app's model, and the session on screen when there is one.
pub struct ScreenState {
    pub model: AppModel,
    /// The session view of [`AppModel::active`].
    pub session: Option<AppState>,
}

/// The demo home every screen's paths are under.
pub const HOME: &str = "/Users/demo";

/// The mockups' projects: api-server (pinned) and notes-site.
pub fn projects() -> Vec<Project> {
    let project = |id: &str, name: &str, pinned: bool| Project {
        id: ProjectId(id.into()),
        path: PathBuf::from(format!("{HOME}/code/{name}")),
        name: name.into(),
        last_opened: 1_795_770_900,
        pinned,
        trusted: true,
        trust_pending: false,
        missing: false,
    };
    vec![
        project("7d40b2e91c35", "api-server", true),
        project("e04b7c2a91d3", "notes-site", false),
    ]
}

/// The mockups' saved sessions of a project, newest first.
pub fn sessions(project: &ProjectId) -> Vec<SessionMeta> {
    let meta = |id: &str, title: &str, updated: i64| SessionMeta {
        id: SessionId(id.into()),
        title: title.into(),
        model: "local/granite-4.2-3b".into(),
        turns: 3,
        updated,
        cost_usd: 0.0,
    };
    match project.0.as_str() {
        "7d40b2e91c35" => vec![meta(
            "20261127-0915-k3f9aq",
            "Fix flaky parser test",
            1_795_773_540,
        )],
        "e04b7c2a91d3" => vec![meta(
            "20261124-1010-d8w3nc",
            "Check for dead links",
            1_795_512_600,
        )],
        _ => Vec::new(),
    }
}

/// The state of `screen`.
pub fn screen(screen: Screen) -> ScreenState {
    let mut model = AppModel::new(screen != Screen::Onboarding);
    model.projects = projects();
    model.projects_loaded = true;
    for p in projects() {
        model.sessions.insert(p.id.clone(), sessions(&p.id));
    }
    model.route = match screen {
        Screen::Workspace | Screen::Terminal | Screen::Palette => Route::Workspace,
        Screen::Onboarding => Route::Onboarding(Step::Welcome),
        Screen::SettingsProviders => Route::Settings(SettingsSection::Providers),
        Screen::Models => Route::Models(ModelsView::Installed),
    };
    if screen == Screen::Palette {
        model.palette.open = true;
    }
    ScreenState {
        model,
        session: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_screen_has_its_route_and_its_outline_name() {
        for s in Screen::ALL {
            let st = screen(s);
            assert!(crate::outline::SCREENS.contains(&s.name()));
            assert_eq!(st.model.projects.len(), 2);
            assert_eq!(
                matches!(st.model.route, Route::Onboarding(_)),
                s == Screen::Onboarding
            );
        }
        assert!(screen(Screen::Palette).model.palette.open);
    }
}
