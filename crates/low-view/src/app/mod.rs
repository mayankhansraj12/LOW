//! The desktop app's model and reducer, independent of any UI library.
//!
//! Every change to the app goes through [`reduce`]: events from the session host, the
//! UI's clicks and keys, and the results of earlier work all arrive as [`AppAction`]s.
//! `reduce` updates the [`AppModel`] and returns the [`Effect`]s to run (open a session,
//! store a key, write `app.toml`); the frontend runs them and feeds the results back as
//! [`AppAction::Done`]. Work that takes a while (key checks, model lists, downloads) runs
//! as host jobs, whose progress comes back as `AppEvent::Job`. The model does no IO, so
//! all of it is tested here.

mod action;
pub mod broad;
pub mod chatgpt;
mod external;
pub mod hf;
mod layout;
pub mod mcp;
mod model;
mod models;
mod notify;
mod onboarding;
mod overlays;
pub mod permissions;
pub mod plan;
mod reduce;
pub mod review;
mod rows;
pub mod settings;
pub mod terminal;
pub mod trust;
pub mod usage;

pub use action::{
    ApiKey, AppAction, Effect, HostChange, LocalModelChange, MemoryFile, Notification, Outcome,
    Request, StoreUsage, Swept, TerminalEffect, TerminalOutcome, UiAction,
};
pub use layout::{
    InspectorState, InspectorTab, Layout, OpenRef, SavedState, SidebarState, ViewMode, WindowSize,
    clamp_width,
};
pub use model::{
    AppModel, Clock, EffortSet, EngineState, ModelsView, OpenRow, ProjectEntry, Route,
    SessionEntry, SessionFacts, SettingsSection, SidebarFilter, Starting, Toast, ToastAction,
};
pub use models::{
    ActivityItem, BenchState, CloudLine, FINDING, FileList, FootLine, FootModel, LOOK_UP_HF,
    LOOKUP, LoadRecord, LoadSegment, LoadView, ModelDownload, ModelQueue, ModelState, ModelsAction,
    ModelsState, ModelsTab, PickerRow, PullButton, PullState, QueueNote, READS_IMAGES, SegmentFill,
    ServerOp, SpeedSamples, cache_note, ctx_k, file_fit, load_view, machine_line, queue_note,
    recommended_because, would_use,
};
pub use notify::{NotifyKind, NotifySettings, NotifyState, Standing, duration};
pub use onboarding::{
    BarTone, Check, CloudForm, CloudProvider, DEFAULT_WINDOW, Download, DownloadButton,
    DownloadState, DownloadView, Ended, FirstSession, Fit, Installed, JobPurpose, KEEP_GOING,
    LineMark, LocalChoice, LocalForm, LocalInfo, NO_MODEL, Onboarding, OnboardingAction, Preset,
    ProjectForm, SET_UP_MODEL, ServerForm, Source, Step, Stop, Suggestion, context_label,
    last_used,
};
pub use overlays::{
    Offer, PaletteAction, PaletteState, RECENT_KEPT, SWITCHER_REVEAL_SECS, SwitcherAction,
    SwitcherState,
};
pub use reduce::reduce;
pub use rows::{RowState, matches, second_line, short_model};
