//! Types shared by the app shell and the session host. Serialisable, so a terminal `low`
//! can later talk to a running app over IPC with the same messages.

use crate::ids::SessionId;
use crate::ops::Level;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// A project: a folder the user works in.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProjectId(pub String);

impl std::fmt::Display for ProjectId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,
    pub path: PathBuf,
    pub name: String,
    /// Unix seconds.
    pub last_opened: i64,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub trusted: bool,
}

/// A saved session, as the sidebar lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionMeta {
    pub id: SessionId,
    pub title: String,
    pub model: String,
    /// Messages the user sent.
    pub turns: u32,
    /// Unix seconds of the last write.
    pub updated: i64,
    #[serde(default)]
    pub cost_usd: f64,
}

/// What a session is doing, for the sidebar's status dots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    /// Not running, or open and waiting for the user's next message.
    #[default]
    Idle,
    /// Resolving the model or starting a local server.
    Starting,
    Running,
    NeedsApproval,
    Asked,
    /// The last turn ended with an error.
    Failed,
    /// A turn finished while the session was not on screen (cleared when viewed).
    Finished,
}

impl SessionStatus {
    pub fn needs_user(self) -> bool {
        matches!(self, Self::NeedsApproval | Self::Asked)
    }

    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Starting | Self::Running | Self::NeedsApproval | Self::Asked
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenSession {
    /// A new session in a project, with the default model unless one is named.
    New {
        project: ProjectId,
        #[serde(default)]
        model: Option<String>,
    },
    Resume {
        project: ProjectId,
        id: SessionId,
    },
}

impl OpenSession {
    pub fn project(&self) -> &ProjectId {
        match self {
            Self::New { project, .. } | Self::Resume { project, .. } => project,
        }
    }
}

/// From the host to the app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum AppEvent {
    SessionOpened {
        id: SessionId,
        project: ProjectId,
        model: String,
    },
    OpenFailed {
        project: ProjectId,
        error: String,
    },
    SessionClosed {
        id: SessionId,
    },
    Status {
        id: SessionId,
        status: SessionStatus,
    },
    Titled {
        id: SessionId,
        title: String,
    },
    SessionsChanged {
        project: ProjectId,
    },
    ProjectsChanged,
    Notice {
        level: Level,
        text: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_events_round_trip() {
        let e = AppEvent::Status {
            id: SessionId("s1".into()),
            status: SessionStatus::NeedsApproval,
        };
        let s = serde_json::to_string(&e).unwrap();
        assert!(s.contains("\"needs_approval\""), "{s}");
        assert_eq!(serde_json::from_str::<AppEvent>(&s).unwrap(), e);
        assert!(SessionStatus::Asked.needs_user());
        assert!(!SessionStatus::Finished.is_active());
    }
}
