//! What a session's problem (`AppState::problem`) and an unreadable config.toml
//! (`AppModel::config_problem`) show, in the words and with the buttons of ui-spec.md 6.11,
//! as the macOS app shows them (`LowModels/SessionProblems.swift`).
//!
//! Some problems have a session banner ([`banner`]), some an error block at the end of the
//! transcript ([`block`]), one both. [`banners`](super::banners) and the session view draw
//! them; the frame carries out their [`ProblemAction`]s.

use super::theme::{Fit, Type, look};
use super::widgets::{BannerKind, Button, Disclosure, FitBar, MemoryParts};
use egui::Ui;
use low_types::{ConfigProblem, MemoryRemedy, SessionProblem};
use low_view::app::LocalModelChange;
use low_view::format;
use std::borrow::Cow;

/// A button of a problem's banner or block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProblemAction {
    /// "Try again" after a load failed or a model did not fit, "Restart the model": start
    /// the local model (its id in config.toml).
    RunModel(String),
    /// "Open the model manager".
    OpenModels,
    /// "Open the catalog": the row "Pick a smaller file".
    OpenCatalog,
    /// "Use another model", "Use a local model": the palette's "Change model".
    ChooseModel,
    /// "Try again" after no connection: the turn goes on (it sends "continue").
    ContinueTurn,
    /// "Open Providers": Settings on Providers.
    OpenProviders,
    /// "How to install": the install command goes to the clipboard.
    HowToInstall,
    /// "Locate…": choose the llama-server program.
    LocateServer,
    /// "Compact…": the conversation is compacted.
    Compact,
    /// "Remove the project" (asked first).
    RemoveProject,
    /// "Locate…" of a missing folder: choose where the project is now.
    LocateProject,
    /// "Use 32K", "Use q8_0": change the local model's context or KV cache (its id in
    /// config.toml), then start it again.
    ChangeModel {
        model: String,
        change: LocalModelChange,
    },
    /// "Open config.toml".
    OpenConfig,
    /// "Reload": read config.toml again.
    ReloadConfig,
}

impl ProblemAction {
    /// Its usual label; [`ProblemButton::with`] gives another in a few places.
    pub fn label(&self) -> Cow<'static, str> {
        Cow::Borrowed(match self {
            ProblemAction::RunModel(_) | ProblemAction::ContinueTurn => "Try again",
            ProblemAction::OpenModels => "Open the model manager",
            ProblemAction::OpenCatalog => "Open the catalog",
            ProblemAction::ChooseModel => "Use another model",
            ProblemAction::OpenProviders => "Open Providers",
            ProblemAction::HowToInstall => "How to install",
            ProblemAction::LocateServer => "Locate\u{2026}",
            ProblemAction::Compact => "Compact\u{2026}",
            ProblemAction::RemoveProject => "Remove the project",
            ProblemAction::LocateProject => "Locate\u{2026}",
            ProblemAction::OpenConfig => "Open config.toml",
            ProblemAction::ReloadConfig => "Reload",
            ProblemAction::ChangeModel { change, .. } => {
                return Cow::Owned(match change {
                    LocalModelChange::Context(ctx) => {
                        format!("Use {}", low_view::app::ctx_k(*ctx))
                    }
                    LocalModelChange::KvCache(kv) => format!("Use {kv}"),
                });
            }
        })
    }
}

/// A labelled button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProblemButton {
    pub label: Cow<'static, str>,
    pub action: ProblemAction,
}

impl ProblemButton {
    pub fn new(action: ProblemAction) -> Self {
        Self {
            label: action.label(),
            action,
        }
    }

    pub fn with(action: ProblemAction, label: &'static str) -> Self {
        Self {
            label: label.into(),
            action,
        }
    }
}

/// A banner (5.15): its kind, its words and at most two buttons.
#[derive(Clone, Debug, PartialEq)]
pub struct ProblemBanner {
    pub kind: BannerKind,
    pub text: String,
    pub buttons: Vec<ProblemButton>,
}

impl ProblemBanner {
    fn new(kind: BannerKind, text: impl Into<String>, mut buttons: Vec<ProblemButton>) -> Self {
        buttons.truncate(2);
        Self {
            kind,
            text: text.into(),
            buttons,
        }
    }
}

/// A remedy's row of an error block, with the small button that applies it when the app
/// can.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockRow {
    pub text: String,
    pub button: Option<ProblemButton>,
}

/// An error block at the end of the transcript (6.11): what happened, the thin fit bar
/// when memory is short, one row per remedy, the log's last lines in a disclosure, and
/// buttons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProblemBlock {
    pub text: String,
    /// What the model needs and what is available, in MiB.
    pub memory: Option<(u64, u64)>,
    pub rows: Vec<BlockRow>,
    /// The server log's last lines, oldest first; empty: no disclosure.
    pub log: Vec<String>,
    pub buttons: Vec<ProblemButton>,
}

/// The disclosure of a block's log.
pub const LOG_LABEL: &str = "Server log";

/// "bonsai-2.5-27b could not be loaded."
pub fn could_not_load(model: &str) -> String {
    format!("{model} could not be loaded.")
}

/// "Not enough memory for bonsai-2.5-27b. It needs 11.2 GB; 10.6 GB is available."
pub fn no_memory(model: &str, needed_mb: u64, available_mb: u64) -> String {
    format!(
        "Not enough memory for {model}. It needs {}; {} is available.",
        format::memory(needed_mb),
        format::memory(available_mb)
    )
}

/// "The model stopped (exit code 137). The system may have run out of memory. It will
/// re-read 18K tokens, about 2.5 min, when it starts again." Without an exit code the
/// bracket goes; the sentence about memory is for 137, the code of a process the system
/// killed.
pub fn model_stopped(
    exit_code: Option<i32>,
    reread_tokens: u32,
    reread_secs: Option<u32>,
) -> String {
    let mut text = "The model stopped".to_string();
    if let Some(code) = exit_code {
        text += &format!(" (exit code {code})");
    }
    text.push('.');
    if exit_code == Some(137) {
        text += " The system may have run out of memory.";
    }
    if reread_tokens > 0 {
        text += &format!(" It will re-read {} tokens", format::tokens(reread_tokens));
        if let Some(secs) = reread_secs.filter(|s| *s > 0) {
            text += &format!(", about {}", format::estimate(f64::from(secs)));
        }
        text += ", when it starts again.";
    }
    text
}

/// "No connection to api.anthropic.com."
pub fn offline(host: &str) -> String {
    format!("No connection to {host}.")
}

/// "Anthropic rejected the key (401)."
pub fn key_rejected(provider: &str, status: Option<u16>) -> String {
    let name = low_view::app::settings::provider_name(provider);
    match status {
        Some(s) => format!("{name} rejected the key ({s})."),
        None => format!("{name} rejected the key."),
    }
}

pub const LLAMA_MISSING: &str = "llama.cpp was not found. Local models need it.";
pub const CONTEXT_FULL: &str = "The context is full. Compact it to continue.";

/// A path with the home folder as `~`.
fn tilde(path: &str) -> String {
    let home = std::env::home_dir().map(|h| h.display().to_string());
    match home {
        Some(h) if !h.is_empty() && path.starts_with(&h) && path[h.len()..].starts_with('/') => {
            format!("~{}", &path[h.len()..])
        }
        Some(h) if path == h => "~".to_string(),
        _ => path.to_string(),
    }
}

/// "The folder ~/code/api-server was not found."
pub fn folder_missing(path: &str) -> String {
    format!("The folder {} was not found.", tilde(path))
}

/// "config.toml has an error on line 14: expected a string."
pub fn config(problem: &ConfigProblem) -> String {
    let name = problem
        .file
        .rsplit(['/', '\\'])
        .next()
        .filter(|n| !n.is_empty())
        .unwrap_or("config.toml");
    let at = problem
        .line
        .map(|l| format!(" on line {l}"))
        .unwrap_or_default();
    let mut message = problem.message.trim().to_string();
    if !message.ends_with('.') {
        message.push('.');
    }
    format!("{name} has an error{at}: {message}")
}

/// A remedy's row: "Use a 32K context (needs 8.9 GB)".
pub fn remedy(r: &MemoryRemedy) -> String {
    match r {
        MemoryRemedy::Context { ctx, needed_mb } => format!(
            "Use a {} context (needs {})",
            low_view::app::ctx_k(*ctx),
            format::memory(*needed_mb)
        ),
        MemoryRemedy::KvCache { kv, needed_mb } => {
            format!("Use a {kv} KV cache (needs {})", format::memory(*needed_mb))
        }
        MemoryRemedy::SmallerFile => "Pick a smaller file".into(),
        MemoryRemedy::CloseApps => "Close other applications, then try again".into(),
    }
}

/// The local id of a model (`bonsai` of `local/bonsai`).
fn local(model: &str) -> String {
    low_view::app::ModelsState::local_id(model).to_string()
}

/// The session banner, for the problems that have one (6.11).
pub fn banner(p: &SessionProblem) -> Option<ProblemBanner> {
    use ProblemAction as A;
    Some(match p {
        SessionProblem::LoadFailed { model, .. } => ProblemBanner::new(
            BannerKind::Error,
            could_not_load(model),
            vec![
                ProblemButton::new(A::RunModel(local(model))),
                ProblemButton::new(A::OpenModels),
            ],
        ),
        SessionProblem::Offline { host, .. } => ProblemBanner::new(
            BannerKind::Warning,
            offline(host),
            vec![
                ProblemButton::new(A::ContinueTurn),
                ProblemButton::with(A::ChooseModel, "Use a local model"),
            ],
        ),
        SessionProblem::KeyRejected { provider, status } => ProblemBanner::new(
            BannerKind::Error,
            key_rejected(provider, *status),
            vec![ProblemButton::new(A::OpenProviders)],
        ),
        SessionProblem::LlamaMissing => ProblemBanner::new(
            BannerKind::Warning,
            LLAMA_MISSING,
            vec![
                ProblemButton::new(A::HowToInstall),
                ProblemButton::new(A::LocateServer),
            ],
        ),
        SessionProblem::ContextFull => ProblemBanner::new(
            BannerKind::Warning,
            CONTEXT_FULL,
            vec![ProblemButton::new(A::Compact)],
        ),
        SessionProblem::FolderMissing { path } => ProblemBanner::new(
            BannerKind::Warning,
            folder_missing(path),
            vec![
                ProblemButton::new(A::LocateProject),
                ProblemButton::new(A::RemoveProject),
            ],
        ),
        SessionProblem::NoMemory { .. } | SessionProblem::ModelStopped { .. } => return None,
    })
}

/// The error block at the end of the transcript, for the problems that have one (6.11).
pub fn block(p: &SessionProblem) -> Option<ProblemBlock> {
    use ProblemAction as A;
    Some(match p {
        SessionProblem::LoadFailed { model, log_tail } => ProblemBlock {
            text: could_not_load(model),
            memory: None,
            rows: Vec::new(),
            log: log_tail.clone(),
            buttons: vec![
                ProblemButton::new(A::RunModel(local(model))),
                ProblemButton::new(A::OpenModels),
                ProblemButton::new(A::ChooseModel),
            ],
        },
        SessionProblem::NoMemory {
            model,
            needed_mb,
            available_mb,
            remedies,
        } => ProblemBlock {
            text: no_memory(model, *needed_mb, *available_mb),
            memory: Some((*needed_mb, *available_mb)),
            rows: remedies
                .iter()
                .map(|r| BlockRow {
                    text: remedy(r),
                    button: match r {
                        MemoryRemedy::SmallerFile => Some(ProblemButton::new(A::OpenCatalog)),
                        MemoryRemedy::CloseApps => {
                            Some(ProblemButton::new(A::RunModel(local(model))))
                        }
                        MemoryRemedy::Context { ctx, .. } => {
                            Some(ProblemButton::new(A::ChangeModel {
                                model: local(model),
                                change: LocalModelChange::Context(*ctx),
                            }))
                        }
                        MemoryRemedy::KvCache { kv, .. } => {
                            Some(ProblemButton::new(A::ChangeModel {
                                model: local(model),
                                change: LocalModelChange::KvCache(kv.clone()),
                            }))
                        }
                    },
                })
                .collect(),
            log: Vec::new(),
            buttons: Vec::new(),
        },
        SessionProblem::ModelStopped {
            model,
            exit_code,
            reread_tokens,
            reread_secs,
        } => ProblemBlock {
            text: model_stopped(*exit_code, *reread_tokens, *reread_secs),
            memory: None,
            rows: Vec::new(),
            log: Vec::new(),
            buttons: vec![
                ProblemButton::with(A::RunModel(local(model)), "Restart the model"),
                ProblemButton::new(A::OpenModels),
            ],
        },
        _ => return None,
    })
}

/// The composer is disabled while the project's folder is missing (6.11): why.
pub fn disables_composer(p: &SessionProblem) -> Option<String> {
    match p {
        SessionProblem::FolderMissing { path } => Some(folder_missing(path)),
        _ => None,
    }
}

/// The error app banner of a config.toml that does not read: LOW runs on defaults.
pub fn config_banner(p: &ConfigProblem) -> ProblemBanner {
    ProblemBanner::new(
        BannerKind::Error,
        config(p),
        vec![
            ProblemButton::new(ProblemAction::OpenConfig),
            ProblemButton::new(ProblemAction::ReloadConfig),
        ],
    )
}

/// The file of a config problem as a path (`~` expanded), for "Open config.toml".
pub fn config_path(p: &ConfigProblem) -> std::path::PathBuf {
    match (p.file.strip_prefix("~/"), std::env::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => std::path::PathBuf::from(&p.file),
    }
}

/// Draw an error block in a card the width of `ui`; returns the button clicked.
/// `log_open` keeps its disclosure open between frames. The one loud thing, calmly
/// (ui-spec.md 5.19, plan-frontier 1.2): fill `surface`, a 2 pt `error` rule at its left
/// edge, the `error` icon 14 in `error`, the title in `ui_strong` `text_strong` and the rest
/// in `text_muted`. No red fill.
pub fn draw_block(ui: &mut Ui, b: &ProblemBlock, log_open: &mut bool) -> Option<ProblemAction> {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let mut chosen = None;
    let w = ui.available_width();
    let icon = t.size.fixed.icon_sm;
    let card = egui::Frame::new()
        .fill(c.surface)
        .corner_radius(t.radius.md)
        .inner_margin(egui::Margin::symmetric(t.space.sp12 as i8, 10))
        .show(ui, |ui| {
            ui.set_width(w - 2.0 * t.space.sp12);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(icon, icon), egui::Sense::hover());
                super::icons::paint(
                    ui.painter(),
                    super::icons::Icon::Error,
                    r.center(),
                    icon,
                    c.error,
                );
                let g = look.layout(
                    ui.ctx(),
                    &b.text,
                    Type::UiStrong,
                    c.text_strong,
                    Fit::Wrap(ui.available_width()),
                );
                ui.add(egui::Label::new(g));
            });
            if let Some((needed, available)) = b.memory {
                ui.add_space(t.space.sp8);
                let parts = MemoryParts {
                    weights: needed,
                    kv_cache: 0,
                    compute: 0,
                    budget: available,
                };
                let said = format::memory_of(needed, available);
                ui.add(FitBar::plan(parts, &said));
            }
            for row in &b.rows {
                ui.add_space(t.space.sp6);
                ui.horizontal(|ui| {
                    let g = look.layout(
                        ui.ctx(),
                        &row.text,
                        Type::Ui,
                        c.text_muted,
                        Fit::Truncate(ui.available_width() - 140.0),
                    );
                    ui.add(egui::Label::new(g));
                    if let Some(button) = &row.button {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(Button::new(button.label.as_ref()).small()).clicked() {
                                chosen = Some(button.action.clone());
                            }
                        });
                    }
                });
            }
            if !b.log.is_empty() {
                ui.add_space(t.space.sp8);
                Disclosure::new(LOG_LABEL, log_open).show(ui, |ui| {
                    let text = b.log.join("\n");
                    let g = look.layout(
                        ui.ctx(),
                        &text,
                        Type::CodeSmall,
                        c.text_muted,
                        Fit::Wrap(ui.available_width()),
                    );
                    ui.add(egui::Label::new(g));
                });
            }
            if !b.buttons.is_empty() {
                ui.add_space(t.space.sp8);
                ui.horizontal(|ui| {
                    for button in &b.buttons {
                        if ui.add(Button::new(button.label.as_ref()).small()).clicked() {
                            chosen = Some(button.action.clone());
                        }
                    }
                });
            }
        });
    paint_rule(ui.painter(), card.response.rect, &look);
    chosen
}

/// The 2 pt `error` rule at the left edge of an error block.
pub fn paint_rule(p: &egui::Painter, rect: egui::Rect, look: &crate::ui::theme::Look) {
    let t = look.tokens();
    let r = crate::ui::theme::corner(t.radius.md);
    let rule = egui::Rect::from_min_size(rect.min, egui::vec2(2.0, rect.height()));
    p.rect_filled(
        rule,
        egui::CornerRadius {
            nw: r.nw,
            sw: r.sw,
            ..Default::default()
        },
        look.colors().error,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_follow_6_11() {
        assert_eq!(
            no_memory("bonsai-2.5-27b", 11_469, 10_854),
            "Not enough memory for bonsai-2.5-27b. It needs 11.2 GB; 10.6 GB is available."
        );
        assert_eq!(
            model_stopped(Some(137), 18_000, Some(150)),
            "The model stopped (exit code 137). The system may have run out of memory. It \
             will re-read 18K tokens, about 2.5 min, when it starts again."
        );
        assert_eq!(model_stopped(None, 0, None), "The model stopped.");
        assert_eq!(
            key_rejected("anthropic", Some(401)),
            "Anthropic rejected the key (401)."
        );
        assert_eq!(
            config(&ConfigProblem {
                file: "~/.config/low/config.toml".into(),
                line: Some(14),
                message: "expected a string".into(),
            }),
            "config.toml has an error on line 14: expected a string."
        );
        assert_eq!(
            remedy(&MemoryRemedy::Context {
                ctx: 32_768,
                needed_mb: 9_114
            }),
            "Use a 32K context (needs 8.9 GB)"
        );
        assert_eq!(
            remedy(&MemoryRemedy::KvCache {
                kv: "q8_0".into(),
                needed_mb: 9_830
            }),
            "Use a q8_0 KV cache (needs 9.6 GB)"
        );
        assert_eq!(
            folder_missing("/nowhere/api-server"),
            "The folder /nowhere/api-server was not found."
        );
    }

    #[test]
    fn each_problem_has_its_banner_or_block_and_buttons() {
        let load = SessionProblem::LoadFailed {
            model: "local/bonsai".into(),
            log_tail: vec!["error: out of memory".into()],
        };
        let b = banner(&load).unwrap();
        assert_eq!(b.kind, BannerKind::Error);
        assert_eq!(
            b.buttons[0].action,
            ProblemAction::RunModel("bonsai".into())
        );
        let k = block(&load).unwrap();
        assert_eq!(k.log, ["error: out of memory"]);
        assert_eq!(k.buttons.len(), 3);
        let short = SessionProblem::NoMemory {
            model: "bonsai".into(),
            needed_mb: 11_469,
            available_mb: 10_854,
            remedies: vec![MemoryRemedy::SmallerFile, MemoryRemedy::CloseApps],
        };
        assert!(banner(&short).is_none(), "an error block only");
        let k = block(&short).unwrap();
        assert_eq!(k.memory, Some((11_469, 10_854)));
        assert_eq!(
            k.rows[0].button.as_ref().map(|b| b.action.clone()),
            Some(ProblemAction::OpenCatalog)
        );
        assert_eq!(
            k.rows[1].button.as_ref().map(|b| b.label.as_ref()),
            Some("Try again")
        );
        let offline = banner(&SessionProblem::Offline {
            provider: "anthropic".into(),
            host: "api.anthropic.com".into(),
        })
        .unwrap();
        assert_eq!(offline.kind, BannerKind::Warning);
        assert_eq!(offline.buttons[1].label, "Use a local model");
        let folder = SessionProblem::FolderMissing {
            path: "/gone".into(),
        };
        assert!(disables_composer(&folder).is_some());
        let actions: Vec<ProblemAction> = banner(&folder)
            .unwrap()
            .buttons
            .into_iter()
            .map(|b| b.action)
            .collect();
        assert_eq!(
            actions,
            [ProblemAction::LocateProject, ProblemAction::RemoveProject]
        );
        // The remedies that change the model's settings have their buttons.
        let fixable = SessionProblem::NoMemory {
            model: "local/bonsai".into(),
            needed_mb: 11_469,
            available_mb: 10_854,
            remedies: vec![
                MemoryRemedy::Context {
                    ctx: 32_768,
                    needed_mb: 9_114,
                },
                MemoryRemedy::KvCache {
                    kv: "q8_0".into(),
                    needed_mb: 9_830,
                },
            ],
        };
        let rows = block(&fixable).unwrap().rows;
        let buttons: Vec<(String, ProblemAction)> = rows
            .into_iter()
            .filter_map(|r| r.button)
            .map(|b| (b.label.into_owned(), b.action))
            .collect();
        assert_eq!(
            buttons,
            [
                (
                    "Use 32K".to_string(),
                    ProblemAction::ChangeModel {
                        model: "bonsai".into(),
                        change: LocalModelChange::Context(32_768),
                    }
                ),
                (
                    "Use q8_0".to_string(),
                    ProblemAction::ChangeModel {
                        model: "bonsai".into(),
                        change: LocalModelChange::KvCache("q8_0".into()),
                    }
                ),
            ]
        );
        assert!(disables_composer(&SessionProblem::ContextFull).is_none());
        assert_eq!(
            banner(&SessionProblem::ContextFull).unwrap().buttons[0].action,
            ProblemAction::Compact
        );
    }
}
