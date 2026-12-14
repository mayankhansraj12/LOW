//! Background commands (plan-windows-shell 2.3): `bash` with `background` starts one,
//! `bash_output` reads it, `bash_kill` stops it, and each ends when the session closes.
//! One table per engine; ids are `b1`, `b2`, …, never reused. Stub: lane B2 fills it
//! (`procs/{table,log}.rs`); until then the table is always empty.

use low_types::{ProcessNode, ProcessStop};

/// The session's background commands.
#[derive(Debug)]
pub struct ProcTable {
    /// At most this many run at once (`[shell] background_max`).
    max: u32,
}

impl Default for ProcTable {
    fn default() -> Self {
        Self::new(crate::config::ShellConfig::default().background_max)
    }
}

impl ProcTable {
    pub fn new(max: u32) -> ProcTable {
        ProcTable { max }
    }

    /// How many may run at once.
    pub fn max(&self) -> u32 {
        self.max
    }

    /// Every command the session started, running or ended, by id
    /// ([`low_types::Snapshot::processes`]).
    pub fn nodes(&self) -> Vec<ProcessNode> {
        Vec::new()
    }

    /// One command by id.
    pub fn node(&self, _id: &str) -> Option<ProcessNode> {
        None
    }

    /// Whether one runs: hibernation waits until none does.
    pub fn any_running(&self) -> bool {
        false
    }

    /// Stop a running command and all it started; its node afterwards, `None` when no
    /// command of that id runs.
    pub fn stop(&self, _id: &str, _why: ProcessStop) -> Option<ProcessNode> {
        None
    }

    /// Stop every running command (the session closes, a rewind, LOW quits): the nodes
    /// stopped.
    pub fn stop_all(&self, _why: ProcessStop) -> Vec<ProcessNode> {
        Vec::new()
    }
}
