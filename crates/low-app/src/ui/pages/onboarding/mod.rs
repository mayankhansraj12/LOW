//! First run: welcome, where models run, the first project folder (ui-spec.md 6.3).
//!
//! This is the A1 shell's onboarding, drawn until the onboarding package (E6) rebuilds it
//! in this folder from the components of `ui::widgets`.

pub mod model;
pub mod project;
pub mod welcome;

use crate::ui::theme::color;
use crate::ui::widgets::Spinner;
use egui::RichText;
use low_view::Theme;
use low_view::app::{
    ApiKey, AppModel, Check, CloudProvider, OnboardingAction as A, Source, Step, UiAction,
};

fn send(out: &mut Vec<UiAction>, a: A) {
    out.push(UiAction::Onboarding(a));
}

pub fn show(
    root: &mut egui::Ui,
    model: &AppModel,
    step: Step,
    theme: &Theme,
    out: &mut Vec<UiAction>,
) {
    egui::CentralPanel::default().show(root, |ui| {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let width = ui.available_width().min(640.0);
                let margin = ((ui.available_width() - width) / 2.0).max(0.0);
                ui.horizontal(|ui| {
                    ui.add_space(margin);
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        ui.add_space(24.0);
                        egui::Sides::new().show(
                            ui,
                            |ui| {
                                ui.label(
                                    RichText::new("Welcome to LOW")
                                        .size(22.0)
                                        .color(color(theme.colors.accent)),
                                );
                            },
                            |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "step {} of {}",
                                        step.number(),
                                        Step::COUNT
                                    ))
                                    .color(color(theme.colors.text_muted)),
                                );
                            },
                        );
                        ui.add_space(12.0);
                        match step {
                            Step::Welcome => welcome(ui, theme, out),
                            Step::Models => models(ui, model, theme, out),
                            Step::Project => project(ui, model, theme, out),
                        }
                        ui.add_space(24.0);
                    });
                });
            });
    });
}

fn muted(ui: &mut egui::Ui, theme: &Theme, text: impl Into<String>) {
    ui.add(egui::Label::new(RichText::new(text).color(color(theme.colors.text_muted))).wrap());
}

fn welcome(ui: &mut egui::Ui, theme: &Theme, out: &mut Vec<UiAction>) {
    ui.add(
        egui::Label::new(
            "LOW is an AI agent for your project folders. It reads code, runs commands and \
             edits files, and asks before it changes anything.",
        )
        .wrap(),
    );
    ui.add_space(8.0);
    muted(
        ui,
        theme,
        "Private by default: LOW sends nothing anywhere unless you choose a cloud model, and \
         has no telemetry. API keys are kept in a file only you can read, never in config.toml.",
    );
    ui.add_space(16.0);
    ui.horizontal(|ui| {
        if ui.button("Get started").clicked() {
            send(out, A::Start);
        }
        if ui.button("Skip for now").clicked() {
            send(out, A::Skip);
        }
    });
}

/// "Back" and the main button of a page.
fn footer(ui: &mut egui::Ui, primary: &str, enabled: bool, out: &mut Vec<UiAction>, on: A) {
    ui.add_space(16.0);
    ui.horizontal(|ui| {
        if ui.button("Back").clicked() {
            send(out, A::Back);
        }
        if ui
            .add_enabled(enabled, egui::Button::new(primary))
            .clicked()
        {
            send(out, on);
        }
        if ui.button("Skip for now").clicked() {
            send(out, A::Skip);
        }
    });
}

fn check_line(ui: &mut egui::Ui, check: &Check, ok: &str, theme: &Theme) {
    let k = &theme.colors;
    match check {
        Check::Idle => {}
        Check::Running => {
            ui.horizontal(|ui| {
                ui.add(Spinner::row());
                ui.label(RichText::new("Checking…").color(color(k.text_muted)));
            });
        }
        Check::Done {
            verified: true,
            note,
        } => {
            ui.label(RichText::new(ok).color(color(k.success)));
            if let Some(n) = note {
                muted(ui, theme, n.as_str());
            }
        }
        Check::Done {
            verified: false,
            note,
        } => {
            let text = note.as_deref().unwrap_or("Could not check it right now.");
            ui.add(egui::Label::new(RichText::new(text).color(color(k.warning))).wrap());
        }
        Check::Failed(e) => {
            ui.add(egui::Label::new(RichText::new(e).color(color(k.error))).wrap());
        }
    }
}

/// A drop-down of model ids.
fn model_picker(
    ui: &mut egui::Ui,
    salt: &str,
    models: &[String],
    chosen: Option<&String>,
    out: &mut Vec<UiAction>,
    pick: impl Fn(String) -> A,
) {
    if models.is_empty() {
        return;
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let label = ui.label("Model");
        let current = chosen.cloned().unwrap_or_default();
        let r = egui::ComboBox::from_id_salt(salt)
            .selected_text(if current.is_empty() {
                "choose a model"
            } else {
                current.as_str()
            })
            .width(320.0)
            .height(320.0)
            .show_ui(ui, |ui| {
                for m in models {
                    if ui.selectable_label(Some(m) == chosen, m).clicked() {
                        send(out, pick(m.clone()));
                    }
                }
            });
        let r = r.response.labelled_by(label.id);
        r.widget_info(|| {
            let mut info = egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Model");
            info.current_text_value = Some(current.clone());
            info
        });
    });
}

/// A label and the single-line text field it names; returns the new text when edited.
fn field(
    ui: &mut egui::Ui,
    label: &str,
    value: &str,
    hint: &str,
    password: bool,
) -> Option<String> {
    let mut text = value.to_string();
    let l = ui.label(label);
    let changed = ui
        .add(
            egui::TextEdit::singleline(&mut text)
                .hint_text(hint)
                .password(password)
                .desired_width(360.0),
        )
        .labelled_by(l.id)
        .changed();
    changed.then_some(text)
}

fn models(ui: &mut egui::Ui, model: &AppModel, theme: &Theme, out: &mut Vec<UiAction>) {
    let o = &model.onboarding;
    ui.label(
        RichText::new("Where should the model run?")
            .size(16.0)
            .strong(),
    );
    ui.add_space(6.0);
    for (source, title, about) in [
        (Source::Local, "On this computer", "private, free, slower"),
        (Source::Cloud, "Cloud API key", "Claude, OpenAI, OpenRouter"),
        (
            Source::Server,
            "A server I already run",
            "Ollama, LM Studio, llama-server",
        ),
    ] {
        ui.horizontal(|ui| {
            if ui.radio(o.source == source, title).clicked() {
                send(out, A::Source(source));
            }
            ui.label(RichText::new(about).color(color(theme.colors.text_muted)));
        });
    }
    ui.separator();
    match o.source {
        Source::Local => local(ui, model, theme, out),
        Source::Cloud => cloud(ui, model, theme, out),
        Source::Server => server(ui, model, theme, out),
    }
    if let Some(e) = &o.error {
        ui.add(egui::Label::new(RichText::new(e).color(color(theme.colors.error))).wrap());
    }
    let label = if o.saving { "Saving…" } else { "Continue" };
    footer(ui, label, o.can_continue(), out, A::Continue);
}

fn local(ui: &mut egui::Ui, model: &AppModel, theme: &Theme, out: &mut Vec<UiAction>) {
    let l = &model.onboarding.local;
    let Some(info) = &l.info else {
        ui.horizontal(|ui| {
            ui.add(Spinner::row());
            ui.label("Looking at this computer and its models…");
        });
        return;
    };
    muted(ui, theme, format!("This computer: {}", info.machine));
    match &info.server {
        Some(path) => muted(ui, theme, format!("llama-server: {path}")),
        None => {
            let warn = RichText::new("llama.cpp, which runs local models, is not installed yet.")
                .color(color(theme.colors.warning));
            ui.add(egui::Label::new(warn).wrap());
            muted(
                ui,
                theme,
                format!(
                    "{}. You can choose a model now and install it afterwards.",
                    info.install_hint
                ),
            );
        }
    }
    ui.add_space(6.0);
    if !info.models.is_empty() {
        ui.label("Set up already:");
    }
    for m in &info.models {
        if ui.radio(l.model.as_ref() == Some(m), m).clicked() {
            send(out, A::LocalModel(m.clone()));
        }
    }
    ui.add_space(6.0);
    suggestions(ui, model, theme, out);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if ui
            .add_enabled(!l.adding, egui::Button::new("Choose a .gguf file…"))
            .clicked()
        {
            send(out, A::AddModelFile);
        }
        if l.adding {
            ui.add(Spinner::row());
        }
    });
    if let Some(e) = &l.error {
        ui.add(egui::Label::new(RichText::new(e).color(color(theme.colors.error))).wrap());
    }
}

/// Catalog models that fit, each with a download button, and the download in progress.
fn suggestions(ui: &mut egui::Ui, model: &AppModel, theme: &Theme, out: &mut Vec<UiAction>) {
    let l = &model.onboarding.local;
    let Some(info) = &l.info else {
        return;
    };
    if let Some(d) = &l.download {
        let frac = if d.total > 0 {
            d.done as f32 / d.total as f32
        } else {
            0.0
        };
        ui.label(format!("Downloading {}…", d.model));
        ui.add(
            egui::ProgressBar::new(frac)
                .desired_width(360.0)
                .text(format!(
                    "{:.1} of {:.1} GB",
                    d.done as f64 / 1e9,
                    d.total as f64 / 1e9
                )),
        );
        if ui.button("Cancel download").clicked() {
            send(out, A::CancelDownload);
        }
        return;
    }
    if info.suggestions.is_empty() {
        muted(
            ui,
            theme,
            "None of the suggested models fit in this computer's memory.",
        );
        return;
    }
    ui.label("Suggested for this computer:");
    for (i, s) in info.suggestions.iter().enumerate() {
        ui.horizontal(|ui| {
            let mark = if info.suggested == Some(i) {
                " (suggested)"
            } else {
                ""
            };
            ui.label(format!("{} · {:.1} GB{mark}", s.name, s.size_gb));
            let b = ui.small_button("Download").on_hover_text(&s.about);
            let name = format!("Download {}", s.name);
            b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
            if b.clicked() {
                send(out, A::Download(s.id.clone()));
            }
        });
    }
    if info.too_big > 0 {
        muted(
            ui,
            theme,
            format!(
                "{} larger models are left out: they need more memory than this computer has.",
                info.too_big
            ),
        );
    }
}

fn cloud(ui: &mut egui::Ui, model: &AppModel, theme: &Theme, out: &mut Vec<UiAction>) {
    let c = &model.onboarding.cloud;
    ui.horizontal(|ui| {
        for p in CloudProvider::ALL {
            if ui.radio(c.provider == p, p.name()).clicked() {
                send(out, A::Provider(p));
            }
        }
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Get a key at").color(color(theme.colors.text_muted)));
        ui.hyperlink(c.provider.key_url());
    });
    ui.horizontal(|ui| {
        if let Some(k) = field(ui, "API key", c.key.expose(), "Paste your API key", true) {
            send(out, A::Key(ApiKey::new(k)));
        }
        if ui
            .add_enabled(!c.check.is_running(), egui::Button::new("Test"))
            .on_hover_text("Check the key and list the models it can use")
            .clicked()
        {
            send(out, A::TestKey);
        }
    });
    if let Some(src) = &c.saved_key {
        muted(ui, theme, format!("Or leave it empty to use {src}."));
    }
    check_line(ui, &c.check, "The key works.", theme);
    if c.listing {
        ui.horizontal(|ui| {
            ui.add(Spinner::row());
            ui.label("Loading the model list…");
        });
    }
    model_picker(
        ui,
        "cloud-model",
        &c.models,
        c.model.as_ref(),
        out,
        A::CloudModel,
    );
}

fn server(ui: &mut egui::Ui, model: &AppModel, theme: &Theme, out: &mut Vec<UiAction>) {
    let s = &model.onboarding.server;
    egui::Grid::new("server-form")
        .num_columns(2)
        .spacing([8.0, 6.0])
        .show(ui, |ui| {
            if let Some(u) = field(ui, "Address", &s.url, "http://127.0.0.1:1234/v1", false) {
                send(out, A::ServerUrl(u));
            }
            ui.end_row();
            if let Some(k) = field(ui, "API key", s.key.expose(), "only if it needs one", true) {
                send(out, A::ServerKey(ApiKey::new(k)));
            }
            ui.end_row();
            if let Some(n) = field(ui, "Name", &s.name, "lmstudio", false) {
                send(out, A::ServerName(n));
            }
            ui.end_row();
        });
    match s.name_problem() {
        Some(p) => ui.label(RichText::new(p).color(color(theme.colors.error))),
        None => ui.label(
            RichText::new(format!(
                "Saved as [providers.{}] in config.toml.",
                s.name.trim()
            ))
            .color(color(theme.colors.text_muted)),
        ),
    };
    ui.add_space(4.0);
    if ui
        .add_enabled(!s.check.is_running(), egui::Button::new("Connect"))
        .on_hover_text("Ask the server which models it has")
        .clicked()
    {
        send(out, A::TestServer);
    }
    check_line(ui, &s.check, "The server answered.", theme);
    model_picker(
        ui,
        "server-model",
        &s.models,
        s.model.as_ref(),
        out,
        A::ServerModel,
    );
}

fn project(ui: &mut egui::Ui, model: &AppModel, theme: &Theme, out: &mut Vec<UiAction>) {
    let f = &model.onboarding.project;
    ui.label(RichText::new("Pick a project folder").size(16.0).strong());
    ui.add_space(4.0);
    muted(
        ui,
        theme,
        "LOW works in one folder at a time. It reads the files there and asks before it runs \
         a command or changes a file.",
    );
    ui.add_space(8.0);
    for p in model.projects.iter().take(8) {
        let r = ui
            .radio(f.existing.as_ref() == Some(&p.id), &p.name)
            .on_hover_text(p.path.display().to_string());
        if r.clicked() {
            send(out, A::ChooseProject(p.id.clone()));
        }
    }
    ui.horizontal(|ui| {
        if ui.button("Choose a folder…").clicked() {
            send(out, A::PickFolder);
        }
        if let Some(path) = &f.path {
            ui.label(RichText::new(path.display().to_string()).monospace());
        }
    });
    footer(ui, "Open", f.is_chosen(), out, A::Finish);
}
