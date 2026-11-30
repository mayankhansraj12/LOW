//! The command palette (ui-spec.md 6.6, `mockups/palette.html`): a modal 600 wide, at most
//! 440 high, 96 below the top of the window's content, over the scrim. The input row (48:
//! the `search` icon, the step's chip, the query in `body`, the Esc keycap); the results
//! (group heads 24, rows `palette_row` with the matched letters in `accent` at weight 600,
//! the shortcut's keycaps or a command's name at the right, and Enter on the current row);
//! the foot (28: how to move, run and close; "Type > for actions, / for commands").
//!
//! It draws [`AppModel::palette_results`] and reports what the user did as
//! [`PaletteAction`]s. Keys: Up and Down move round the ends, Page Up and Page Down by a
//! page, Enter runs the current row, Esc closes, Backspace in the empty input leaves a
//! step. [`keys`] takes the shortcut that opens and closes it before any widget sees it.
//!
//! Motion (plan-frontier 1.7 #14): it opens from 0.98 of its size as it fades in, over
//! `base_ms` on `enter`, and the current row's highlight slides between rows on `snappy`.

use super::UiCache;
use super::a11y::names;
use super::icons::{self, Icon};
use super::motion::Motion;
use super::theme::{self, Elevation, Fit, Look, Type, look_of};
use super::widgets::chip::{KeycapOn, Keys, keycaps_width, paint_keycaps};
use super::widgets::{Chip, SessionState};
use egui::emath::TSTransform;
use egui::layers::ShapeIdx;
use egui::os::OperatingSystem;
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align2, Context, EventFilter, Frame, Id, Key, KeyboardShortcut, Margin, Modal, Modifiers, Rect,
    Role, ScrollArea, Sense, Stroke, TextEdit, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};
use low_view::app::{AppModel, PaletteAction, UiAction};
use low_view::keymap::{self, Action, Chord, Platform};
use low_view::motion::{Curve, Settle, Spring};
use low_view::palette::{self, Choice, Hint, Results, Row, Step, Target};
use std::sync::Arc;

// ---------------------------------------------------------------------------------------
// Chords and egui's keys

/// The chord of a key press, as the keyboard map writes it; `None` for keys a chord cannot
/// name. egui's `command` alone is the platform's Mod: Cmd on macOS, Ctrl elsewhere.
pub fn chord_of(key: Key, m: Modifiers, platform: Platform) -> Option<Chord> {
    use keymap::Key as K;
    let named = match key {
        Key::Enter => Some(K::Enter),
        Key::Escape => Some(K::Esc),
        Key::Tab => Some(K::Tab),
        Key::Space => Some(K::Space),
        Key::Backspace => Some(K::Backspace),
        Key::Delete => Some(K::Delete),
        Key::ArrowUp => Some(K::Up),
        Key::ArrowDown => Some(K::Down),
        Key::ArrowLeft => Some(K::Left),
        Key::ArrowRight => Some(K::Right),
        Key::Home => Some(K::Home),
        Key::End => Some(K::End),
        Key::PageUp => Some(K::PageUp),
        Key::PageDown => Some(K::PageDown),
        Key::Minus => Some(K::Char('-')),
        _ => None,
    };
    let key = match named {
        Some(k) => k,
        None => {
            let name = key.symbol_or_name();
            let mut chars = name.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => K::Char(c.to_ascii_lowercase()),
                (Some('F'), Some(_)) => K::F(name[1..].parse().ok()?),
                _ => return None,
            }
        }
    };
    let mac = platform == Platform::Mac;
    let mods = keymap::Mods {
        cmd: m.mac_cmd || (m.command && mac),
        ctrl: m.ctrl || (m.command && !mac),
        alt: m.alt,
        shift: m.shift,
    };
    Some(Chord::new(mods, key))
}

/// A chord as egui names it, for keycaps and for matching key presses.
pub fn shortcut(chord: Chord) -> Option<KeyboardShortcut> {
    use keymap::Key as K;
    let key = match chord.key {
        K::Char(c) => Key::from_name(&c.to_string())?,
        K::F(n) => Key::from_name(&format!("F{n}"))?,
        K::Enter => Key::Enter,
        K::Esc => Key::Escape,
        K::Tab => Key::Tab,
        K::Space => Key::Space,
        K::Backspace => Key::Backspace,
        K::Delete => Key::Delete,
        K::Up => Key::ArrowUp,
        K::Down => Key::ArrowDown,
        K::Left => Key::ArrowLeft,
        K::Right => Key::ArrowRight,
        K::Home => Key::Home,
        K::End => Key::End,
        K::PageUp => Key::PageUp,
        K::PageDown => Key::PageDown,
    };
    let m = chord.mods;
    let mut mods = Modifiers::NONE;
    if m.cmd {
        mods |= Modifiers::MAC_CMD;
    }
    if m.ctrl {
        mods |= Modifiers::CTRL;
    }
    if m.alt {
        mods |= Modifiers::ALT;
    }
    if m.shift {
        mods |= Modifiers::SHIFT;
    }
    Some(KeyboardShortcut::new(mods, key))
}

/// A chord's keycaps on a platform: words, one keycap per key.
pub fn keys_of(chord: Chord, platform: Platform) -> Keys {
    let os = match platform {
        Platform::Mac => OperatingSystem::Mac,
        Platform::Other => OperatingSystem::Nix,
    };
    shortcut(chord)
        .map(|s| Keys::of_os(s, os))
        .unwrap_or_else(|| Keys::words(&[&chord.to_string()]))
}

/// Take the key presses bound to `action` out of this frame's input; their chords, in order.
pub(crate) fn take_chords(ctx: &Context, model: &AppModel, action: Action) -> Vec<Chord> {
    take_bound(ctx, &model.keymap, action)
}

/// Take the key presses `keymap` binds to `action` out of this frame's input; their
/// chords, in order.
pub fn take_bound(ctx: &Context, keymap: &keymap::Keymap, action: Action) -> Vec<Chord> {
    let bound = keymap.chords(action);
    let platform = keymap.platform();
    let mut taken = Vec::new();
    ctx.input_mut(|i| {
        i.events.retain(|e| match e {
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => match chord_of(*key, *modifiers, platform) {
                Some(c) if bound.contains(&c) => {
                    taken.push(c);
                    false
                }
                _ => true,
            },
            _ => true,
        })
    });
    taken
}

/// The shortcut that opens the palette, and closes it again (Mod+K, Mod+Shift+P). Call it
/// with the app's global keys, before any widget takes them.
pub fn keys(ctx: &Context, model: &AppModel, out: &mut Vec<UiAction>) {
    for _ in take_chords(ctx, model, Action::Palette) {
        out.push(UiAction::Palette(PaletteAction::Toggle));
    }
}

// ---------------------------------------------------------------------------------------
// The view

/// What the palette keeps between frames.
#[derive(Default)]
struct PaletteCache {
    /// It was drawn last frame: focus is given to the input once, on opening.
    shown: bool,
    /// Rows that fit in the list, for Page Up and Page Down.
    page: usize,
    /// The current row last frame, to scroll it into view when it moves.
    current: Option<usize>,
    /// While themes are previewed: the look to give back, and the theme shown.
    preview: Option<(Arc<Look>, String)>,
    /// How many times it has opened: each opening's motion starts afresh.
    opens: u64,
}

fn input_id() -> Id {
    Id::unique("low-palette-input")
}

/// The input's placeholder (ui-spec.md 6.6, D2-13).
pub const PLACEHOLDER: &str = "Search sessions, actions and settings";

/// The height the list shows of `results` within `max`: whole heads and rows only, so the
/// last row is never half under the foot (D2-13).
pub fn list_height(results: &Results, head: f32, row: f32, max: f32) -> f32 {
    if results.nothing.is_some() {
        return row.min(max);
    }
    let mut h = 0.0;
    for part in &results.parts {
        for item in std::iter::once(head).chain(part.rows.iter().map(|_| row)) {
            if h + item > max + 0.01 {
                return h;
            }
            h += item;
        }
    }
    h
}

/// Side padding of the input row and the width of its parts (ui-spec.md 6.6).
const INPUT_H: f32 = 48.0;
const INPUT_PAD: f32 = 14.0;
const HEAD_H: f32 = 24.0;
const ROW_PAD: f32 = 10.0;
const FOOT_H: f32 = 28.0;
const FOOT_PAD: f32 = 12.0;
/// Between the parts of a row, of the input, and of the foot's hints.
const GAP: f32 = 10.0;
const FOOT_GAP: f32 = 14.0;

/// Draw the palette while it is open.
pub fn palette(ui: &mut Ui, model: &AppModel, cache: &mut UiCache, out: &mut Vec<UiAction>) {
    let ctx = ui.ctx().clone();
    let st = cache.get::<PaletteCache>();
    let p = &model.palette;
    if !p.open {
        st.shown = false;
        st.current = None;
        if let Some((look, _)) = st.preview.take() {
            theme::apply(&ctx, (*look).clone());
        }
        return;
    }
    let results = model.palette_results();
    let len = results.len();
    let current = p.current.min(len.saturating_sub(1));
    let page = st.page.max(1) as isize;

    // Keys, before the input sees them.
    let (esc, enter, up, down, page_up, page_down, backspace) = ctx.input_mut(|i| {
        let mut k = |key| i.consume_key(Modifiers::NONE, key);
        let taken = (
            k(Key::Escape),
            k(Key::Enter),
            k(Key::ArrowUp),
            k(Key::ArrowDown),
            k(Key::PageUp),
            k(Key::PageDown),
            p.query.is_empty() && p.step.is_some() && k(Key::Backspace),
        );
        // Focus stays in the input.
        i.consume_key(Modifiers::NONE, Key::Tab);
        i.consume_key(Modifiers::SHIFT, Key::Tab);
        taken
    });
    let mut moved = None;
    if up {
        moved = Some(palette::moved(current, len, -1, true));
    }
    if down {
        moved = Some(palette::moved(current, len, 1, true));
    }
    if page_up {
        moved = Some(palette::moved(current, len, -page, false));
    }
    if page_down {
        moved = Some(palette::moved(current, len, page, false));
    }
    if let Some(i) = moved.filter(|&i| i != p.current) {
        out.push(UiAction::Palette(PaletteAction::Select(i)));
    }
    let shown_row = moved.unwrap_or(current);
    let mut run: Option<Target> = None;
    if enter {
        run = results.row(current).map(|r| r.target.clone());
    }
    if backspace {
        out.push(UiAction::Palette(PaletteAction::Back));
    }

    let look = look_of(&ctx);
    let t = look.tokens();
    let c = look.colors();
    let width = t.layout.palette_w;
    let inner_w = width - 2.0 * t.stroke.hairline;
    let mut modal = Modal::new(Id::unique("low-palette"))
        .backdrop_color(c.scrim)
        .frame(look.floating_frame(Elevation::Modal, t.radius.xl, Margin::ZERO));
    modal.area = modal
        .area
        .anchor(Align2::CENTER_TOP, vec2(0.0, t.layout.palette_top))
        .accessible_name(names::COMMAND_PALETTE)
        .role(Role::Dialog);
    let first = !st.shown;
    if first {
        st.opens += 1;
    }
    let opens = st.opens;
    let scroll = st.current != Some(shown_row);
    // The shapes of the modal's frame and content, to scale them as it opens.
    let mut shapes = (0usize, Rect::NOTHING);
    let mut clicked: Option<Target> = None;
    let mut list_rows = 0usize;
    let shown = modal.show(&ctx, |ui| {
        // The frame's background was put down just before its content.
        shapes.0 = next_shape(ui.ctx(), ui.layer_id()).saturating_sub(1);
        ui.set_width(inner_w);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        input_row(ui, &look, model, first, out);
        let room =
            t.layout.palette_max_h - INPUT_H - FOOT_H - 2.0 * t.stroke.hairline - 2.0 * t.space.sp4;
        // A whole number of heads and rows.
        let list_max = list_height(&results, HEAD_H, look.size.palette_row, room);
        let child = UiBuilder::new()
            .accessibility_label(names::RESULTS)
            .accessibility_role(Role::ListBox);
        ui.scope_builder(child, |ui| {
            Frame::new()
                .inner_margin(Margin::same(t.space.sp4 as i8))
                .show(ui, |ui| {
                    ui.set_width(inner_w - 2.0 * t.space.sp4);
                    ScrollArea::vertical()
                        .id_salt("low-palette-results")
                        .max_height(list_max)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = Vec2::ZERO;
                            let sel = Id::unique(("low-palette-selection", opens));
                            list(
                                ui,
                                &look,
                                model,
                                &results,
                                (shown_row, sel),
                                scroll,
                                &mut clicked,
                            );
                        });
                });
        });
        list_rows = (room / look.size.palette_row).floor() as usize;
        foot(ui, &look);
        shapes.1 = ui.min_rect();
    });
    let scale = Motion::tween_from(
        &ctx,
        Id::unique(("low-palette-scale", opens)),
        Some(t.motion.palette_scale),
        1.0,
        t.motion.base_ms,
        Curve::enter(),
    );
    if scale < 1.0 {
        let layer = shown.response.layer_id;
        let end = next_shape(&ctx, layer);
        let c = shapes.1.center().to_vec2();
        let about = TSTransform::new(c * (1.0 - scale), scale);
        ctx.graphics_mut(|g| {
            g.entry(layer)
                .transform_range(ShapeIdx(shapes.0), ShapeIdx(end), about)
        });
    }
    st.page = list_rows;
    st.current = Some(shown_row);
    st.shown = true;
    if run.is_none() {
        run = clicked;
    }
    let scrim = shown.backdrop_response.clicked();

    // Themes are previewed while one is the current row; going back or closing gives the
    // look back, choosing one keeps it.
    let previewed = match (p.step, results.row(shown_row).map(|r| &r.target)) {
        (Some(Step::Theme), Some(Target::Choice(Choice::Theme(name)))) => Some(name.clone()),
        _ => None,
    };
    let chose_theme = matches!(run, Some(Target::Choice(Choice::Theme(_))));
    preview(&ctx, st, previewed.filter(|_| !esc && !scrim), chose_theme);

    if let Some(target) = run {
        out.push(UiAction::Palette(PaletteAction::Run(target)));
    } else if esc || scrim {
        out.push(UiAction::Palette(PaletteAction::Close));
    }
}

/// The index the next shape painted on `layer` will have.
fn next_shape(ctx: &Context, layer: egui::LayerId) -> usize {
    ctx.graphics(|g| g.get(layer).map_or(0, |l| l.next_idx().0))
}

/// Show a built-in theme while it is the current row of "Switch theme".
fn preview(ctx: &Context, st: &mut PaletteCache, theme: Option<String>, keep: bool) {
    match theme {
        Some(name) => {
            if st.preview.as_ref().is_some_and(|p| p.1 == name) {
                return;
            }
            let Some(t) = low_view::theme::builtin(&name) else {
                return;
            };
            let original = match st.preview.take() {
                Some((look, _)) => look,
                None => look_of(ctx),
            };
            let shown = Look {
                palette: low_view::Palette::resolve(&t),
                ..(*original).clone()
            };
            theme::apply(ctx, shown);
            st.preview = Some((original, name));
        }
        None if keep => st.preview = None,
        None => {
            if let Some((look, _)) = st.preview.take() {
                theme::apply(ctx, (*look).clone());
            }
        }
    }
}

/// The input row: the `search` icon, the step's chip, the query, the Esc keycap.
fn input_row(ui: &mut Ui, look: &Look, model: &AppModel, first: bool, out: &mut Vec<UiAction>) {
    let t = look.tokens();
    let c = look.colors();
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), INPUT_H), Sense::hover());
    let p = ui.painter();
    let y = rect.center().y;
    let icon = t.size.fixed.icon;
    icons::paint(
        p,
        Icon::Search,
        pos2(rect.left() + INPUT_PAD + icon / 2.0, y),
        icon,
        c.text_muted,
    );
    let esc = Keys::from(Key::Escape);
    let esc_w = keycaps_width(look, ui, &esc);
    paint_keycaps(
        ui,
        p,
        look,
        &esc,
        rect.right() - INPUT_PAD - esc_w,
        y,
        KeycapOn::Surface,
    );
    p.hline(
        rect.x_range(),
        rect.bottom() - t.stroke.hairline / 2.0,
        Stroke::new(t.stroke.hairline, c.border_subtle),
    );
    let mut x = rect.left() + INPUT_PAD + icon + GAP;
    if let Some(step) = model.palette.step {
        let chip_w = look.text_width(ui.ctx(), step.chip(), Type::Small) + 2.0 * t.space.sp6;
        let r = Rect::from_center_size(pos2(x + chip_w / 2.0, y), vec2(chip_w, t.size.fixed.chip));
        ui.put(r, Chip::new(step.chip()).accent());
        x += chip_w + GAP;
    }
    let field = Rect::from_min_max(
        pos2(x, rect.top()),
        pos2(rect.right() - INPUT_PAD - esc_w - GAP, rect.bottom()),
    );
    let mut query = model.palette.query.clone();
    let resp = ui
        .scope_builder(
            UiBuilder::new()
                .max_rect(field)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                ui.add(
                    TextEdit::singleline(&mut query)
                        .id(input_id())
                        .frame(Frame::NONE)
                        .margin(Margin::ZERO)
                        .font(look.font(Type::Body))
                        .text_color(c.text)
                        .desired_width(field.width())
                        .hint_text(
                            egui::RichText::new(PLACEHOLDER)
                                .font(look.font(Type::Body))
                                .color(c.text_muted),
                        )
                        .event_filter(EventFilter {
                            horizontal_arrows: true,
                            vertical_arrows: false,
                            tab: false,
                            escape: false,
                        }),
                )
            },
        )
        .inner;
    let resp = resp.accessible_name(names::SEARCH);
    if first {
        resp.request_focus();
    }
    if query != model.palette.query {
        out.push(UiAction::Palette(PaletteAction::Query(query)));
    }
}

/// The results: group heads and rows, or the one row saying nothing matches.
fn list(
    ui: &mut Ui,
    look: &Look,
    model: &AppModel,
    results: &Results,
    (current, sel): (usize, Id),
    scroll: bool,
    clicked: &mut Option<Target>,
) {
    let c = look.colors();
    // The current row's highlight, under the rows, put down once its place is known.
    let slot = ui.painter().add(egui::Shape::Noop);
    let top = ui.min_rect().top();
    let mut on_rect = None;
    let w = ui.available_width();
    if let Some(text) = &results.nothing {
        let (rect, resp) = ui.allocate_exact_size(vec2(w, look.size.palette_row), Sense::hover());
        let g = look.layout(
            ui.ctx(),
            text.as_str(),
            Type::Ui,
            c.text_muted,
            Fit::Truncate(w),
        );
        ui.painter().galley(
            pos2(rect.left() + ROW_PAD, rect.center().y - g.size().y / 2.0),
            g,
            c.text_muted,
        );
        let text = text.clone();
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
        return;
    }
    let mut i = 0;
    for part in &results.parts {
        let (rect, resp) = ui.allocate_exact_size(vec2(w, HEAD_H), Sense::hover());
        let head = part.group.head();
        let g = look.layout(ui.ctx(), head, Type::Micro, c.text_muted, Fit::Truncate(w));
        ui.painter().galley(
            pos2(rect.left() + ROW_PAD, rect.center().y - g.size().y / 2.0),
            g,
            c.text_muted,
        );
        resp.widget_info(|| WidgetInfo::labeled(Role::Heading, true, head));
        for r in &part.rows {
            let on = i == current;
            let resp = row(ui, look, model, r, on, i);
            if on {
                on_rect = Some(resp.rect);
            }
            if on && scroll {
                resp.scroll_to_me(None);
            }
            if resp.clicked() {
                *clicked = Some(r.target.clone());
            }
            i += 1;
        }
    }
    if let Some(rect) = on_rect {
        // It slides from row to row in the list's own coordinates, so scrolling does not
        // move it.
        let y = Motion::spring(
            ui.ctx(),
            sel,
            rect.top() - top,
            Spring::snappy(),
            Settle::POINTS,
        );
        let rect = rect.translate(vec2(0.0, y + top - rect.top()));
        let t = look.tokens();
        let radius = theme::corner(t.radius.sm);
        let mut shapes = vec![egui::Shape::rect_filled(rect, radius, c.selected)];
        if look.palette.high_contrast {
            shapes.push(egui::Shape::rect_stroke(
                rect,
                radius,
                Stroke::new(t.stroke.hairline, c.border),
                egui::StrokeKind::Inside,
            ));
        }
        ui.painter().set(slot, egui::Shape::Vec(shapes));
    }
}

/// The title with its matched letters in `accent` at weight 600, cut to `width`.
fn title_job(look: &Look, r: &Row, width: f32) -> LayoutJob {
    let c = look.colors();
    let (plain, strong) = if r.mono {
        (
            look.format(Type::Code, c.text),
            look.format(Type::Code, c.accent),
        )
    } else {
        (
            look.format(Type::Ui, c.text),
            look.format(Type::UiStrong, c.accent),
        )
    };
    let mut job = LayoutJob::default();
    let mut run = String::new();
    let mut run_on = false;
    for (i, ch) in r.title.chars().enumerate() {
        let on = r.matched.contains(&i);
        if on != run_on && !run.is_empty() {
            let f = if run_on {
                strong.clone()
            } else {
                plain.clone()
            };
            job.append(&std::mem::take(&mut run), 0.0, f);
        }
        run_on = on;
        run.push(ch);
    }
    if !run.is_empty() {
        job.append(&run, 0.0, if run_on { strong } else { plain });
    }
    job.wrap = TextWrapping {
        max_width: width.max(0.0),
        max_rows: 1,
        break_anywhere: true,
        ..Default::default()
    };
    job
}

/// One row: the icon, the title, the subtitle, and at the right the hint and, on the
/// current row, Enter.
fn row(ui: &mut Ui, look: &Look, model: &AppModel, r: &Row, on: bool, i: usize) -> egui::Response {
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let h = look.size.palette_row;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let resp = ui.interact(rect, ui.scope_id().with(("row", i)), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let radius = theme::corner(t.radius.sm);
        // The current row's highlight is the list's, which slides (see `list`).
        if !on && resp.hovered() {
            p.rect_filled(rect, radius, c.hover);
        }
        let y = rect.center().y;
        let icon = t.size.fixed.icon;
        let mut x = rect.left() + ROW_PAD;
        // A session leads with its status glyph (D2-13); the rest with their icon.
        let session = match &r.target {
            Target::Session { id, .. } => Some(SessionState::from(model.status(id))),
            _ => None,
        };
        match session {
            Some(state) => {
                if let Some(g) = state.glyph() {
                    icons::paint(
                        p,
                        g,
                        pos2(x + icon / 2.0, y),
                        t.size.fixed.status_glyph,
                        state.color(look),
                    );
                }
            }
            None => {
                if let Some(mark) = Icon::from_name(r.icon) {
                    icons::paint(p, mark, pos2(x + icon / 2.0, y), icon, c.text_muted);
                }
            }
        }
        x += icon + GAP;
        // The right-hand side first, so the text knows its room.
        let mut right = rect.right() - ROW_PAD;
        let platform = model.keymap.platform();
        if on {
            let enter = Keys::from(Key::Enter);
            let ew = keycaps_width(look, ui, &enter);
            paint_keycaps(ui, p, look, &enter, right - ew, y, KeycapOn::Surface);
            right -= ew + t.space.sp4;
        }
        match r.hint {
            Hint::Keys(chord) => {
                let keys = keys_of(chord, platform);
                let kw = keycaps_width(look, ui, &keys);
                paint_keycaps(ui, p, look, &keys, right - kw, y, KeycapOn::Surface);
                right -= kw + GAP;
            }
            Hint::Command(name) => {
                let g = look.layout(ui.ctx(), name, Type::CodeSmall, c.text_muted, Fit::Extend);
                let gw = g.size().x;
                p.galley(pos2(right - gw, y - g.size().y / 2.0), g, c.text_muted);
                right -= gw + GAP;
            }
            Hint::None => {}
        }
        // A session's meta (project, state) sits at the right.
        if session.is_some()
            && let Some(sub) = &r.subtitle
        {
            let g = look.layout(
                ui.ctx(),
                sub.as_str(),
                Type::Small,
                c.text_muted,
                Fit::Truncate(((right - x) * 0.45).max(0.0)),
            );
            let gw = g.size().x;
            p.galley(pos2(right - gw, y - g.size().y / 2.0), g, c.text_muted);
            right -= gw + GAP;
        }
        let room = (right - x).max(0.0);
        let title = ui
            .ctx()
            .fonts_mut(|f| f.layout_job(title_job(look, r, room)));
        let tw = title.size().x;
        p.galley(pos2(x, y - title.size().y / 2.0), title, c.text);
        if let Some(sub) = r.subtitle.as_ref().filter(|_| session.is_none()) {
            let sx = x + tw + GAP;
            let sub_room = right - sx;
            if sub_room > 2.0 * GAP {
                let g = look.layout(
                    ui.ctx(),
                    sub.as_str(),
                    Type::Small,
                    c.text_muted,
                    Fit::Truncate(sub_room),
                );
                p.galley(pos2(sx, y - g.size().y / 2.0), g, c.text_muted);
            }
        }
    }
    let title = r.title.clone();
    let sub = r.subtitle.clone();
    resp.widget_info(|| WidgetInfo {
        label: Some(title.clone()),
        current_text_value: sub.clone(),
        ..WidgetInfo::new(Role::ListBoxOption)
    });
    ui.ctx()
        .accesskit_node_builder(resp.id, |n| n.set_selected(on));
    resp
}

/// The foot: how to move, run and close, and the two prefixes.
fn foot(ui: &mut Ui, look: &Look) {
    let t = look.tokens();
    let c = look.colors();
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), FOOT_H), Sense::hover());
    let p = ui.painter();
    p.hline(
        rect.x_range(),
        rect.top() + t.stroke.hairline / 2.0,
        Stroke::new(t.stroke.hairline, c.border_subtle),
    );
    let y = rect.center().y;
    let mut x = rect.left() + FOOT_PAD;
    let hints: [(Keys, &str); 3] = [
        (
            Keys(vec![Keys::key(Key::ArrowUp), Keys::key(Key::ArrowDown)]),
            "to move",
        ),
        (Keys::from(Key::Enter), "to run"),
        (Keys::from(Key::Escape), "to close"),
    ];
    for (keys, words) in hints {
        x += paint_keycaps(ui, p, look, &keys, x, y, KeycapOn::Surface) + t.space.sp4;
        let g = look.layout(ui.ctx(), words, Type::Micro, c.text_muted, Fit::Extend);
        let gw = g.size().x;
        p.galley(pos2(x, y - g.size().y / 2.0), g, c.text_muted);
        x += gw + FOOT_GAP;
    }
    let tip = "Type > for actions, / for commands";
    let g = look.layout(ui.ctx(), tip, Type::Micro, c.text_muted, Fit::Extend);
    let gx = rect.right() - FOOT_PAD - g.size().x;
    if gx > x {
        p.galley(pos2(gx, y - g.size().y / 2.0), g, c.text_muted);
    }
}
