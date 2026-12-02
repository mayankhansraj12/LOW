//! What the app remembers between runs (`<state>/app.toml`): the window, the side panes,
//! the sessions that were open and how each was shown (ui-spec.md 4.6), and the rules of
//! which side panes are shown at a width (4.5).

use super::review::ReviewPrefs;
use crate::group::{self, Pane, PaneShown, Panes, Toolkit, WidthClass};
use crate::tokens::Tokens;
use low_types::{ProjectId, SessionId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const STATE_VERSION: u32 = 1;

/// The window's inner size in points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowSize {
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SidebarState {
    pub width: f32,
    pub visible: bool,
}

impl Default for SidebarState {
    fn default() -> Self {
        Self {
            width: Tokens::get().layout.sidebar_default,
            visible: true,
        }
    }
}

/// The inspector's four tabs (ui-spec.md 6.1.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InspectorTab {
    /// Was "Changes" (D18): `app.toml` files that say `changes` read as this.
    #[default]
    #[serde(alias = "changes")]
    Review,
    Plan,
    Context,
    Model,
    /// A session's sub-agents (the plan for parallel sub-agents, 4.3): the tab is there
    /// only in a session that has had one, or when the user asks for it; a window that
    /// remembers it shows Review in a session without it.
    Agents,
}

impl InspectorTab {
    /// The tabs every session has, in order.
    pub const ALL: [InspectorTab; 4] = [Self::Review, Self::Plan, Self::Context, Self::Model];
    /// Every tab, in order, for a session with sub-agents: Agents is last, so no tab
    /// moves.
    pub const WITH_AGENTS: [InspectorTab; 5] = [
        Self::Review,
        Self::Plan,
        Self::Context,
        Self::Model,
        Self::Agents,
    ];
}

/// The inspector pane. It is closed until a session first changes a file or makes a plan;
/// then it opens once by itself, and never again once the user has opened or closed it
/// (ui-spec.md 4.4).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InspectorState {
    pub width: f32,
    pub visible: bool,
    pub tab: InspectorTab,
    /// It may still open by itself.
    pub auto: bool,
}

impl Default for InspectorState {
    fn default() -> Self {
        Self {
            width: Tokens::get().layout.inspector_default,
            visible: false,
            tab: InspectorTab::Review,
            auto: true,
        }
    }
}

/// How a session is shown: the app's own transcript and composer, or the terminal
/// program's screen in their place (ui-spec.md 6.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewMode {
    #[default]
    Rich,
    Terminal,
}

impl ViewMode {
    pub fn toggled(self) -> ViewMode {
        match self {
            Self::Rich => Self::Terminal,
            Self::Terminal => Self::Rich,
        }
    }
}

/// The parts of the window's arrangement the app keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Layout {
    pub window: Option<WindowSize>,
    pub sidebar: SidebarState,
    pub inspector: InspectorState,
    /// The side pane open as a drawer over the chat area, in a narrow window (not kept:
    /// a window starts with none).
    pub drawer: Option<Pane>,
}

impl Layout {
    /// The width of the window's content, or the default before the window reported it.
    pub fn width(&self) -> f32 {
        self.window
            .map_or(Tokens::get().layout.window_default[0], |w| w.width)
    }

    /// How the side panes are shown at `width` (ui-spec.md 4.5): docked by the user's
    /// choice in medium and wide windows, the drawer that is open in narrow ones.
    pub fn panes(&self, width: f32) -> Panes {
        if narrow(width) {
            group::panes(
                width,
                Toolkit::Egui,
                self.drawer == Some(Pane::Sidebar),
                self.drawer == Some(Pane::Inspector),
            )
        } else {
            group::panes(
                width,
                Toolkit::Egui,
                self.sidebar.visible,
                self.inspector.visible,
            )
        }
    }

    /// Whether a side pane is shown now, docked or as a drawer.
    pub fn shown(&self, pane: Pane) -> bool {
        let p = self.panes(self.width());
        let s = match pane {
            Pane::Sidebar => p.sidebar,
            Pane::Inspector => p.inspector,
        };
        s != PaneShown::Closed
    }

    /// Show or hide a side pane, as its toggle does (Mod+B, Ctrl+Shift+B). In a narrow
    /// window that opens or closes its drawer; in a medium one, opening one closes the
    /// other; in a wide one each is independent. Returns whether the kept state changed.
    pub fn toggle(&mut self, pane: Pane) -> bool {
        let shown = self.shown(pane);
        self.set_shown(pane, !shown)
    }

    /// Show or hide a side pane; returns whether the kept state changed.
    pub fn set_shown(&mut self, pane: Pane, on: bool) -> bool {
        let width = self.width();
        if narrow(width) {
            self.drawer = if on {
                Some(pane)
            } else {
                self.drawer.filter(|d| *d != pane)
            };
            return false;
        }
        let before = (self.sidebar.visible, self.inspector.visible);
        let one_at_a_time = WidthClass::of(width).one_pane_at_a_time();
        match pane {
            Pane::Sidebar => {
                self.sidebar.visible = on;
                if on && one_at_a_time {
                    self.inspector.visible = false;
                }
            }
            Pane::Inspector => {
                self.inspector.visible = on;
                if on && one_at_a_time {
                    self.sidebar.visible = false;
                }
            }
        }
        before != (self.sidebar.visible, self.inspector.visible)
    }

    /// The widths of the docked panes at `width` (0 for one that is not docked): each
    /// its own, until the chat area would be narrower than `chat_min`; then the
    /// inspector gives way first, then the sidebar, each down to its minimum (4.4, 4.5).
    pub fn docked_widths(&self, width: f32) -> (f32, f32) {
        let l = &Tokens::get().layout;
        let p = self.panes(width);
        let mut sidebar = if p.sidebar == PaneShown::Docked {
            clamp_width(Pane::Sidebar, self.sidebar.width)
        } else {
            0.0
        };
        let mut inspector = if p.inspector == PaneShown::Docked {
            clamp_width(Pane::Inspector, self.inspector.width)
        } else {
            0.0
        };
        let mut over = sidebar + inspector + l.chat_min - width;
        if over > 0.0 && inspector > 0.0 {
            let cut = over.min(inspector - l.inspector_min);
            inspector -= cut;
            over -= cut;
        }
        if over > 0.0 && sidebar > 0.0 {
            sidebar -= over.min(sidebar - l.sidebar_min);
        }
        (sidebar, inspector)
    }
}

/// Below `breakpoint_narrow` the egui app shows side panes as drawers.
fn narrow(width: f32) -> bool {
    matches!(
        WidthClass::of(width),
        WidthClass::Narrow | WidthClass::Compact
    )
}

/// The width a side pane may be dragged to (ui-spec.md 4.4).
pub fn clamp_width(pane: Pane, width: f32) -> f32 {
    let l = &Tokens::get().layout;
    match pane {
        Pane::Sidebar => width.clamp(l.sidebar_min, l.sidebar_max),
        Pane::Inspector => width.clamp(l.inspector_min, l.inspector_max),
    }
}

/// A session that was open, by project so it can be resumed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenRef {
    pub project: ProjectId,
    pub id: SessionId,
}

/// The contents of `app.toml`. Plain values come before tables so it serialises as TOML.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedState {
    pub v: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<SessionId>,
    /// Projects whose sessions are folded away in the sidebar.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub collapsed: Vec<ProjectId>,
    /// Sessions in the order they were put on screen, the most recent first: the
    /// switcher's and the palette's "Recent" order after a restart.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recent: Vec<SessionId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowSize>,
    /// The user was told low-memory mode is on (ui-spec.md 10.3): they are told once.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub low_memory_told: bool,
    pub sidebar: SidebarState,
    pub inspector: InspectorState,
    /// The Review tab's view prefs: wrapping, trimming, review mode's layout.
    #[serde(skip_serializing_if = "ReviewPrefs::is_default")]
    pub review: ReviewPrefs,
    /// How each open session was shown, when not in the rich view.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub views: BTreeMap<SessionId, ViewMode>,
    /// The Review tab's kept hunks of each open session, as `[path, hunk_key]` pairs
    /// (`review::HunkId`); a hunk whose text changed is not kept any more.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub kept: BTreeMap<SessionId, Vec<(String, String)>>,
    pub open: Vec<OpenRef>,
}

impl Default for SavedState {
    fn default() -> Self {
        Self {
            v: STATE_VERSION,
            active: None,
            collapsed: Vec::new(),
            recent: Vec::new(),
            window: None,
            low_memory_told: false,
            sidebar: SidebarState::default(),
            inspector: InspectorState::default(),
            review: ReviewPrefs::default(),
            views: BTreeMap::new(),
            kept: BTreeMap::new(),
            open: Vec::new(),
        }
    }
}

impl SavedState {
    /// Parse `app.toml`; anything unreadable or from a newer version gives the defaults.
    pub fn parse(text: &str) -> Self {
        toml::from_str::<SavedState>(text)
            .ok()
            .filter(|s| s.v <= STATE_VERSION)
            .unwrap_or_default()
    }

    pub fn to_toml(&self) -> String {
        toml::to_string(self).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_changes_tab_of_an_older_app_toml_is_review() {
        let s = SavedState::parse("[inspector]\ntab = \"changes\"\n");
        assert_eq!(s.inspector.tab, InspectorTab::Review);
        assert!(toml::to_string(&s).unwrap().contains("tab = \"review\""));
    }

    #[test]
    fn round_trips_through_toml() {
        let s = SavedState {
            v: STATE_VERSION,
            active: Some(SessionId("s2".into())),
            collapsed: vec![ProjectId("p1".into())],
            recent: vec![SessionId("s2".into()), SessionId("s1".into())],
            window: Some(WindowSize {
                width: 1200.0,
                height: 800.0,
            }),
            low_memory_told: true,
            sidebar: SidebarState {
                width: 300.0,
                visible: false,
            },
            inspector: InspectorState {
                width: 420.0,
                visible: true,
                tab: InspectorTab::Plan,
                auto: false,
            },
            review: ReviewPrefs {
                wrap: false,
                trim: true,
                split: crate::app::review::Split::Unified,
            },
            views: [(SessionId("s2".into()), ViewMode::Terminal)].into(),
            kept: [(
                SessionId("s1".into()),
                vec![("src/lexer.rs".into(), "0123456789abcdef".into())],
            )]
            .into(),
            open: vec![
                OpenRef {
                    project: ProjectId("p1".into()),
                    id: SessionId("s1".into()),
                },
                OpenRef {
                    project: ProjectId("p2".into()),
                    id: SessionId("s2".into()),
                },
            ],
        };
        let text = s.to_toml();
        assert!(text.starts_with("v = 1"), "{text}");
        assert_eq!(SavedState::parse(&text), s);
    }

    #[test]
    fn bad_or_newer_files_give_defaults() {
        assert_eq!(SavedState::parse("not toml ["), SavedState::default());
        assert_eq!(SavedState::parse("v = 99"), SavedState::default());
        let partial = SavedState::parse("[sidebar]\nwidth = 320.0\n");
        assert_eq!(partial.sidebar.width, 320.0);
        assert!(partial.sidebar.visible);
        assert!(partial.open.is_empty());
        // A file from before the inspector was kept: closed, at its default width.
        assert_eq!(partial.inspector, InspectorState::default());
        assert_eq!(partial.inspector.width, 360.0);
        assert!(!partial.inspector.visible && partial.inspector.auto);
        assert_eq!(SidebarState::default().width, 264.0);
    }

    fn at(width: f32, sidebar: bool, inspector: bool) -> Layout {
        let mut l = Layout {
            window: Some(WindowSize {
                width,
                height: 800.0,
            }),
            ..Default::default()
        };
        l.sidebar.visible = sidebar;
        l.inspector.visible = inspector;
        l
    }

    fn shown(l: &Layout) -> (PaneShown, PaneShown) {
        let p = l.panes(l.width());
        (p.sidebar, p.inspector)
    }

    /// 4.5: wide windows dock both panes, medium ones one at a time, narrow ones open a
    /// drawer, and the user's own closing is never undone.
    #[test]
    fn toggles_follow_the_width_classes() {
        use PaneShown::*;
        // Wide: each pane on its own.
        let mut l = at(1280.0, true, false);
        assert!(l.toggle(Pane::Inspector));
        assert_eq!(shown(&l), (Docked, Docked));
        assert!(l.toggle(Pane::Sidebar));
        assert_eq!(shown(&l), (Closed, Docked));

        // Medium: with both open the inspector gives way, and comes back when wide.
        let mut l = at(1000.0, true, true);
        assert_eq!(shown(&l), (Docked, Closed));
        l.window = Some(WindowSize {
            width: 1280.0,
            height: 800.0,
        });
        assert_eq!(shown(&l), (Docked, Docked));
        // Opening the hidden inspector in a medium window closes the sidebar.
        l.window = Some(WindowSize {
            width: 1000.0,
            height: 800.0,
        });
        assert!(l.toggle(Pane::Inspector));
        assert_eq!(shown(&l), (Closed, Docked));
        assert!(!l.sidebar.visible && l.inspector.visible);
        // And opening the sidebar again closes the inspector.
        l.toggle(Pane::Sidebar);
        assert_eq!(shown(&l), (Docked, Closed));
        assert!(!l.inspector.visible, "opening one closes the other");

        // Narrow: a drawer, one at a time, and the docked choice is left alone.
        let mut l = at(700.0, true, false);
        assert_eq!(
            shown(&l),
            (Closed, Closed),
            "a narrow window starts with none"
        );
        assert!(!l.toggle(Pane::Sidebar), "a drawer is not kept");
        assert_eq!(shown(&l), (Drawer, Closed));
        l.toggle(Pane::Inspector);
        assert_eq!(shown(&l), (Closed, Drawer));
        l.toggle(Pane::Inspector);
        assert_eq!(shown(&l), (Closed, Closed));
        assert!(l.sidebar.visible && !l.inspector.visible);
    }

    /// The chat area keeps 400: the inspector gives way first, then the sidebar.
    #[test]
    fn docked_panes_leave_the_chat_area_its_room() {
        let mut l = at(1280.0, true, true);
        assert_eq!(l.docked_widths(1280.0), (264.0, 360.0));
        l.sidebar.width = 420.0;
        l.inspector.width = 640.0;
        assert_eq!(l.docked_widths(1280.0), (420.0, 460.0));
        assert_eq!(l.docked_widths(1180.0), (420.0, 360.0));
        let l = at(760.0, true, false);
        assert_eq!(l.docked_widths(760.0), (264.0, 0.0));
        let mut l = at(760.0, true, false);
        l.sidebar.width = 420.0;
        assert_eq!(l.docked_widths(760.0), (360.0, 0.0));
        assert_eq!(at(700.0, true, true).docked_widths(700.0), (0.0, 0.0));
    }

    #[test]
    fn widths_stay_within_the_limits() {
        assert_eq!(clamp_width(Pane::Sidebar, 100.0), 216.0);
        assert_eq!(clamp_width(Pane::Sidebar, 900.0), 420.0);
        assert_eq!(clamp_width(Pane::Inspector, 100.0), 300.0);
        assert_eq!(clamp_width(Pane::Inspector, 500.0), 500.0);
        assert_eq!(ViewMode::Rich.toggled(), ViewMode::Terminal);
    }
}
