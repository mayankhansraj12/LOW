//! What the store and the engine use of `low_attach`, behind one trait, so a test can put
//! a fake reader in its place: an integration test's binary is not `low`, so the reader
//! child (`worker::run`, which starts `current_exe()`) cannot run there.

use low_attach::Sniffed;
use low_attach::worker::{Done, Job, Refused};
use low_types::{FileBlock, FilePlan, FileTotal, InputLimits, Room, StageProgress, Unreadable};
use std::future::Future;
use std::pin::Pin;

/// A reader job under way ([`Readers::run`]).
pub type Reading<'a> = Pin<Box<dyn Future<Output = Result<Done, Refused>> + Send + 'a>>;

/// The readers the store runs and the plan the engine follows. [`LowAttach`] is the real
/// one; tests give a fake ([`super::Store::open_with`]).
pub trait Readers: Send + Sync {
    /// What a file is, from its first bytes and its name (`low_attach::sniff`).
    fn sniff(&self, head: &[u8], name: &str) -> Result<Sniffed, Unreadable>;
    /// A text file's bytes as UTF-8 (`low_attach::text::decode`).
    fn decode(&self, bytes: &[u8]) -> Option<String>;
    /// One job in a reader child (`low_attach::worker::run_full`, with the job's time
    /// limit; at most `low_attach::worker::MAX_CHILDREN` at once). A refusal carries what
    /// the reader learnt before it gave up, for its words ([`Refused::unreadable`]).
    fn run<'a>(&'a self, job: Job, on: &'a (dyn Fn(StageProgress) + Send + Sync)) -> Reading<'a>;
    /// How a file would go to a route (`low_attach::plan`).
    fn plan(&self, file: &FileBlock, limits: &InputLimits, room: &Room) -> FilePlan;
    /// What planned files cost in all, and the status line's words (`low_attach::total`).
    fn total(&self, plans: &[FilePlan], room: &Room) -> FileTotal {
        low_attach::total(plans, room)
    }
}

/// `low_attach` itself.
#[derive(Clone, Copy, Debug, Default)]
pub struct LowAttach;

impl Readers for LowAttach {
    fn sniff(&self, head: &[u8], name: &str) -> Result<Sniffed, Unreadable> {
        low_attach::sniff(head, name)
    }

    fn decode(&self, bytes: &[u8]) -> Option<String> {
        low_attach::text::decode(bytes)
    }

    fn run<'a>(&'a self, job: Job, on: &'a (dyn Fn(StageProgress) + Send + Sync)) -> Reading<'a> {
        let limit = job.limit();
        Box::pin(low_attach::worker::run_full(job, limit, on))
    }

    fn plan(&self, file: &FileBlock, limits: &InputLimits, room: &Room) -> FilePlan {
        low_attach::plan(file, limits, room)
    }
}
