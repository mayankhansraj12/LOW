//! The model manager's Installed view (ui-spec.md 6.5): downloads in progress, one card per
//! installed model, and the ways to add one. In low-memory mode a model whose plan leaves
//! less than 1 GB for the rest of the system has a warning banner at its card (10.3, 12.7).

use super::{catalog, downloads, model_card, text};
use crate::ui::UiCache;
use crate::ui::icons::Icon;
use crate::ui::theme::{Type, look};
use crate::ui::widgets::{
    Banner, BannerKind, Button, Dialog, DialogAction, DialogOutcome, EmptyState, TextField,
};
use egui::Ui;
use low_view::app::{
    AppModel, LOOKUP, ModelDownload, ModelState, ModelsAction, ModelsTab, UiAction,
};

/// The "Add from Hugging Face…" dialog, kept between frames.
#[derive(Default)]
struct Lookup {
    open: bool,
    text: String,
}

const LOOKUP_DIALOG: &str = "models-hf-lookup";

pub fn show(ui: &mut Ui, model: &AppModel, cache: &mut UiCache, out: &mut Vec<UiAction>) {
    let s = &model.models;
    let look = look(ui);
    let c = look.colors();
    let active: Vec<&ModelDownload> = s.active().collect();
    if !active.is_empty() {
        downloads::card(ui, s, &active, out);
    }
    let installed = s.overview.as_ref().map_or(&[][..], |o| &o.installed[..]);
    let mut remove = None;
    let lookup = cache.get::<Lookup>();
    if installed.is_empty() {
        let (mut browse, mut add) = (false, false);
        ui.add(
            EmptyState::new("No local models yet")
                .icon(Icon::Chip)
                .text("Pick one from the catalog. LOW chooses the file that fits this computer.")
                .primary("Browse the catalog", &mut browse)
                .secondary("Add a .gguf file…", &mut add),
        );
        if browse {
            out.push(UiAction::Models(ModelsAction::Tab(ModelsTab::Catalog)));
        }
        if add {
            out.push(UiAction::Models(ModelsAction::AddFile));
        }
    } else {
        let running = s.overview.as_ref().map_or(&[][..], |o| &o.running[..]);
        let low_memory = look.low_memory;
        for m in installed {
            let server = running.iter().find(|r| r.model == m.id);
            // Low-memory mode: a model that is not running and would leave little of the
            // memory (12.7). The banner sits on top of its card, with no gap.
            let stopped = matches!(
                s.state_of(&m.id),
                ModelState::Stopped | ModelState::Failed(_)
            );
            let warning = s.leaves_little(m).filter(|_| low_memory && stopped);
            if let Some(w) = warning {
                ui.add(Banner::new(BannerKind::Warning, w));
                ui.add_space(-ui.spacing().item_spacing.y);
            }
            if model_card(ui, model, m, server, true, out) {
                remove = Some(crate::ui::frame::Ask::RemoveModel {
                    id: m.id.clone(),
                    size: low_view::format::bytes(m.bytes),
                });
            }
        }
        ui.horizontal(|ui| {
            if ui.add(Button::new("Add from Hugging Face…")).clicked() {
                lookup.open = true;
            }
            if ui.add(Button::new("Add a .gguf file…")).clicked() {
                out.push(UiAction::Models(ModelsAction::AddFile));
            }
        });
        if let Some(dir) = &s.models_dir {
            text(
                ui,
                &format!("Files are kept in {dir}."),
                Type::Small,
                c.text_muted,
            );
        }
    }
    if lookup.open {
        let mut close = false;
        let outcome = Dialog::new(LOOKUP_DIALOG, "Add from Hugging Face")
            .action(DialogAction::cancel("Cancel"))
            .action(DialogAction::main("Look up"))
            .show(ui.ctx(), |ui| {
                ui.add(TextField::new(&mut lookup.text, "Repository or file address").labelled());
                if s.files.contains_key(LOOKUP) && s.lookup == lookup.text.trim() {
                    close = catalog::file_table(ui, s, LOOKUP, &s.lookup, out);
                }
            });
        match outcome {
            Some(DialogOutcome::Action(1)) => {
                out.push(UiAction::Models(ModelsAction::LookUp(lookup.text.clone())));
            }
            Some(_) => close = true,
            None => {}
        }
        if close {
            lookup.open = false;
            Dialog::reset(ui.ctx(), LOOKUP_DIALOG);
        }
    }
    if let Some(a) = remove {
        crate::ui::frame::ask(cache, a);
    }
}
