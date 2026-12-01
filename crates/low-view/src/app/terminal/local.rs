//! Local models (plan-tui-settings 3). Not built yet: lane VIEW-A writes this page, after the
//! pattern of `general.rs` and `context.rs`.

use super::{Detail, Input, Item, Page, Step, TerminalState, rows};
use crate::app::model::AppModel;
use crate::app::settings::Section;

pub(crate) fn items(_m: &AppModel, _t: &TerminalState) -> Vec<Item> {
    rows::not_built(Page::Section(Section::LocalModels))
}

pub(crate) fn detail(_m: &AppModel, _t: &TerminalState, item: &Item) -> Detail {
    Detail {
        title: item.label.clone(),
        ..Detail::default()
    }
}

pub(crate) fn input(_m: &AppModel, _t: &mut TerminalState, _item: &Item, _input: Input) -> Step {
    Step::Nothing
}
