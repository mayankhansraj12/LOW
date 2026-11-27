//! What the app remembers between runs (`<state>/app.toml`): the window, the sidebar and
//! the sessions that were open.

use low_types::{ProjectId, SessionId};
use serde::{Deserialize, Serialize};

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
            width: 260.0,
            visible: true,
        }
    }
}

/// The parts of the window's arrangement the app keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Layout {
    pub window: Option<WindowSize>,
    pub sidebar: SidebarState,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowSize>,
    pub sidebar: SidebarState,
    pub open: Vec<OpenRef>,
}

impl Default for SavedState {
    fn default() -> Self {
        Self {
            v: STATE_VERSION,
            active: None,
            window: None,
            sidebar: SidebarState::default(),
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
    fn round_trips_through_toml() {
        let s = SavedState {
            v: STATE_VERSION,
            active: Some(SessionId("s2".into())),
            window: Some(WindowSize {
                width: 1200.0,
                height: 800.0,
            }),
            sidebar: SidebarState {
                width: 300.0,
                visible: false,
            },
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
    }
}
