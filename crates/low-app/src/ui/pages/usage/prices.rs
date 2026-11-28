//! "Prices…" (ui-spec.md 6.13): the resolved price table, yours, fetched and LOW's, each
//! with its date and page, and the problems of your rows. Its head says how old the prices
//! are; "Check for latest prices" asks LOW's own table once, and is disabled while this
//! build has no prices address.

use crate::ui::pages::models::{text, wrapped};
use crate::ui::theme::{Type, look_of};
use crate::ui::widgets::{Dialog, DialogAction, DialogOutcome, Spinner, scroll};
use egui::Context;
use low_types::PriceOrigin;
use low_view::app::usage::UsageAction;
use low_view::app::{AppModel, UiAction};
use low_view::usage::{self as words};

pub const TITLE: &str = "Prices";
pub const CHECK: &str = "Check for latest prices";

fn origin(o: PriceOrigin) -> &'static str {
    match o {
        PriceOrigin::User => "yours",
        PriceOrigin::Fetched => "fetched",
        PriceOrigin::Shipped => "LOW's",
        PriceOrigin::Fixed => "fixed",
    }
}

pub(super) fn dialog(ctx: &Context, model: &AppModel, out: &mut Vec<UiAction>) {
    let u = &model.usage;
    if !u.prices_open {
        return;
    }
    let look = look_of(ctx);
    let c = look.colors();
    let today = words::today(model.clock.unix, model.clock.utc_offset);
    let list = u.prices.as_ref();
    let head = list.map(|l| {
        let as_of = l.as_of.as_deref().unwrap_or(&l.version);
        words::prices_as_of(as_of, l.updated.as_deref(), &today)
    });
    let can_update = list.is_some_and(|l| l.can_update);
    let check = if can_update {
        DialogAction::other(CHECK)
    } else {
        DialogAction::other(CHECK).disabled(words::NOT_CONFIGURED)
    };
    let mut d = Dialog::new("usage-prices", TITLE)
        .action(DialogAction::cancel("Close"))
        .action(check);
    if let Some(h) = &head {
        d = d.text(h.clone());
    }
    let shown = d.show(ctx, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        let Some(l) = list else {
            ui.add(Spinner::row());
            return;
        };
        if !can_update {
            text(ui, words::NOT_CONFIGURED, Type::Small, c.text_muted);
        }
        match &u.update_note {
            Some(Ok(n)) => wrapped(ui, n, Type::Small, c.text),
            Some(Err(e)) => wrapped(ui, e, Type::Small, c.error),
            None if u.updating => ui.add(Spinner::row()),
            None => ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover()),
        };
        for p in &l.problems {
            wrapped(ui, p, Type::Small, c.warning);
        }
        let area = egui::ScrollArea::vertical()
            .id_salt("usage-prices-rows")
            .max_height(320.0);
        scroll::show(ui, area, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for row in &l.prices {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let name = format!("{}/{} · {}", row.provider, row.model, origin(row.origin));
                    text(ui, &name, Type::CodeSmall, c.text);
                    let mut facts = words::rate_words(&row.rate);
                    if let Some(s) = &row.source {
                        facts.push_str(&format!(" · {s}"));
                    }
                    wrapped(ui, &facts, Type::Small, c.text_muted);
                });
            }
        });
    });
    match shown {
        Some(DialogOutcome::Action(1)) => out.push(UiAction::Usage(UsageAction::UpdatePrices)),
        Some(_) => out.push(UiAction::Usage(UsageAction::Prices(false))),
        None => {}
    }
}
