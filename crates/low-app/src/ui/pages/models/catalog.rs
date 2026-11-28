//! The model manager's Catalog view (ui-spec.md 6.5): the suggested models smallest
//! first, each row opening on its files and how each would run here; the models too big
//! for this computer folded into a last row.

use super::{fit_chip, text};
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::theme::{self, Fit as TextFit, Type, look};
use crate::ui::widgets::{Button, Card, Chip, FitChip, Spinner};
use egui::{
    Align, Frame, Layout, Margin, Rect, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo,
    pos2, vec2,
};
use low_types::overview::{CatalogEntry, Fit};
use low_view::app::{FileList, ModelsAction, ModelsState, UiAction, file_fit, recommended_because};
use low_view::format;

/// Row heights: models 48, the folded row 40, the file table's rows 28.
const ROW: f32 = 48.0;
const FOLDED: f32 = 40.0;
const FILE_ROW: f32 = 28.0;
/// The columns after the name: licence, size, fit and action, 12 apart.
const DISCLOSURE_W: f32 = 16.0;
const LICENCE_W: f32 = 80.0;
const SIZE_W: f32 = 84.0;
const FIT_W: f32 = 76.0;
const ACTION_W: f32 = 104.0;
const GAP: f32 = 12.0;
/// The file table sits 40 in from the left, 12 from the right and the bottom.
const TABLE_LEFT: f32 = 40.0;

/// Why a model that is too big cannot be downloaded.
const TOO_BIG: &str = "It needs more memory than this computer has.";

pub fn show(ui: &mut Ui, s: &ModelsState, out: &mut Vec<UiAction>) {
    let (fitting, too_big) = s.catalog();
    Card::new().show(ui, |ui| {
        let mut first = true;
        let mut sep = |ui: &mut Ui| {
            if !first {
                Card::separator(ui);
            }
            first = false;
        };
        for c in &fitting {
            sep(ui);
            entry(ui, s, c, false, out);
        }
        if s.show_too_big {
            for c in &too_big {
                sep(ui);
                entry(ui, s, c, true, out);
            }
        } else if !too_big.is_empty() {
            sep(ui);
            folded(ui, too_big.len(), out);
        }
    });
}

/// The quick fit, or after the row was opened the fit of the file LOW recommends.
fn shown_fit(s: &ModelsState, c: &CatalogEntry) -> Fit {
    match s.files.get(&c.id) {
        Some(FileList::Ready(f)) => f
            .recommended
            .and_then(|i| f.files.get(i))
            .map_or(c.fit, |r| r.fit),
        _ => c.fit,
    }
}

fn entry(ui: &mut Ui, s: &ModelsState, c: &CatalogEntry, too_big: bool, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let col = look.colors();
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, ROW), Sense::hover());
    let inner = rect.shrink2(vec2(GAP, 0.0));
    let mut x = inner.right();
    let mut column = |width: f32| {
        let r = Rect::from_min_max(pos2(x - width, inner.top()), pos2(x, inner.bottom()));
        x -= width + GAP;
        r
    };
    let action = column(ACTION_W);
    let fit = column(FIT_W);
    let size = column(SIZE_W);
    let licence = column(LICENCE_W);
    let name = Rect::from_min_max(inner.min, pos2(x, inner.bottom()));

    // The disclosure and the name open the row.
    let open = s.open.contains(&c.id);
    let id = ui.scope_id().with(("catalog-row", &c.id));
    let resp = ui.interact(name, id, Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(name.expand2(vec2(GAP, 0.0)), theme::corner(0.0), col.hover);
    }
    let chevron = if open {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    icons::paint(
        ui.painter(),
        chevron,
        pos2(name.left() + DISCLOSURE_W / 2.0, name.center().y),
        look.tokens().size.fixed.icon,
        col.text_muted,
    );
    let tx = name.left() + DISCLOSURE_W + GAP;
    let tw = (name.right() - tx).max(0.0);
    let title = look.layout(
        ui.ctx(),
        &c.name,
        Type::UiMedium,
        col.text,
        TextFit::Truncate(tw),
    );
    let about = look.layout(
        ui.ctx(),
        &c.about,
        Type::Small,
        col.text_muted,
        TextFit::Truncate(tw),
    );
    let th = title.size().y + about.size().y;
    let top = name.center().y - th / 2.0;
    let title_h = title.size().y;
    ui.painter().galley(pos2(tx, top), title, col.text);
    ui.painter()
        .galley(pos2(tx, top + title_h), about, col.text_muted);
    if resp.has_focus() && theme::focus_visible(ui.ctx()) {
        ui.painter().rect_stroke(
            name,
            theme::corner(look.tokens().radius.sm),
            Stroke::new(look.tokens().stroke.focus, col.accent),
            StrokeKind::Inside,
        );
    }
    let label = c.name.clone();
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    ui.ctx()
        .accesskit_node_builder(resp.id, |n| n.set_expanded(open));
    if resp.clicked() {
        out.push(UiAction::Models(ModelsAction::ToggleRow(c.id.clone())));
    }

    let mut cell = |r: Rect, layout: Layout, add: &mut dyn FnMut(&mut Ui)| {
        let mut child = ui.new_child(UiBuilder::new().max_rect(r).layout(layout));
        add(&mut child);
    };
    let left = Layout::left_to_right(Align::Center);
    let right = Layout::right_to_left(Align::Center);
    cell(licence, left, &mut |ui| {
        ui.add(Chip::new(c.license.as_str()).quiet());
    });
    cell(size, right, &mut |ui| {
        let gb = format::bytes((c.smallest_gb * 1e9).round() as u64);
        text(ui, &format!("from {gb}"), Type::Small, col.text_muted);
    });
    cell(fit, left, &mut |ui| {
        let chip = match s.files.get(&c.id) {
            Some(FileList::Reading) => FitChip::Checking,
            _ => fit_chip(shown_fit(s, c)),
        };
        ui.add(chip);
    });
    cell(action, right, &mut |ui| {
        if c.installed {
            text(ui, "Installed", Type::Small, col.text_muted);
            super::icon(ui, Glyph::Check, col.success);
        } else if s.downloading(c) {
            text(ui, "Downloading", Type::Small, col.text_muted);
            ui.add(Spinner::row());
        } else {
            let b = Button::new("Download").small();
            let b = if too_big { b.disabled(TOO_BIG) } else { b };
            if ui.add(b).clicked() {
                out.push(UiAction::Models(ModelsAction::Download {
                    spec: c.id.clone(),
                    file: None,
                }));
            }
        }
    });

    if open {
        Frame::new()
            .inner_margin(Margin {
                left: TABLE_LEFT as i8,
                right: GAP as i8,
                top: 0,
                bottom: GAP as i8,
            })
            .show(ui, |ui| {
                file_table(ui, s, &c.id, &c.repo, out);
            });
    }
}

/// "5 larger models are hidden: …", a "Too big" chip and "Show".
fn folded(ui: &mut Ui, n: usize, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let col = look.colors();
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, FOLDED), Sense::hover());
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(vec2(GAP, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let what = if n == 1 {
        "1 larger model is hidden: it needs more memory than this computer has.".to_string()
    } else {
        format!("{n} larger models are hidden: they need more memory than this computer has.")
    };
    text(&mut child, &what, Type::Small, col.text_muted);
    child.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if ui.add(Button::new("Show").ghost().small()).clicked() {
            out.push(UiAction::Models(ModelsAction::ShowTooBig(true)));
        }
        ui.add(FitChip::TooBig);
    });
}

/// A repository's files: the table, then "Download <size>" for the picked file and why
/// the recommended one is recommended. `spec` is what the download asks for. True when
/// the download was started.
pub(crate) fn file_table(
    ui: &mut Ui,
    s: &ModelsState,
    key: &str,
    spec: &str,
    out: &mut Vec<UiAction>,
) -> bool {
    let look = look(ui);
    let t = look.tokens();
    let col = look.colors();
    let mut started = false;
    Frame::new()
        .fill(col.background)
        .stroke(Stroke::new(t.stroke.hairline, col.border_subtle))
        .corner_radius(theme::corner(t.radius.sm))
        .inner_margin(Margin::same(t.space.sp8 as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            let files = match s.files.get(key) {
                None | Some(FileList::Reading) => {
                    ui.horizontal(|ui| {
                        ui.add(Spinner::row());
                        text(ui, "Reading the file list", Type::Small, col.text_muted);
                    });
                    return;
                }
                Some(FileList::Failed(e)) => {
                    super::wrapped(ui, e, Type::Small, col.error);
                    return;
                }
                Some(FileList::Ready(f)) => f,
            };
            let installed = installed_files(s);
            let picked = s.picked(key);
            let w = ui.available_width();
            let size_w = 64.0;
            let fit_w = 216.0;
            let file_w = (w - 16.0 - size_w - fit_w - 3.0 * GAP).max(0.0);
            // The head row.
            let (head, _) = ui.allocate_exact_size(vec2(w, FILE_ROW), Sense::hover());
            let mut x = head.left() + 16.0 + GAP;
            for (name, width) in [
                ("File", file_w),
                ("Size", size_w),
                ("On this computer", fit_w),
            ] {
                let g = look.layout(ui.ctx(), name, Type::Small, col.text_muted, TextFit::Extend);
                let h = g.size().y;
                ui.painter()
                    .galley(pos2(x, head.center().y - h / 2.0), g, col.text_muted);
                x += width + GAP;
            }
            for (i, f) in files.files.iter().enumerate() {
                let (rect, _) = ui.allocate_exact_size(vec2(w, FILE_ROW), Sense::hover());
                let first_part = f.label.split(" (").next().unwrap_or(&f.label);
                let here = installed.iter().any(|n| n == first_part);
                let on = picked == Some(i);
                let resp = ui.interact(rect, ui.scope_id().with(("file", key, i)), Sense::click());
                if resp.hovered() {
                    ui.painter()
                        .rect_filled(rect, theme::corner(0.0), col.hover);
                }
                let y = rect.center().y;
                let mark = pos2(rect.left() + 8.0, y);
                if here {
                    icons::paint(
                        ui.painter(),
                        Glyph::Check,
                        mark,
                        t.size.fixed.icon,
                        col.success,
                    );
                } else {
                    let ring = if on { col.accent } else { col.border_strong };
                    ui.painter()
                        .circle_stroke(mark, 6.0, Stroke::new(t.stroke.hairline, ring));
                    if on {
                        ui.painter().circle_filled(mark, 3.0, col.accent);
                    }
                }
                let mut x = rect.left() + 16.0 + GAP;
                let g = look.layout(
                    ui.ctx(),
                    &f.label,
                    Type::CodeSmall,
                    col.text,
                    TextFit::Truncate(file_w),
                );
                let gh = g.size().y;
                let gw = g.size().x;
                ui.painter().galley(pos2(x, y - gh / 2.0), g, col.text);
                if files.recommended == Some(i) {
                    let mut child = ui.new_child(
                        UiBuilder::new()
                            .max_rect(Rect::from_min_max(
                                pos2(x + gw.min(file_w) + t.space.sp8, rect.top()),
                                pos2(x + file_w, rect.bottom()),
                            ))
                            .layout(Layout::left_to_right(Align::Center)),
                    );
                    child.add(Chip::new("Recommended").accent());
                }
                x += file_w + GAP;
                let g = look.layout_numbers(
                    ui.ctx(),
                    format::bytes(f.size),
                    Type::Small,
                    col.text_muted,
                    TextFit::Extend,
                );
                let gh = g.size().y;
                ui.painter()
                    .galley(pos2(x, y - gh / 2.0), g, col.text_muted);
                x += size_w + GAP;
                let (glyph, ink) = match f.fit {
                    Fit::Fits => (Some(Glyph::Check), col.success),
                    Fit::Tight => (None, col.warning),
                    Fit::NoFit => (Some(Glyph::Cross), col.error),
                    Fit::Unknown => (None, col.text_muted),
                };
                let gx = x + 6.0;
                match glyph {
                    Some(g) => {
                        icons::paint(ui.painter(), g, pos2(gx, y), t.size.fixed.status_glyph, ink)
                    }
                    None if f.fit == Fit::Tight => icons::paint(
                        ui.painter(),
                        Icon::Alert,
                        pos2(gx, y),
                        t.size.fixed.status_glyph,
                        ink,
                    ),
                    None => {}
                }
                let words = file_fit(f);
                let g = look.layout(
                    ui.ctx(),
                    &words,
                    Type::Small,
                    col.text_muted,
                    TextFit::Truncate(fit_w - 16.0),
                );
                let gh = g.size().y;
                ui.painter()
                    .galley(pos2(x + 16.0, y - gh / 2.0), g, col.text_muted);
                let label = f.label.clone();
                resp.widget_info(|| {
                    let mut info = WidgetInfo::labeled(Role::RadioButton, !here, &label);
                    info.selected = Some(on);
                    info
                });
                if resp.clicked() && !here {
                    out.push(UiAction::Models(ModelsAction::PickFile {
                        row: key.to_string(),
                        file: i,
                    }));
                }
            }
            // The foot: the download of the picked file, and why the recommended one.
            ui.add_space(t.space.sp8);
            ui.horizontal(|ui| {
                if let Some(f) = picked.and_then(|i| files.files.get(i)) {
                    let first_part = f.label.split(" (").next().unwrap_or(&f.label);
                    let here = installed.iter().any(|n| n == first_part);
                    let label = format!("Download {}", format::bytes(f.size));
                    let b = Button::new(label).primary().small();
                    let b = if here {
                        b.disabled("It is installed already.")
                    } else {
                        b
                    };
                    if ui.add(b).clicked() {
                        out.push(UiAction::Models(ModelsAction::Download {
                            spec: spec.to_string(),
                            file: Some(f.label.clone()),
                        }));
                        started = true;
                    }
                }
                if let Some(why) = recommended_because(files) {
                    text(ui, &why, Type::Small, col.text_muted);
                }
            });
        });
    started
}

/// The file names of the installed models.
fn installed_files(s: &ModelsState) -> Vec<String> {
    s.overview
        .iter()
        .flat_map(|o| &o.installed)
        .filter_map(|m| {
            std::path::Path::new(&m.path)
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
        })
        .collect()
}
