//! The trust dialog (ui-spec.md, workspace trust): "Trust this folder?" before the first
//! session of a folder that is undecided and has its own settings or commands. "Don't
//! trust" is the default and what Esc does.
//!
//! Seam S2: TRUST draws it from `AppModel::trust`. Until then nothing is asked.

use egui::Context;
use low_view::app::{AppModel, UiAction};

/// Draw the dialog while the model asks about a folder; the answer goes to `out` as
/// `UiAction::Trust`.
pub fn dialog(_ctx: &Context, _model: &AppModel, _out: &mut Vec<UiAction>) {}
