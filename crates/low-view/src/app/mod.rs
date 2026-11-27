//! The desktop app's model and reducer, independent of any UI library.
//!
//! Every change to the app goes through [`reduce`]: events from the session host, the
//! UI's clicks and keys, and the results of earlier work all arrive as [`AppAction`]s.
//! `reduce` updates the [`AppModel`] and returns the [`Effect`]s to run (open a session,
//! store a key, write `app.toml`); the frontend runs them and feeds the results back as
//! [`AppAction::Done`]. The model does no IO, so all of it is tested here.

mod action;
mod layout;
mod model;
mod onboarding;
mod reduce;

pub use action::{ApiKey, AppAction, Effect, Notification, Outcome, UiAction};
pub use layout::{Layout, OpenRef, SavedState, SidebarState, WindowSize};
pub use model::{AppModel, OpenRow, ProjectEntry, Route, SessionEntry, Starting, Toast};
pub use onboarding::{
    Check, CloudForm, CloudProvider, LocalForm, LocalInfo, ModelList, Onboarding, OnboardingAction,
    ProjectForm, ServerForm, ServerModels, Source, Step,
};
pub use reduce::reduce;
