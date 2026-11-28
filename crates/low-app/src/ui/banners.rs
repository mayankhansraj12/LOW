//! Banners (ui-spec.md 5.15, 6.11, 6.12): a condition that lasts and affects what the user
//! can do. App banners span the window under the title bar; session banners span the chat
//! area under the header, and stay in the terminal view too. One of each at most is
//! shown: an error outranks a warning, which outranks a neutral banner; the rest wait.

use super::UiCache;
use super::problems::{self, ProblemAction, ProblemBanner};
use super::widgets::{Banner, BannerKind};
use low_view::AppState;
use low_view::app::{AppModel, EngineState, NO_MODEL, Route, SET_UP_MODEL, UiAction};

/// What a banner's button does: an action for the reducer, or a problem's button, which
/// the frame carries out (some need the session on screen).
#[derive(Clone, Debug, PartialEq)]
pub enum BannerAct {
    Ui(UiAction),
    Problem(ProblemAction),
}

/// A banner and what its buttons do.
#[derive(Clone, Debug, PartialEq)]
pub struct BannerSpec {
    pub kind: BannerKind,
    pub text: String,
    pub buttons: Vec<(std::borrow::Cow<'static, str>, BannerAct)>,
}

impl From<ProblemBanner> for BannerSpec {
    fn from(b: ProblemBanner) -> Self {
        BannerSpec {
            kind: b.kind,
            text: b.text,
            buttons: b
                .buttons
                .into_iter()
                .map(|x| (x.label, BannerAct::Problem(x.action)))
                .collect(),
        }
    }
}

fn rank(kind: BannerKind) -> u8 {
    match kind {
        BannerKind::Error => 2,
        BannerKind::Warning => 1,
        BannerKind::Neutral => 0,
    }
}

/// The highest-ranked of some banners, the first of equals.
fn top(candidates: Vec<BannerSpec>) -> Option<BannerSpec> {
    let mut best: Option<BannerSpec> = None;
    for c in candidates {
        if best.as_ref().is_none_or(|b| rank(c.kind) > rank(b.kind)) {
            best = Some(c);
        }
    }
    best
}

/// The app banner, if any: the engine restarting or config.toml not reading (6.11), or no
/// model set up after onboarding was skipped (6.12).
pub fn app_banner(model: &AppModel) -> Option<BannerSpec> {
    if matches!(model.route, Route::Onboarding(_)) {
        return None;
    }
    let mut c = Vec::new();
    if let EngineState::Restarting { attempt, of } = model.engine {
        c.push(BannerSpec {
            kind: BannerKind::Error,
            text: format!("LOW's engine stopped. Restarting (attempt {attempt} of {of})."),
            buttons: Vec::new(),
        });
    }
    if let Some(p) = &model.config_problem {
        c.push(problems::config_banner(p).into());
    }
    // While the first model downloads, the session banner says so instead.
    if !model.has_model && model.onboarding.download_banner().is_none() {
        c.push(BannerSpec {
            kind: BannerKind::Neutral,
            text: NO_MODEL.into(),
            buttons: vec![(SET_UP_MODEL.into(), BannerAct::Ui(UiAction::SetUpModel))],
        });
    }
    top(c)
}

/// The banner of the session on screen, if any: the model the first session waits for
/// still downloading (6.3), or what keeps the session from going on (6.11, from its
/// `problem`: a model that could not load, no connection, a rejected key, llama.cpp
/// missing, a full context, a missing folder).
pub fn session_banner(model: &AppModel, state: Option<&AppState>) -> Option<BannerSpec> {
    let mut c = Vec::new();
    if let Some(text) = model.onboarding.download_banner() {
        c.push(BannerSpec {
            kind: BannerKind::Neutral,
            text,
            buttons: Vec::new(),
        });
    }
    if let Some(b) = state
        .and_then(|s| s.problem.as_ref())
        .and_then(problems::banner)
    {
        c.push(b.into());
    }
    top(c)
}

fn draw(ui: &mut egui::Ui, spec: BannerSpec, out: &mut Vec<BannerAct>) {
    let mut clicked = vec![false; spec.buttons.len()];
    let mut banner = Banner::new(spec.kind, spec.text.as_str());
    for ((label, _), c) in spec.buttons.iter().zip(clicked.iter_mut()) {
        banner = banner.button(label.as_ref(), c);
    }
    ui.add(banner);
    for ((_, action), c) in spec.buttons.into_iter().zip(clicked) {
        if c {
            out.push(action);
        }
    }
}

/// Draw the app banner at the top of `ui`, across the window.
pub fn app(ui: &mut egui::Ui, model: &AppModel, _cache: &mut UiCache, out: &mut Vec<BannerAct>) {
    if let Some(spec) = app_banner(model) {
        draw(ui, spec, out);
    }
}

/// Draw the session banner at the top of `ui`, across the chat area; `state` is the
/// session on screen's.
pub fn session(
    ui: &mut egui::Ui,
    model: &AppModel,
    _cache: &mut UiCache,
    state: Option<&AppState>,
    out: &mut Vec<BannerAct>,
) {
    if let Some(spec) = session_banner(model, state) {
        draw(ui, spec, out);
    }
}
