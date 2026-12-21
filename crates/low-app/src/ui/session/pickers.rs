//! The composer's controls (ui-spec.md 5.17): the add menu and the mode, model and effort
//! pickers. Their menus always open above.
//!
//! - **Add** (`plus`, tooltip "Add files, mentions and commands"): "Attach files…" with
//!   the `paperclip` and its keycap, first and with every model, then a separator and
//!   "Mention a file @", "Command /", "Remember a note in LOW.md #".
//! - **Mode**: `shield` and the permission mode, a neutral label with a state dot on the
//!   shield (Plan a filled `accent` dot, Ask none, Accept edits a hollow `warning` dot, Auto
//!   and Allow everything a filled `warning` dot; plan-frontier 3.1.3); items with a
//!   description, Auto only when allowed, Allow everything last under a separator (it asks
//!   first: the caller opens its dialog), and "Shift+Tab cycles" last. Sends `Op::SetMode`.
//! - **Model**: where the model runs (`chip`, `cloud`, `server`) and its name; every model
//!   of `models.list`, grouped as it says ("Local models" with each one's state or fit,
//!   "ChatGPT plan · <account>", the providers with a key, the servers), then "Manage
//!   models". A choice switches the session in place (`Op::SetModel`, 11.4 D12); a local
//!   model's item says what that costs.
//! - **Effort**: "Effort: medium"; Default and the levels the model accepts (all six when
//!   that is not known, 11.4 D6), and a line with the price of a change. Hidden for a model
//!   without a reasoning control. Sends `Op::SetReasoning`.

use crate::OpSink;
use crate::ui::a11y::names;
use crate::ui::icons::Icon;
use crate::ui::widgets::picker::Tone;
use crate::ui::widgets::{IconButton, Keys, Menu, MenuEntry, MenuItem, Picker};
use egui::{Response, Ui, pos2};
use low_types::{ContextMeter, Op, PermissionMode, ReasoningControl, ReasoningLevel};
use low_view::format;
use std::borrow::Cow;

/// The permission modes in their menu's order, with their descriptions (ui-spec.md 5.17).
pub const MODES: [(PermissionMode, &str, &str); 5] = [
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
    (
        PermissionMode::AllowAll,
        "Allow everything",
        "Runs without asking, except what still stops or asks.",
    ),
];

/// The width of the mode and model menus (`picker_w`, 320): a description wraps to two
/// lines in it and is never cut (ui-spec.md 5.5, plan-design-pass bug 21).
pub fn picker_w() -> f32 {
    low_view::tokens::Tokens::get().layout.picker_w
}

/// The mode menu's last line.
pub const MODE_NOTE: &str = "Shift+Tab cycles";

/// A mode's name in the picker.
pub fn mode_label(mode: PermissionMode) -> &'static str {
    MODES
        .iter()
        .find(|(m, _, _)| *m == mode)
        .map_or("Ask", |(_, l, _)| l)
}

/// The colour of the mode picker's label: neutral for every mode; the dot tells it apart.
pub fn mode_tone(_mode: PermissionMode) -> Tone {
    Tone::Text
}

/// A mode's state dot: filled or hollow, in which colour; Ask has none. Accept edits is a
/// setting, not a caution: its ring is neutral. Auto and Allow everything run commands
/// unasked and keep the warning colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeDot {
    Accent,
    Hollow,
    Warning,
}

pub fn mode_dot(mode: PermissionMode) -> Option<ModeDot> {
    match mode {
        PermissionMode::Plan => Some(ModeDot::Accent),
        PermissionMode::Ask => None,
        PermissionMode::AcceptEdits => Some(ModeDot::Hollow),
        PermissionMode::Auto | PermissionMode::AllowAll => Some(ModeDot::Warning),
    }
}

/// Paint `mode`'s dot, 6 across, at the lower right of a shield centred on `shield`.
pub fn paint_mode_dot(ui: &Ui, shield: egui::Pos2, mode: PermissionMode) {
    let Some(dot) = mode_dot(mode) else { return };
    let c = crate::ui::theme::look(ui).colors();
    let at = pos2(shield.x + 5.0, shield.y + 4.0);
    let p = ui.painter();
    // A ring of the background around it, so it reads on the shield.
    p.circle_filled(at, 4.0, c.background);
    match dot {
        ModeDot::Accent => {
            p.circle_filled(at, 3.0, c.accent);
        }
        ModeDot::Warning => {
            p.circle_filled(at, 3.0, c.warning);
        }
        ModeDot::Hollow => {
            p.circle_stroke(at, 2.5, egui::Stroke::new(1.0, c.text));
        }
    }
}

/// The modes the picker offers above its separator: Auto only when it is allowed. Allow
/// everything is offered after them ([`mode_picker`]).
pub fn modes(auto_allowed: bool) -> Vec<(PermissionMode, &'static str, &'static str)> {
    MODES
        .iter()
        .copied()
        .filter(|(m, _, _)| *m != PermissionMode::Auto || auto_allowed)
        .filter(|(m, _, _)| *m != PermissionMode::AllowAll)
        .collect()
}

/// The mode picker. A choice sends `Op::SetMode`, except Allow everything (offered with
/// `allow_all`, last, under a separator): it returns `true`, and the caller opens its
/// confirmation (`UiAction::Permissions`). `icon_only` in a compact window.
pub fn mode_picker(
    ui: &mut Ui,
    mode: PermissionMode,
    auto_allowed: bool,
    allow_all: bool,
    icon_only: bool,
    enabled: bool,
    sink: &dyn OpSink,
) -> (Response, bool) {
    let mut offered: Vec<Option<(PermissionMode, &str, &str)>> =
        modes(auto_allowed).into_iter().map(Some).collect();
    let mut entries: Vec<MenuEntry> = offered
        .iter()
        .flatten()
        .map(|(_, label, description)| MenuItem::new(*label).description(*description).into())
        .collect();
    if allow_all && let Some(all) = MODES.iter().find(|m| m.0 == PermissionMode::AllowAll) {
        entries.push(MenuEntry::Separator);
        offered.push(None);
        entries.push(MenuItem::new(all.1).description(all.2).into());
        offered.push(Some(*all));
    }
    entries.push(MenuEntry::note(MODE_NOTE));
    let mut value = offered
        .iter()
        .position(|m| m.is_some_and(|(m, _, _)| m == mode))
        .unwrap_or(0);
    let shown = value;
    let label = if icon_only { "" } else { mode_label(mode) };
    let resp = ui.add(
        Picker::new(names::PERMISSION_MODE, label, &entries, &mut value)
            .icon(Icon::Shield)
            .tone(mode_tone(mode))
            .above()
            .menu_width(picker_w())
            .enabled(enabled),
    );
    if icon_only {
        let current = mode_label(mode).to_string();
        ui.ctx()
            .accesskit_node_builder(resp.id, |n| n.set_value(current));
    }
    // The shield sits 8 in, 14 across.
    paint_mode_dot(
        ui,
        pos2(resp.rect.left() + 8.0 + 7.0, resp.rect.center().y),
        mode,
    );
    let mut all = false;
    if value != shown
        && let Some(Some((m, _, _))) = offered.get(value)
    {
        if *m == PermissionMode::AllowAll {
            all = true;
        } else {
            sink.send(Op::SetMode { mode: *m });
        }
    }
    (resp, all)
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

/// A model the picker offers, from the models to choose (`models.list`).
#[derive(Clone, Debug, PartialEq)]
pub struct ModelChoice<'a> {
    /// `provider/model`.
    pub id: Cow<'a, str>,
    /// What to call it: a display name, or the model's id without the provider.
    pub name: Cow<'a, str>,
    /// The heading it is listed under: "Local models", "ChatGPT plan · ada@example.com",
    /// "Anthropic".
    pub group: Cow<'a, str>,
    pub place: Place,
    /// At the right of a local model: "Ready", "Stopped", or its fit.
    pub state: Option<Cow<'a, str>>,
    /// Under it: what switching to it costs ("Re-reads 18K tokens · about 2.5 min").
    pub price: Option<Cow<'a, str>>,
    /// A local model's prompt-reading speed, for the price.
    pub read_tps: Option<f32>,
    /// Its second line when switching costs nothing to say: `ModelRow.hint`, or "Local ·
    /// 118 tok/s" (`low_view::app::ModelsState::picker_rows`).
    pub hint: Option<Cow<'a, str>>,
}

impl<'a> ModelChoice<'a> {
    /// A model the picker offers, by its id, under the group of its place.
    pub fn new(id: impl Into<Cow<'a, str>>, place: Place) -> Self {
        let id = id.into();
        ModelChoice {
            name: Cow::Owned(model_name(&id).to_string()),
            id,
            group: Cow::Borrowed(place.group()),
            place,
            state: None,
            price: None,
            read_tps: None,
            hint: None,
        }
    }

    /// A row of the picker's list (`ModelsState::picker`, a `PickerRow`): under its heading
    /// ("Recent", "Local models", "ChatGPT plan · ada@example.com"), with its note and hint.
    pub fn of_picker(
        group: &str,
        row: &low_types::ModelRow,
        note: Option<&str>,
        hint: Option<&str>,
    ) -> ModelChoice<'static> {
        let mut m = ModelChoice::of_row(row, note);
        m.group = Cow::Owned(group.to_string());
        m.hint = hint.map(|h| Cow::Owned(h.to_string()));
        m
    }

    /// A row of `models.list`, with what the picker says at its right.
    pub fn of_row(row: &low_types::ModelRow, state: Option<&str>) -> ModelChoice<'static> {
        use low_types::ModelRowSource as S;
        let place = match row.source {
            S::Local => Place::ThisComputer,
            S::ChatgptPlan | S::ApiKey => Place::Cloud,
            S::Server => Place::Server,
        };
        ModelChoice {
            id: Cow::Owned(row.id.clone()),
            name: Cow::Owned(row.name.clone()),
            group: Cow::Owned(row.group.clone()),
            place,
            state: state.map(|s| Cow::Owned(s.to_string())),
            price: None,
            read_tps: row.read_tps,
            hint: row.hint.clone().map(Cow::Owned),
        }
    }

    /// The name without the provider.
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// A model's name without its provider: `local/bonsai-2.5-27b` is `bonsai-2.5-27b`.
pub fn model_name(id: &str) -> &str {
    id.split_once('/').map_or(id, |(_, m)| m)
}

/// What the model picker asks the session for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelAction {
    /// Switch this session to another model (`Op::SetModel`, ui-spec.md 11.4 D12).
    Use { model: String },
    /// "Manage models": the model manager.
    Manage,
}

/// The model menu's last item.
pub const MANAGE_MODELS: &str = "Manage models";

/// The model menu's entries, and the index of each entry's model: the groups in the order
/// the models to choose come, the current model first when no group has it, then "Manage
/// models".
fn model_entries<'a>(
    current: &'a str,
    place: Place,
    choices: &'a [ModelChoice<'a>],
) -> (Vec<MenuEntry<'a>>, Vec<Option<Cow<'a, str>>>) {
    let mut listed: Vec<&ModelChoice<'a>> = choices.iter().collect();
    let missing;
    if !listed.iter().any(|m| m.id == current) {
        missing = ModelChoice::new(current, place);
        listed.insert(0, &missing);
    }
    let mut groups: Vec<&str> = Vec::new();
    for m in &listed {
        if !groups.contains(&m.group.as_ref()) {
            groups.push(&m.group);
        }
    }
    let mut entries = Vec::new();
    let mut models = Vec::new();
    for group in groups {
        entries.push(MenuEntry::head(group.to_string()));
        models.push(None);
        for m in listed.iter().filter(|m| m.group == group) {
            let mut item = MenuItem::new(m.name().to_string());
            if let Some(s) = &m.state {
                item = item.value(s.to_string());
            }
            if m.id != current
                && let Some(p) = &m.price
            {
                item = item.description(p.to_string());
            } else if let Some(h) = &m.hint {
                item = item.description(h.to_string());
            }
            entries.push(item.into());
            models.push(Some(Cow::Owned(m.id.to_string())));
        }
    }
    entries.push(MenuEntry::Separator);
    models.push(None);
    entries.push(MenuEntry::item(MANAGE_MODELS));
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
    icon_only: bool,
    enabled: bool,
) -> (Response, Option<ModelAction>) {
    let (entries, models) = model_entries(current, place, choices);
    let mut value = models
        .iter()
        .position(|m| m.as_deref() == Some(current))
        .unwrap_or(0);
    let shown = value;
    let name = choices
        .iter()
        .find(|m| m.id == current)
        .map_or(model_name(current), |m| m.name());
    let label = if icon_only { "" } else { name };
    let resp = ui.add(
        Picker::new(names::MODEL, label, &entries, &mut value)
            .icon(place.icon())
            .above()
            .menu_width(picker_w())
            .enabled(enabled),
    );
    ui.ctx()
        .data_mut(|d| d.insert_temp(model_picker_key(), resp.id));
    if icon_only {
        let current = name.to_string();
        ui.ctx()
            .accesskit_node_builder(resp.id, |n| n.set_value(current));
    }
    let action = (value != shown).then(|| match &models[value] {
        Some(m) => ModelAction::Use {
            model: m.to_string(),
        },
        None => ModelAction::Manage,
    });
    (resp, action)
}

fn model_picker_key() -> egui::Id {
    egui::Id::unique("low-model-picker")
}

/// Open the model picker of the composer on screen ("Choose another model", 7.4).
pub fn open_model_menu(ctx: &egui::Context) {
    if let Some(id) = ctx.data(|d| d.get_temp::<egui::Id>(model_picker_key())) {
        Menu::request_open(ctx, id);
        ctx.memory_mut(|m| m.request_focus(id));
    }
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
    /// "Attach files…": the file picker.
    AttachFiles,
    /// In a compact window the effort levels are in this menu (ui-spec.md 4.5).
    Effort(Option<ReasoningLevel>),
}

/// The add menu's first item (plan-attachments 7.2), offered with every model.
pub const ATTACH_FILES_ITEM: &str = "Attach files…";
/// The Add button's tooltip.
pub const ADD_TOOLTIP: &str = "Add files, mentions and commands";
/// The add menu's width.
const ADD_MENU_W: f32 = 260.0;

/// The add button and its menu: "Attach files…" first, a separator, then the three
/// characters. `effort` puts the effort levels in it (a compact window): the current one,
/// the levels offered, and the price line.
pub fn add_menu(
    ui: &mut Ui,
    effort: Option<(Option<ReasoningLevel>, Vec<ReasoningLevel>, Option<&str>)>,
    enabled: bool,
) -> (Response, Option<AddAction>) {
    let resp = ui.add(
        IconButton::new(Icon::Plus, names::ADD)
            .tooltip(ADD_TOOLTIP)
            .menu()
            .enabled(enabled),
    );
    let keys = egui::KeyboardShortcut::new(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::I,
    );
    let mut entries: Vec<MenuEntry> = vec![
        MenuItem::new(ATTACH_FILES_ITEM)
            .icon(Icon::Paperclip)
            .keys(Keys::of(keys))
            .into(),
        MenuEntry::Separator,
    ];
    let mut actions: Vec<Option<AddAction>> = vec![Some(AddAction::AttachFiles), None];
    entries.extend(
        ADD_ITEMS
            .iter()
            .map(|(label, key, _)| MenuItem::new(*label).keys(Keys::words(&[key])).into()),
    );
    actions.extend(
        ADD_ITEMS
            .iter()
            .map(|(_, _, c)| Some(AddAction::Insert(*c))),
    );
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
        .width(ADD_MENU_W)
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
        // Neutral chips; the dot tells the modes apart (plan-frontier 3.1.3).
        assert_eq!(mode_tone(PermissionMode::Auto), Tone::Text);
        assert_eq!(mode_dot(PermissionMode::Plan), Some(ModeDot::Accent));
        assert_eq!(mode_dot(PermissionMode::Ask), None);
        assert_eq!(mode_dot(PermissionMode::AcceptEdits), Some(ModeDot::Hollow));
        assert_eq!(mode_dot(PermissionMode::AllowAll), Some(ModeDot::Warning));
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
    fn the_model_menu_groups_as_the_models_to_choose_and_ends_in_manage_models() {
        let mut local = ModelChoice::new("local/bonsai-2.5-27b", Place::ThisComputer);
        local.group = "Local models".into();
        local.state = Some("Ready".into());
        let mut other = ModelChoice::new("local/granite-4.2-3b", Place::ThisComputer);
        other.group = "Local models".into();
        other.state = Some("Fits".into());
        other.price = Some("Re-reads 18K tokens · about 2.5 min".into());
        let mut plan = ModelChoice::new("chatgpt/gpt-6.2-sol", Place::Cloud);
        plan.name = "GPT-6.2 Sol".into();
        plan.group = "ChatGPT plan · ada@example.com".into();
        let mut cloud = ModelChoice::new("anthropic/claude-opus-5-5", Place::Cloud);
        cloud.group = "Anthropic".into();
        let choices = [local, other, plan, cloud];
        let (entries, models) =
            model_entries("local/bonsai-2.5-27b", Place::ThisComputer, &choices);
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
                "# Local models",
                "bonsai-2.5-27b",
                "granite-4.2-3b (Re-reads 18K tokens · about 2.5 min)",
                "# ChatGPT plan · ada@example.com",
                "GPT-6.2 Sol",
                "# Anthropic",
                "claude-opus-5-5",
                "--",
                "Manage models"
            ]
        );
        assert_eq!(models[4].as_deref(), Some("chatgpt/gpt-6.2-sol"));
        assert_eq!(model_name("local/bonsai-2.5-27b"), "bonsai-2.5-27b");
        // The current model when no group has it comes first, under its place.
        let (entries, _) = model_entries("mock/demo", Place::Cloud, &choices[3..]);
        assert!(matches!(&entries[0], MenuEntry::Head(h) if h == "Cloud"));
    }
}
