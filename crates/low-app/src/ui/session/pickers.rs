//! The composer's controls (ui-spec.md 5.17): the add menu and the mode, model and effort
//! pickers. Their menus always open above.
//!
//! - **Add** (`plus`): "Mention a file @", "Command /", "Remember a note in LOW.md #".
//! - **Mode**: `shield` and the permission mode, its label coloured by how much LOW may do
//!   unasked (Plan `accent`, Ask `text`, Accept edits `warning`, Auto `error`); items with a
//!   description, Auto only when allowed, and "Shift+Tab cycles" last. Sends `Op::SetMode`.
//! - **Model**: where the model runs (`chip`, `cloud`, `server`) and its name without the
//!   provider; groups "On this computer", "Cloud", "Servers", then "Manage models". Changing
//!   the model in a session with turns starts a new session (11.4 D12).
//! - **Effort**: "Effort: medium"; Default and the levels the model accepts (all six when
//!   that is not known, 11.4 D6), and a line with the price of a change. Hidden for a model
//!   without a reasoning control. Sends `Op::SetReasoning`.

use crate::OpSink;
use crate::ui::a11y::names;
use crate::ui::icons::Icon;
use crate::ui::widgets::picker::Tone;
use crate::ui::widgets::{IconButton, Keys, Menu, MenuEntry, MenuItem, Picker};
use egui::{Response, Ui};
use low_types::{ContextMeter, Op, PermissionMode, ReasoningControl, ReasoningLevel};
use low_view::format;
use std::borrow::Cow;

/// The permission modes in their menu's order, with their descriptions (ui-spec.md 5.17).
pub const MODES: [(PermissionMode, &str, &str); 4] = [
    (
        PermissionMode::Plan,
        "Plan",
        "Read-only. LOW proposes, you decide.",
    ),
    (PermissionMode::Ask, "Ask", "Edits and commands ask first."),
    (
        PermissionMode::AcceptEdits,
        "Accept edits",
        "Edits inside the project run. Commands still ask.",
    ),
    (
        PermissionMode::Auto,
        "Auto",
        "Everything runs except high-risk actions.",
    ),
];

/// The mode menu's last line.
pub const MODE_NOTE: &str = "Shift+Tab cycles";

/// A mode's name in the picker.
pub fn mode_label(mode: PermissionMode) -> &'static str {
    MODES
        .iter()
        .find(|(m, _, _)| *m == mode)
        .map_or("Ask", |(_, l, _)| l)
}

/// The colour of the mode picker's label: how much LOW may do unasked.
pub fn mode_tone(mode: PermissionMode) -> Tone {
    match mode {
        PermissionMode::Plan => Tone::Accent,
        PermissionMode::Ask => Tone::Text,
        PermissionMode::AcceptEdits => Tone::Warning,
        PermissionMode::Auto => Tone::Error,
    }
}

/// The modes the picker offers: Auto only when it is allowed.
pub fn modes(auto_allowed: bool) -> Vec<(PermissionMode, &'static str, &'static str)> {
    MODES
        .iter()
        .copied()
        .filter(|(m, _, _)| *m != PermissionMode::Auto || auto_allowed)
        .collect()
}

/// The mode picker. A choice sends `Op::SetMode`. `icon_only` in a compact window.
pub fn mode_picker(
    ui: &mut Ui,
    mode: PermissionMode,
    auto_allowed: bool,
    icon_only: bool,
    enabled: bool,
    sink: &dyn OpSink,
) -> Response {
    let offered = modes(auto_allowed);
    let entries: Vec<MenuEntry> = offered
        .iter()
        .map(|(_, label, description)| MenuItem::new(*label).description(*description).into())
        .chain([MenuEntry::note(MODE_NOTE)])
        .collect();
    let mut value = offered.iter().position(|(m, _, _)| *m == mode).unwrap_or(0);
    let shown = value;
    let label = if icon_only { "" } else { mode_label(mode) };
    let resp = ui.add(
        Picker::new(names::PERMISSION_MODE, label, &entries, &mut value)
            .icon(Icon::Shield)
            .tone(mode_tone(mode))
            .above()
            .enabled(enabled),
    );
    if icon_only {
        let current = mode_label(mode).to_string();
        ui.ctx()
            .accesskit_node_builder(resp.id, |n| n.set_value(current));
    }
    if value != shown
        && let Some((m, _, _)) = offered.get(value)
    {
        sink.send(Op::SetMode { mode: *m });
    }
    resp
}

/// Where a model runs, which its icon tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// On this computer: `chip`.
    ThisComputer,
    /// A cloud provider: `cloud`.
    Cloud,
    /// A server the user runs: `server`.
    Server,
}

impl Place {
    pub fn icon(self) -> Icon {
        match self {
            Place::ThisComputer => Icon::Chip,
            Place::Cloud => Icon::Cloud,
            Place::Server => Icon::Server,
        }
    }

    /// The model menu's group head.
    pub fn group(self) -> &'static str {
        match self {
            Place::ThisComputer => "On this computer",
            Place::Cloud => "Cloud",
            Place::Server => "Servers",
        }
    }
}

/// A model the picker offers.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelChoice<'a> {
    /// `provider/model`.
    pub id: Cow<'a, str>,
    pub place: Place,
    /// At the right of a local model: "Ready", "Stopped", or its fit.
    pub state: Option<Cow<'a, str>>,
}

impl ModelChoice<'_> {
    /// The name without the provider.
    pub fn name(&self) -> &str {
        model_name(&self.id)
    }
}

/// A model's name without its provider: `local/bonsai-2.5-27b` is `bonsai-2.5-27b`.
pub fn model_name(id: &str) -> &str {
    id.split_once('/').map_or(id, |(_, m)| m)
}

/// What the model picker asks the session for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelAction {
    /// Use another model: in a session with turns, in a new session (11.4 D12); otherwise
    /// the session reopens with it.
    Use { model: String, new_session: bool },
    /// "Manage models".
    Manage,
}

/// The model menu's entries, and the index of each entry's model.
fn model_entries<'a>(
    current: &'a str,
    place: Place,
    choices: &'a [ModelChoice<'a>],
    has_turns: bool,
) -> (Vec<MenuEntry<'a>>, Vec<Option<Cow<'a, str>>>) {
    let mut listed: Vec<ModelChoice<'a>> = choices.to_vec();
    if !listed.iter().any(|m| m.id == current) {
        listed.insert(
            0,
            ModelChoice {
                id: Cow::Borrowed(current),
                place,
                state: None,
            },
        );
    }
    let mut entries = Vec::new();
    let mut models = Vec::new();
    for group in [Place::ThisComputer, Place::Cloud, Place::Server] {
        let in_group: Vec<&ModelChoice> = listed.iter().filter(|m| m.place == group).collect();
        if in_group.is_empty() {
            continue;
        }
        entries.push(MenuEntry::head(group.group()));
        models.push(None);
        for m in in_group {
            let mut item = MenuItem::new(m.name().to_string());
            if let Some(s) = &m.state {
                item = item.value(s.to_string());
            }
            if has_turns && m.id != current {
                item = item.description("Starts a new session");
            }
            entries.push(item.into());
            models.push(Some(m.id.clone()));
        }
    }
    entries.push(MenuEntry::Separator);
    models.push(None);
    entries.push(MenuEntry::item("Manage models"));
    models.push(None);
    (entries, models)
}

/// The model picker. `current` is `provider/model`; `choices` the models to offer (the
/// current one is added when missing).
pub fn model_picker(
    ui: &mut Ui,
    current: &str,
    place: Place,
    choices: &[ModelChoice<'_>],
    has_turns: bool,
    icon_only: bool,
    enabled: bool,
) -> (Response, Option<ModelAction>) {
    let (entries, models) = model_entries(current, place, choices, has_turns);
    let mut value = models
        .iter()
        .position(|m| m.as_deref() == Some(current))
        .unwrap_or(0);
    let shown = value;
    let name = model_name(current);
    let label = if icon_only { "" } else { name };
    let resp = ui.add(
        Picker::new(names::MODEL, label, &entries, &mut value)
            .icon(place.icon())
            .above()
            .enabled(enabled),
    );
    if icon_only {
        let current = name.to_string();
        ui.ctx()
            .accesskit_node_builder(resp.id, |n| n.set_value(current));
    }
    let action = (value != shown).then(|| match &models[value] {
        Some(m) => ModelAction::Use {
            model: m.to_string(),
            new_session: has_turns,
        },
        None => ModelAction::Manage,
    });
    (resp, action)
}

/// The levels the effort picker offers, lowest first: those the model accepts, or all six
/// when that is not known; `None` when the model has no reasoning control (no picker).
pub fn effort_levels(control: Option<&ReasoningControl>) -> Option<Vec<ReasoningLevel>> {
    match control {
        None => Some(ReasoningLevel::ALL.to_vec()),
        Some(c) if !c.adjustable => None,
        Some(c) => Some(c.levels.clone()),
    }
}

/// An effort's name in the menu: Default (the model's own), Off, Low, Medium, High, Extra
/// high, Max.
pub fn effort_name(level: Option<ReasoningLevel>) -> &'static str {
    match level {
        None => "Default",
        Some(ReasoningLevel::Off) => "Off",
        Some(ReasoningLevel::Low) => "Low",
        Some(ReasoningLevel::Medium) => "Medium",
        Some(ReasoningLevel::High) => "High",
        Some(ReasoningLevel::XHigh) => "Extra high",
        Some(ReasoningLevel::Max) => "Max",
    }
}

/// The effort picker's label: "Effort: medium".
pub fn effort_label(level: Option<ReasoningLevel>) -> String {
    format!("Effort: {}", effort_name(level).to_lowercase())
}

/// What a change of effort costs, as the menu's last line says it: a new context epoch is
/// read again. Nothing when nothing was sent yet, which costs nothing.
pub fn effort_price(local: bool, meter: &ContextMeter, has_turns: bool) -> Option<String> {
    if !has_turns {
        return None;
    }
    if local {
        (meter.full_reread_secs > 0.0 && meter.read_tps > 0.0).then(|| {
            format!(
                "The model re-reads the conversation: about {}",
                format::estimate(f64::from(meter.full_reread_secs))
            )
        })
    } else {
        Some("The provider's cache is rebuilt on the next request".to_string())
    }
}

/// The effort entries: Default, then the levels, with `price` as the last line.
fn effort_entries<'a>(levels: &[ReasoningLevel], price: Option<&'a str>) -> Vec<MenuEntry<'a>> {
    std::iter::once(None)
        .chain(levels.iter().copied().map(Some))
        .map(|l| MenuEntry::item(effort_name(l)))
        .chain(price.map(MenuEntry::note))
        .collect()
}

/// The effort picker, unless the model has no reasoning control. A choice sends
/// `Op::SetReasoning`.
pub fn effort_picker(
    ui: &mut Ui,
    current: Option<ReasoningLevel>,
    control: Option<&ReasoningControl>,
    price: Option<&str>,
    enabled: bool,
    sink: &dyn OpSink,
) -> Option<Response> {
    let levels = effort_levels(control)?;
    let entries = effort_entries(&levels, price);
    let options: Vec<Option<ReasoningLevel>> = std::iter::once(None)
        .chain(levels.iter().copied().map(Some))
        .collect();
    let mut value = options.iter().position(|o| *o == current).unwrap_or(0);
    let shown = value;
    let resp = ui.add(
        Picker::new(
            names::REASONING_EFFORT,
            effort_label(current),
            &entries,
            &mut value,
        )
        .above()
        .enabled(enabled),
    );
    if value != shown
        && let Some(level) = options.get(value)
    {
        sink.send(Op::SetReasoning { level: *level });
    }
    Some(resp)
}

/// What the add menu inserts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddChoice {
    /// "Mention a file": `@`, and file completion.
    Mention,
    /// "Command": `/`, and command completion.
    Command,
    /// "Remember a note in LOW.md": `# `.
    Note,
}

/// The add menu's own items.
pub const ADD_ITEMS: [(&str, &str, AddChoice); 3] = [
    ("Mention a file", "@", AddChoice::Mention),
    ("Command", "/", AddChoice::Command),
    ("Remember a note in LOW.md", "#", AddChoice::Note),
];

/// What was chosen in the add menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddAction {
    Insert(AddChoice),
    /// In a compact window the effort levels are in this menu (ui-spec.md 4.5).
    Effort(Option<ReasoningLevel>),
}

/// The add button and its menu. `effort` puts the effort levels in it (a compact window):
/// the current one, the levels offered, and the price line.
pub fn add_menu(
    ui: &mut Ui,
    effort: Option<(Option<ReasoningLevel>, Vec<ReasoningLevel>, Option<&str>)>,
    enabled: bool,
) -> (Response, Option<AddAction>) {
    let resp = ui.add(
        IconButton::new(Icon::Plus, names::ADD)
            .menu()
            .enabled(enabled),
    );
    let mut entries: Vec<MenuEntry> = ADD_ITEMS
        .iter()
        .map(|(label, key, _)| MenuItem::new(*label).keys(Keys::words(&[key])).into())
        .collect();
    let mut actions: Vec<Option<AddAction>> = ADD_ITEMS
        .iter()
        .map(|(_, _, c)| Some(AddAction::Insert(*c)))
        .collect();
    let mut current = None;
    if let Some((level, levels, price)) = &effort {
        entries.push(MenuEntry::Separator);
        actions.push(None);
        entries.push(MenuEntry::head(names::REASONING_EFFORT));
        actions.push(None);
        for l in std::iter::once(None).chain(levels.iter().copied().map(Some)) {
            if l == *level {
                current = Some(entries.len());
            }
            entries.push(MenuEntry::item(effort_name(l)));
            actions.push(Some(AddAction::Effort(l)));
        }
        if let Some(p) = price {
            entries.push(MenuEntry::note(*p));
            actions.push(None);
        }
    }
    let chosen = Menu::new(&entries)
        .name(names::ADD)
        .current(current)
        .above()
        .show(ui, &resp)
        .and_then(|k| actions.get(k).copied().flatten());
    (resp, chosen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_follow_the_table_of_5_17() {
        let labels: Vec<&str> = modes(false).iter().map(|m| m.1).collect();
        assert_eq!(labels, ["Plan", "Ask", "Accept edits"]);
        assert_eq!(modes(true).len(), 4);
        assert_eq!(mode_tone(PermissionMode::Plan), Tone::Accent);
        assert_eq!(mode_tone(PermissionMode::Ask), Tone::Text);
        assert_eq!(mode_tone(PermissionMode::AcceptEdits), Tone::Warning);
        assert_eq!(mode_tone(PermissionMode::Auto), Tone::Error);
        assert_eq!(mode_label(PermissionMode::AcceptEdits), "Accept edits");
    }

    #[test]
    fn effort_offers_what_the_model_accepts() {
        assert_eq!(effort_levels(None).unwrap().len(), 6);
        assert_eq!(effort_levels(Some(&ReasoningControl::fixed())), None);
        let some = ReasoningControl::levels([ReasoningLevel::Off, ReasoningLevel::High]);
        assert_eq!(
            effort_levels(Some(&some)).unwrap(),
            [ReasoningLevel::Off, ReasoningLevel::High]
        );
        assert_eq!(effort_label(Some(ReasoningLevel::Medium)), "Effort: medium");
        assert_eq!(
            effort_label(Some(ReasoningLevel::XHigh)),
            "Effort: extra high"
        );
        assert_eq!(effort_label(None), "Effort: default");
        let names: Vec<&str> = std::iter::once(None)
            .chain(ReasoningLevel::ALL.map(Some))
            .map(effort_name)
            .collect();
        assert_eq!(
            names,
            [
                "Default",
                "Off",
                "Low",
                "Medium",
                "High",
                "Extra high",
                "Max"
            ]
        );
    }

    #[test]
    fn the_price_of_a_change_of_effort() {
        let m = ContextMeter {
            read_tps: 118.0,
            full_reread_secs: 150.0,
            ..Default::default()
        };
        assert_eq!(
            effort_price(true, &m, true).as_deref(),
            Some("The model re-reads the conversation: about 2.5 min")
        );
        assert_eq!(
            effort_price(false, &m, true).as_deref(),
            Some("The provider's cache is rebuilt on the next request")
        );
        assert_eq!(effort_price(true, &m, false), None, "nothing sent yet");
    }

    #[test]
    fn the_model_menu_groups_by_place_and_ends_in_manage_models() {
        let choices = [
            ModelChoice {
                id: "local/bonsai-2.5-27b".into(),
                place: Place::ThisComputer,
                state: Some("Ready".into()),
            },
            ModelChoice {
                id: "anthropic/claude-opus-5-5".into(),
                place: Place::Cloud,
                state: None,
            },
        ];
        let (entries, models) =
            model_entries("local/bonsai-2.5-27b", Place::ThisComputer, &choices, true);
        let shown: Vec<String> = entries
            .iter()
            .map(|e| match e {
                MenuEntry::Item(i) => format!(
                    "{}{}",
                    i.label,
                    i.description
                        .as_deref()
                        .map(|d| format!(" ({d})"))
                        .unwrap_or_default()
                ),
                MenuEntry::Head(h) => format!("# {h}"),
                MenuEntry::Separator => "--".into(),
                MenuEntry::Note(n) => format!("({n})"),
            })
            .collect();
        assert_eq!(
            shown,
            [
                "# On this computer",
                "bonsai-2.5-27b",
                "# Cloud",
                "claude-opus-5-5 (Starts a new session)",
                "--",
                "Manage models"
            ]
        );
        assert_eq!(models[3].as_deref(), Some("anthropic/claude-opus-5-5"));
        assert_eq!(model_name("local/bonsai-2.5-27b"), "bonsai-2.5-27b");
    }
}
