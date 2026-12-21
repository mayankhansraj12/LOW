//! The table of a session's background commands, and each command's life in it.
//!
//! A command is [reserved](ProcTable::reserve) (it gets its id and its log), [run]
//! (ProcTable::run) (a waiter owns the child until it ends), then [announced]
//! (ProcTable::announce) once it outlived [`AT_ONCE`] — or [discarded]
//! (ProcTable::discard) when it ended before: that call is a normal result.
//!
//! **Ended.** A command has ended when its stdout and stderr have both closed and its
//! shell has exited: the waiter joins the pumps, then reaps the shell. Until it is reaped,
//! the shell's pid holds the process group's id on unix, so a signal to the group never
//! reaches someone else's.
//!
//! **Quiet.** Nothing polls. The pumps wait on the pipes and `bash_output` on a [`Notify`]
//! and one timer of its own. A busy command tells frontends its counters at most once a
//! second ([`EVERY`]), by one timer that runs only while it prints; a quiet one sends
//! nothing.
//!
//! **Stopping.** Unix: `SIGTERM` to the group, then `SIGKILL` after [`TERM_GRACE`] for
//! what is left. Windows: the Job object is terminated at once.
//!
//! **Crashes.** `<session>/procs.json` holds the next id and the running commands (with
//! their process group and start time). Opening the session again ([`ProcTable::open`])
//! stops, on unix, a group that outlived LOW, and lists it as stopped (`crashed`). On
//! Windows the Job object ends the tree with LOW, even when it crashes.

use super::log::{LOG_CAP, Log};
use crate::proc::Tree;
use low_types::{Event, ItemId, ProcessNode, ProcessState, ProcessStop};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};
use tokio::sync::{Notify, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

/// A busy command's counters go to frontends at most this often.
pub const EVERY: Duration = Duration::from_secs(1);
/// Unix: how long a stopped command has between `SIGTERM` and `SIGKILL`.
pub const TERM_GRACE: Duration = Duration::from_secs(2);
/// A command that ends within this is a normal result, not kept in the background.
pub const AT_ONCE: Duration = Duration::from_millis(300);

/// The session's background commands. One per engine; ids are `b1`, `b2`, …, never
/// reused in the session (also across hibernation: `procs.json` keeps the next).
pub struct ProcTable {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for ProcTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProcTable")
            .field("max", &self.shared.max)
            .field("nodes", &self.nodes())
            .finish()
    }
}

struct Shared {
    max: u32,
    /// The most output kept in a log file ([`LOG_CAP`]).
    cap: AtomicU64,
    /// `<session>/procs.json`; `None`: nothing is kept across opens.
    file: Option<PathBuf>,
    /// The transcript item the running call belongs to (see [`ProcTable::at_item`]).
    item: AtomicU64,
    inner: Mutex<Inner>,
    /// Who hears [`Event::Process`]: the engine's subscribers.
    sinks: Mutex<Vec<mpsc::UnboundedSender<Event>>>,
}

#[derive(Default)]
struct Inner {
    /// The number of the last id given.
    next: u64,
    procs: Vec<Arc<Proc>>,
    /// What the model has yet to hear, by command id.
    untold: Vec<(String, String)>,
    /// The context epoch the model last heard of the table in.
    epoch: Option<u32>,
    /// Foreground `bash` calls that may move to the background, by call id.
    movable: HashMap<String, oneshot::Sender<()>>,
}

/// What `procs.json` holds.
#[derive(Default, Serialize, Deserialize)]
struct Saved {
    next: u64,
    #[serde(default)]
    running: Vec<ProcessNode>,
}

/// What a background command is started as.
pub(crate) struct Meta {
    pub call: String,
    pub command: String,
    pub label: Option<String>,
    pub sandboxed: bool,
    /// Its log goes here, as `<id>.txt`.
    pub spill_dir: PathBuf,
}

/// One background command.
pub(crate) struct Proc {
    pub id: String,
    number: u64,
    /// The transcript item of the call that started it.
    item: u64,
    shared: Weak<Shared>,
    st: Mutex<St>,
    /// New lines, a match, the end.
    notify: Notify,
}

struct St {
    node: ProcessNode,
    log: Log,
    tree: Option<Tree>,
    /// Kept in the background (it outlived [`AT_ONCE`], or was moved there).
    announced: bool,
    /// Both pipes closed and the shell reaped.
    ended: bool,
    /// When frontends last heard its counters, and the bytes they heard.
    sent: Option<Instant>,
    sent_bytes: u64,
    /// A send is due at `sent + EVERY`.
    scheduled: bool,
    /// `bash_output` calls waiting for a line that matches: (id, pattern, the match).
    watches: Vec<(u64, regex::Regex, Option<String>)>,
    next_watch: u64,
}

impl Default for ProcTable {
    fn default() -> Self {
        Self::new(crate::config::ShellConfig::default().background_max)
    }
}

impl ProcTable {
    /// A table that keeps nothing across opens (tests, a sub-agent's engine).
    pub fn new(max: u32) -> ProcTable {
        Self::make(max, None, Inner::default())
    }

    /// The table of the session in `session_dir`: ids go on from where they were, and a
    /// command that outlived a crash of LOW is stopped (unix) and listed as `crashed`.
    pub fn open(max: u32, session_dir: &Path) -> ProcTable {
        let file = session_dir.join("procs.json");
        let saved: Saved = std::fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let had = !saved.running.is_empty();
        let mut inner = Inner {
            next: saved.next,
            ..Inner::default()
        };
        let table = Self::make(max, Some(file), Inner::default());
        // Every group first, so none of the session's commands still runs while the logs
        // are checked.
        #[cfg(unix)]
        for node in &saved.running {
            if let Some(pid) = node.pid {
                reap(pid, node.started_ms);
            }
        }
        for mut node in saved.running {
            node.state = ProcessState::Stopped;
            node.why = Some(ProcessStop::Crashed);
            node.ended_ms = Some(now_ms());
            node.pid = None;
            let number = node.id.trim_start_matches('b').parse().unwrap_or(0);
            inner.next = inner.next.max(number);
            let path = node.log.as_deref().map(Path::new);
            let path = path.and_then(|p| own_log(session_dir, p));
            let log = path.and_then(|p| Log::reopen(&p, LOG_CAP, node.lines).ok());
            let Some(log) = log else { continue };
            inner.untold.push((
                node.id.clone(),
                format!(
                    "Background command {} ({}) was stopped: it outlived LOW, which closed without stopping it.",
                    node.id, node.command
                ),
            ));
            inner.procs.push(Arc::new(Proc {
                id: node.id.clone(),
                number,
                item: 0,
                shared: Arc::downgrade(&table.shared),
                notify: Notify::new(),
                st: Mutex::new(St::new(node, log, true, true)),
            }));
        }
        *table.shared.inner.lock().unwrap() = inner;
        if had {
            table.shared.save();
        }
        table
    }

    fn make(max: u32, file: Option<PathBuf>, inner: Inner) -> ProcTable {
        ProcTable {
            shared: Arc::new(Shared {
                max,
                cap: AtomicU64::new(LOG_CAP),
                file,
                item: AtomicU64::new(0),
                inner: Mutex::new(inner),
                sinks: Mutex::new(Vec::new()),
            }),
        }
    }

    /// How many may run at once.
    pub fn max(&self) -> u32 {
        self.shared.max
    }

    /// The most output a command's log keeps ([`LOG_CAP`]); tests make it small.
    pub fn set_log_cap(&self, bytes: u64) {
        self.shared.cap.store(bytes, Ordering::Relaxed);
    }

    /// Frontends that hear [`Event::Process`] (the engine adds each subscriber).
    pub fn subscribe(&self, tx: mpsc::UnboundedSender<Event>) {
        self.shared.sinks.lock().unwrap().push(tx);
    }

    /// The transcript item the call about to run belongs to (the engine says so before
    /// each call): a rewind to an earlier message stops what it starts
    /// ([`Self::stop_after`]).
    pub fn at_item(&self, item: ItemId) {
        self.shared.item.store(item.0, Ordering::Relaxed);
    }

    /// Every command the session started, running or ended, by id
    /// ([`low_types::Snapshot::processes`]).
    pub fn nodes(&self) -> Vec<ProcessNode> {
        self.shared
            .all()
            .iter()
            .filter_map(|p| {
                let st = p.lock();
                st.announced.then(|| st.node.clone())
            })
            .collect()
    }

    /// One command by id.
    pub fn node(&self, id: &str) -> Option<ProcessNode> {
        self.shared.find(id).map(|p| p.lock().node.clone())
    }

    /// Whether one runs: hibernation waits until none does.
    pub fn any_running(&self) -> bool {
        self.running() > 0
    }

    /// How many run now.
    pub fn running(&self) -> usize {
        self.shared
            .all()
            .iter()
            .filter(|p| p.lock().node.running())
            .count()
    }

    /// The file that holds all a command printed.
    pub fn log_path(&self, id: &str) -> Option<PathBuf> {
        self.shared
            .find(id)
            .map(|p| p.lock().log.path().to_path_buf())
    }

    /// The last lines a command printed (about 256 KB at most), for frontends.
    pub fn tail(&self, id: &str) -> Option<String> {
        self.shared
            .find(id)
            .map(|p| p.lock().log.tail().to_string())
    }

    /// Stop a running command and all it started; its node afterwards (also told to
    /// subscribers), `None` when no command of that id runs.
    pub fn stop(&self, id: &str, why: ProcessStop) -> Option<ProcessNode> {
        let node = self.shared.find(id)?.stop(why)?;
        self.shared.after_stop(std::slice::from_ref(&node));
        Some(node)
    }

    /// Stop every running command (the session closes, LOW quits): the nodes stopped.
    pub fn stop_all(&self, why: ProcessStop) -> Vec<ProcessNode> {
        self.stop_where(why, |_| true)
    }

    /// A rewind to transcript item `to` (a user message): stop the commands started after
    /// it, before any file is put back. The nodes stopped (`why: rewind`).
    pub fn stop_after(&self, to: ItemId) -> Vec<ProcessNode> {
        self.stop_where(ProcessStop::Rewind, |p| p.item > to.0)
    }

    /// How many running commands a rewind to `to` would stop ([`Self::stop_after`]), for
    /// its preview ("Stops 1 background command started after this message.").
    pub fn running_after(&self, to: ItemId) -> usize {
        self.shared
            .all()
            .iter()
            .filter(|p| p.item > to.0 && p.lock().node.running())
            .count()
    }

    /// Stop the commands started after `ms` (milliseconds since 1970), as a rewind does.
    pub fn stop_started_after(&self, ms: u64) -> Vec<ProcessNode> {
        self.stop_where(ProcessStop::Rewind, |p| p.lock().node.started_ms > ms)
    }

    fn stop_where(&self, why: ProcessStop, pick: impl Fn(&Proc) -> bool) -> Vec<ProcessNode> {
        let stopped: Vec<ProcessNode> = self
            .shared
            .all()
            .iter()
            .filter(|p| pick(p))
            .filter_map(|p| p.stop(why))
            .collect();
        self.shared.after_stop(&stopped);
        stopped
    }

    /// What the model should hear with its next request, in context epoch `epoch`: each
    /// command that ended since (once), and in a new epoch the ones still running.
    pub fn notes(&self, epoch: u32) -> Vec<String> {
        let mut inner = self.shared.inner.lock().unwrap();
        let mut out: Vec<String> = inner.untold.drain(..).map(|(_, t)| t).collect();
        let new_epoch = inner.epoch.is_some_and(|e| e != epoch);
        inner.epoch = Some(epoch);
        if new_epoch {
            let running: Vec<String> = inner
                .procs
                .iter()
                .filter_map(|p| {
                    let st = p.lock();
                    (st.announced && st.node.running()).then(|| {
                        format!(
                            "{} `{}` (started {})",
                            st.node.id,
                            st.node.command,
                            hour_minute(st.node.started_ms)
                        )
                    })
                })
                .collect();
            if !running.is_empty() {
                out.push(format!(
                    "Background commands still running: {}.",
                    running.join(", ")
                ));
            }
        }
        out
    }

    /// The refusal when no more may start now.
    pub fn room(&self) -> Result<(), String> {
        let max = self.shared.max as usize;
        if self.running() < max {
            return Ok(());
        }
        Err(match max {
            1 => "1 background command already runs in this session; stop it with bash_kill first."
                .to_string(),
            n => format!(
                "{n} background commands already run in this session; stop one with bash_kill first."
            ),
        })
    }

    /// The user's "Keep running in the background" for the running `bash` call `call`
    /// (`Op::BackgroundCall`): whether that call was asked to move. `Err` when no more
    /// may run in the background now; `Ok(false)` when no such call runs.
    pub fn background_call(&self, call: &str) -> Result<bool, String> {
        if !self.shared.inner.lock().unwrap().movable.contains_key(call) {
            return Ok(false);
        }
        self.room()?;
        let tx = self.shared.inner.lock().unwrap().movable.remove(call);
        Ok(tx.is_some_and(|tx| tx.send(()).is_ok()))
    }

    /// A foreground `bash` call that may move to the background while it runs.
    pub(crate) fn movable(&self, call: &str) -> Movable {
        let (tx, rx) = oneshot::channel();
        self.shared
            .inner
            .lock()
            .unwrap()
            .movable
            .insert(call.to_string(), tx);
        Movable {
            shared: Arc::downgrade(&self.shared),
            call: call.to_string(),
            rx: Some(rx),
        }
    }

    /// A new command's place: its id and its log. Refused when the table is full or the
    /// log cannot be made.
    pub(crate) fn reserve(&self, meta: Meta) -> Result<Arc<Proc>, String> {
        self.room()?;
        let mut inner = self.shared.inner.lock().unwrap();
        let number = inner.next + 1;
        let id = format!("b{number}");
        let path = meta.spill_dir.join(format!("{id}.txt"));
        let log = Log::create(&path, self.shared.cap.load(Ordering::Relaxed))
            .map_err(|e| format!("cannot keep its output in {}: {e}", path.display()))?;
        inner.next = number;
        let node = ProcessNode {
            id: id.clone(),
            call: meta.call,
            command: meta.command,
            label: meta.label,
            state: ProcessState::Running,
            started_ms: now_ms(),
            log: Some(path.display().to_string()),
            sandboxed: meta.sandboxed,
            ..ProcessNode::default()
        };
        let proc = Arc::new(Proc {
            id,
            number,
            item: self.shared.item.load(Ordering::Relaxed),
            shared: Arc::downgrade(&self.shared),
            notify: Notify::new(),
            st: Mutex::new(St::new(node, log, false, false)),
        });
        inner.procs.push(proc.clone());
        Ok(proc)
    }

    /// Hand a reserved command's child to its waiter: `readers` are the pumps of its
    /// stdout and stderr, which feed [`Proc::push`].
    pub(crate) fn run(
        &self,
        proc: &Arc<Proc>,
        mut child: tokio::process::Child,
        tree: Tree,
        readers: Vec<tokio::task::JoinHandle<()>>,
    ) {
        {
            let mut st = proc.lock();
            st.node.pid = child.id();
            st.tree = Some(tree);
        }
        self.shared.save();
        let proc = proc.clone();
        tokio::spawn(async move {
            for r in readers {
                let _ = r.await;
            }
            {
                // Stopped meanwhile: what is left of its group goes before the shell is
                // reaped (until then the group's id cannot be anyone else's).
                let mut st = proc.lock();
                if !st.node.running()
                    && let Some(t) = st.tree.as_mut()
                {
                    t.kill();
                }
            }
            let status = child.wait().await.ok();
            proc.finish(status);
        });
    }

    /// Keep a running command in the background: frontends hear of it. `false` when it
    /// ended meanwhile (then [`Self::discard`] it).
    pub(crate) fn announce(&self, proc: &Arc<Proc>) -> bool {
        let node = {
            let mut st = proc.lock();
            if st.ended {
                return false;
            }
            st.announced = true;
            st.sent = Some(Instant::now());
            st.sent_bytes = st.node.bytes;
            st.node.clone()
        };
        self.shared.emit(node);
        self.shared.save();
        true
    }

    /// Keep a command the user moved to the background, even when it ended meanwhile.
    pub(crate) fn keep(&self, proc: &Arc<Proc>) {
        let (node, note) = {
            let mut st = proc.lock();
            st.announced = true;
            st.sent = Some(Instant::now());
            st.sent_bytes = st.node.bytes;
            let note = if st.ended { end_note(&st.node) } else { None };
            (st.node.clone(), note)
        };
        self.shared.emit(node);
        if let Some(note) = note {
            let mut inner = self.shared.inner.lock().unwrap();
            inner.untold.push((proc.id.clone(), note));
        }
        self.shared.save();
    }

    /// A command that ended at once: it leaves the table, and its id goes back.
    pub(crate) fn discard(&self, proc: &Arc<Proc>) {
        {
            let mut inner = self.shared.inner.lock().unwrap();
            inner.procs.retain(|p| !Arc::ptr_eq(p, proc));
            if inner.next == proc.number {
                inner.next -= 1;
            }
        }
        let _ = std::fs::remove_file(proc.lock().log.path());
        self.shared.save();
    }

    /// `bash_output`: what command `id` printed since the last read, after waiting up to
    /// `wait` for it to end or for a new line that matches `until`.
    pub async fn read(
        &self,
        id: &str,
        wait: Duration,
        until: Option<&regex::Regex>,
        cancel: &CancellationToken,
    ) -> Result<ProcRead, ReadError> {
        let proc = self
            .shared
            .find(id)
            .ok_or_else(|| ReadError::Unknown(id.to_string()))?;
        let deadline = tokio::time::Instant::now() + wait;
        let mut watch = None;
        let matched = loop {
            let notified = proc.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let mut st = proc.lock();
                if let Some(re) = until {
                    match watch {
                        None => {
                            if let Some(m) = st.log.unread_match(re) {
                                break Some(m);
                            }
                            let w = st.next_watch;
                            st.next_watch += 1;
                            st.watches.push((w, re.clone(), None));
                            watch = Some(w);
                        }
                        Some(w) => {
                            if let Some(m) = st
                                .watches
                                .iter()
                                .find(|x| x.0 == w)
                                .and_then(|x| x.2.clone())
                            {
                                break Some(m);
                            }
                        }
                    }
                }
                if !st.node.running() || wait.is_zero() {
                    break None;
                }
            }
            tokio::select! {
                _ = &mut notified => {}
                _ = tokio::time::sleep_until(deadline) => break None,
                _ = cancel.cancelled() => {
                    if let Some(w) = watch {
                        proc.lock().watches.retain(|x| x.0 != w);
                    }
                    return Err(ReadError::Cancelled);
                }
            }
        };
        let (node, taken, path) = {
            let mut st = proc.lock();
            if let Some(w) = watch {
                st.watches.retain(|x| x.0 != w);
            }
            let taken = st.log.take();
            (st.node.clone(), taken, st.log.path().to_path_buf())
        };
        if !node.running() {
            // The model sees the end here: no reminder later.
            self.shared
                .inner
                .lock()
                .unwrap()
                .untold
                .retain(|(i, _)| *i != node.id);
        }
        Ok(ProcRead {
            node,
            text: taken.text,
            skipped: taken.skipped,
            capped: taken
                .capped
                .then(|| self.shared.cap.load(Ordering::Relaxed)),
            matched,
            log: path,
        })
    }
}

/// What [`ProcTable::read`] gives.
pub struct ProcRead {
    pub node: ProcessNode,
    /// New whole lines (the tail when there were too many).
    pub text: String,
    /// Lines between the last read and `text`, not shown.
    pub skipped: u64,
    /// Output past this many bytes was printed and not kept (told once).
    pub capped: Option<u64>,
    /// The text that matched `until`.
    pub matched: Option<String>,
    pub log: PathBuf,
}

impl ProcRead {
    /// The result the model reads: `[b1 · running · 0:42]`, then the new output.
    pub fn render(&self) -> String {
        let mut out = format!("[{}]", state_words(&self.node, true));
        if self.skipped > 0 {
            out.push_str(&format!(
                "\n[… {} earlier lines not shown; all of it: {}]",
                thousands(self.skipped),
                self.log.display()
            ));
        }
        let text = self.text.trim_end_matches('\n');
        if text.is_empty() && self.skipped == 0 {
            out.push_str("\n(no new output)");
        } else if !text.is_empty() {
            out.push('\n');
            out.push_str(text);
        }
        if let Some(cap) = self.capped {
            let size = match cap / (1024 * 1024) {
                0 => format!("{} bytes", thousands(cap)),
                mb => format!("{mb} MB"),
            };
            out.push_str(&format!("\n[output past {size} was not kept]"));
        }
        if let Some(m) = &self.matched {
            out.push_str(&format!("\n[matched: {m}]"));
        }
        out
    }

    /// The row's detail: `running · 3 new lines`.
    pub fn detail(&self) -> String {
        let n = self.text.lines().count() as u64 + self.skipped;
        format!(
            "{} · {n} new line{}",
            state_words(&self.node, false),
            if n == 1 { "" } else { "s" }
        )
    }
}

#[derive(Debug)]
pub enum ReadError {
    Unknown(String),
    Cancelled,
}

/// `b1 · running · 0:42`, `b1 · exited 0 · 1:12`, `b1 · exit code 101 · 0:07`,
/// `b1 · stopped` (with the id), or the same without it.
fn state_words(node: &ProcessNode, with_id: bool) -> String {
    let took = node
        .ended_ms
        .unwrap_or_else(now_ms)
        .saturating_sub(node.started_ms);
    let words = match (node.state, node.exit) {
        (ProcessState::Running, _) => format!("running · {}", clock(took)),
        (ProcessState::Exited, _) => format!("exited 0 · {}", clock(took)),
        (ProcessState::Failed, Some(c)) => format!("exit code {c} · {}", clock(took)),
        (ProcessState::Failed, None) => format!("ended by a signal · {}", clock(took)),
        (ProcessState::Stopped, _) => "stopped".to_string(),
    };
    if with_id {
        format!("{} · {words}", node.id)
    } else {
        words
    }
}

/// A foreground call's way to the background (`Op::BackgroundCall`); it stops being
/// movable when dropped.
pub(crate) struct Movable {
    shared: Weak<Shared>,
    call: String,
    rx: Option<oneshot::Receiver<()>>,
}

impl Movable {
    /// Resolves when the user moved the call (never resolves again after that).
    pub async fn asked(&mut self) {
        match self.rx.as_mut() {
            Some(rx) => {
                if rx.await.is_ok() {
                    self.rx = None;
                    return;
                }
                self.rx = None;
                std::future::pending::<()>().await
            }
            None => std::future::pending::<()>().await,
        }
    }
}

impl Drop for Movable {
    fn drop(&mut self) {
        if let Some(s) = self.shared.upgrade() {
            s.inner.lock().unwrap().movable.remove(&self.call);
        }
    }
}

impl Shared {
    fn all(&self) -> Vec<Arc<Proc>> {
        self.inner.lock().unwrap().procs.clone()
    }

    /// An announced command by id.
    fn find(&self, id: &str) -> Option<Arc<Proc>> {
        self.all()
            .into_iter()
            .find(|p| p.id == id && p.lock().announced)
    }

    fn emit(&self, node: ProcessNode) {
        self.sinks
            .lock()
            .unwrap()
            .retain(|s| s.send(Event::Process(node.clone())).is_ok());
    }

    fn after_stop(&self, stopped: &[ProcessNode]) {
        if stopped.is_empty() {
            return;
        }
        {
            let mut inner = self.inner.lock().unwrap();
            for n in stopped {
                if n.why == Some(ProcessStop::User) {
                    inner.untold.push((
                        n.id.clone(),
                        format!(
                            "The user stopped background command {} ({}).",
                            n.id, n.command
                        ),
                    ));
                }
            }
        }
        self.save();
    }

    /// Write `procs.json`: the next id, and the running commands with their groups.
    fn save(&self) {
        let Some(path) = &self.file else { return };
        let saved = {
            let inner = self.inner.lock().unwrap();
            Saved {
                next: inner.next,
                running: inner
                    .procs
                    .iter()
                    .filter_map(|p| {
                        let st = p.lock();
                        (st.node.running() && st.node.pid.is_some()).then(|| st.node.clone())
                    })
                    .collect(),
            }
        };
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            // A new file, never one found at the name (a link put there is not followed).
            let tmp = path.with_extension("json.tmp");
            let _ = std::fs::remove_file(&tmp);
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)?;
            std::io::Write::write_all(&mut f, &serde_json::to_vec(&saved).unwrap_or_default())?;
            drop(f);
            std::fs::rename(&tmp, path)
        };
        if let Err(e) = write() {
            tracing::debug!("cannot keep the background commands' list: {e}");
        }
    }
}

impl St {
    fn new(node: ProcessNode, log: Log, announced: bool, ended: bool) -> St {
        St {
            node,
            log,
            tree: None,
            announced,
            ended,
            sent: None,
            sent_bytes: 0,
            scheduled: false,
            watches: Vec::new(),
            next_watch: 0,
        }
    }

    /// Lines just finished: the counters, and the `until` patterns waiting for one.
    fn lines(&mut self, lines: &[String]) {
        self.node.lines = self.log.lines;
        self.node.bytes = self.log.bytes;
        for (_, re, matched) in self.watches.iter_mut().filter(|w| w.2.is_none()) {
            *matched = lines
                .iter()
                .find_map(|l| re.find(l).map(|m| m.as_str().to_string()));
        }
    }
}

impl Proc {
    fn lock(&self) -> MutexGuard<'_, St> {
        self.st.lock().unwrap()
    }

    /// Text stream `stream` (0 stdout, 1 stderr) printed, escape sequences taken out.
    pub fn push(self: &Arc<Self>, stream: usize, text: &str) {
        let mut st = self.lock();
        let lines = st.log.push(stream, text);
        if lines.is_empty() {
            return;
        }
        st.lines(&lines);
        self.tell(&mut st);
        drop(st);
        self.notify.notify_waiters();
    }

    /// What a command printed in the foreground before it moved here (cleaned): the
    /// call's result shows it, so it counts as read.
    pub fn seed(&self, text: &str) {
        let mut st = self.lock();
        st.log.seed(text);
        st.lines(&[]);
    }

    /// Everything it printed (a command that ended at once), the last `limit` bytes, and
    /// its exit code (`None`: a signal ended it).
    pub fn output(&self, limit: u64) -> (String, Option<i32>) {
        let st = self.lock();
        (st.log.all(limit), st.node.exit)
    }

    /// Wait until it has ended.
    pub async fn ended(&self) {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.lock().ended {
                return;
            }
            notified.await;
        }
    }

    /// Frontends hear the counters at most once every [`EVERY`].
    fn tell(self: &Arc<Self>, st: &mut St) {
        if !st.announced || st.ended || !st.node.running() || st.node.bytes == st.sent_bytes {
            return;
        }
        let now = Instant::now();
        match st.sent {
            Some(t) if now.duration_since(t) < EVERY => {
                if st.scheduled {
                    return;
                }
                let Ok(rt) = tokio::runtime::Handle::try_current() else {
                    return;
                };
                st.scheduled = true;
                let me = Arc::downgrade(self);
                rt.spawn(async move {
                    tokio::time::sleep_until((t + EVERY).into()).await;
                    if let Some(me) = me.upgrade() {
                        me.flush();
                    }
                });
            }
            _ => {
                st.sent = Some(now);
                st.sent_bytes = st.node.bytes;
                self.emit(st.node.clone());
            }
        }
    }

    fn flush(&self) {
        let mut st = self.lock();
        st.scheduled = false;
        if st.announced && !st.ended && st.node.bytes != st.sent_bytes {
            st.sent = Some(Instant::now());
            st.sent_bytes = st.node.bytes;
            self.emit(st.node.clone());
        }
    }

    fn emit(&self, node: ProcessNode) {
        if let Some(s) = self.shared.upgrade() {
            s.emit(node);
        }
    }

    /// Stop it and all it started; its node, `None` when it does not run.
    fn stop(self: &Arc<Self>, why: ProcessStop) -> Option<ProcessNode> {
        let mut st = self.lock();
        if !st.node.running() {
            return None;
        }
        let pid = st.node.pid.take();
        st.node.state = ProcessState::Stopped;
        st.node.why = Some(why);
        st.node.ended_ms = Some(now_ms());
        #[cfg(unix)]
        {
            if let Some(pid) = pid.and_then(|p| libc::pid_t::try_from(p).ok())
                && pid > 1
                && st.tree.as_ref().is_some_and(Tree::contained)
            {
                // SAFETY: a signal to the group of a command LOW started and has not reaped.
                unsafe {
                    libc::kill(-pid, libc::SIGTERM);
                }
            }
            match tokio::runtime::Handle::try_current() {
                Ok(rt) => {
                    let me = self.clone();
                    rt.spawn(async move {
                        let _ = tokio::time::timeout(TERM_GRACE, me.ended()).await;
                        if let Some(t) = me.lock().tree.as_mut() {
                            t.kill();
                        }
                    });
                }
                Err(_) => {
                    if let Some(t) = st.tree.as_mut() {
                        t.kill();
                    }
                }
            }
        }
        #[cfg(not(unix))]
        {
            let _ = pid;
            if let Some(t) = st.tree.as_mut() {
                t.kill();
            }
        }
        let node = st.node.clone();
        let announced = st.announced;
        st.sent_bytes = st.node.bytes;
        drop(st);
        if announced {
            self.emit(node.clone());
        }
        self.notify.notify_waiters();
        Some(node)
    }

    /// Its pipes closed and its shell was reaped.
    fn finish(self: &Arc<Self>, status: Option<std::process::ExitStatus>) {
        let mut st = self.lock();
        let lines = st.log.finish();
        st.lines(&lines);
        let tree = st.tree.take();
        let mut note = None;
        if st.node.running() {
            // It ended on its own: what it left running in the background stays.
            if let Some(t) = tree {
                t.release();
            }
            let code = status.and_then(|s| s.code());
            st.node.exit = code;
            st.node.state = match code {
                Some(0) => ProcessState::Exited,
                _ => ProcessState::Failed,
            };
            st.node.ended_ms = Some(now_ms());
            st.node.pid = None;
            note = end_note(&st.node);
        } else {
            // Stopped: the tree was killed before the shell was reaped.
            drop(tree);
            st.node.exit = status.and_then(|s| s.code());
        }
        st.ended = true;
        let announced = st.announced;
        let node = st.node.clone();
        drop(st);
        if announced {
            self.emit(node);
        }
        self.notify.notify_waiters();
        if let Some(shared) = self.shared.upgrade() {
            if announced && let Some(note) = note {
                shared
                    .inner
                    .lock()
                    .unwrap()
                    .untold
                    .push((self.id.clone(), note));
            }
            shared.save();
        }
    }
}

/// `log`, named in `procs.json`, with links resolved, when it is a background command's
/// log of this session: a plain file in the session's folder, reached through no link (a
/// folder of the session a command replaced with a link to one outside). The list is read
/// back outside the sandbox, so a log anywhere else (put there by a command, where the
/// sandbox cannot keep the list read-only) is not opened.
fn own_log(session_dir: &Path, log: &Path) -> Option<PathBuf> {
    use std::path::Component;
    let plain = log
        .components()
        .all(|c| !matches!(c, Component::ParentDir | Component::CurDir));
    if !plain || !log.starts_with(session_dir) {
        return None;
    }
    if !std::fs::symlink_metadata(log).is_ok_and(|m| m.file_type().is_file()) {
        return None;
    }
    let session = low_types::fs::canonicalize(session_dir).ok()?;
    let real = low_types::fs::canonicalize(log).ok()?;
    // The same path below the session's folder: no folder on the way was a link.
    let below = |p: &Path, base: &Path| p.strip_prefix(base).ok().map(Path::to_path_buf);
    (below(&real, &session)? == below(log, session_dir)?).then_some(real)
}

/// Unix: stop the group `pid` led, when it outlived a crash of LOW. The group is ours
/// when its leader started when the command did (within a few seconds), or when the
/// leader is gone and the group lives on (a group's id is not given to a new process
/// while the group exists).
#[cfg(unix)]
fn reap(pid: u32, started_ms: u64) {
    let Ok(group) = libc::pid_t::try_from(pid) else {
        return;
    };
    if group <= 1 {
        return;
    }
    // SAFETY: signal 0 only checks the group exists.
    let alive = unsafe { libc::kill(-group, 0) } == 0
        || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM);
    if !alive {
        return;
    }
    let ours = match leader_started(pid) {
        Some(secs) => secs.abs_diff(started_ms / 1000) <= 5,
        None => true,
    };
    if ours {
        tracing::debug!("stopping process group {pid}: it outlived LOW");
        crate::proc::kill_group(pid);
    }
}

/// When process `pid` started, in seconds since 1970; `None` when it does not run.
#[cfg(unix)]
fn leader_started(pid: u32) -> Option<u64> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System};
    let pid = Pid::from_u32(pid);
    let mut sys = System::new_with_specifics(RefreshKind::nothing()).ok()?;
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    sys.process(pid).map(|p| p.start_time())
}

/// What the model hears when a command ended on its own; `None` for one that runs or
/// was stopped.
fn end_note(node: &ProcessNode) -> Option<String> {
    match (node.state, node.exit) {
        (ProcessState::Exited | ProcessState::Failed, Some(c)) => Some(format!(
            "Background command {} ({}) ended with exit code {c}.",
            node.id, node.command
        )),
        (ProcessState::Failed, None) => Some(format!(
            "Background command {} ({}) was ended by a signal.",
            node.id, node.command
        )),
        _ => None,
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// `0:42`, `1:12`, `1:02:03`.
fn clock(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// `12:03` in the computer's time zone.
fn hour_minute(ms: u64) -> String {
    let unix = (ms / 1000) as i64;
    let local = unix + i64::from(crate::clock::utc_offset(unix));
    let day = local.rem_euclid(86_400);
    format!("{:02}:{:02}", day / 3600, day / 60 % 60)
}

/// `1,204`.
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        assert_eq!(clock(42_000), "0:42");
        assert_eq!(clock(72_500), "1:12");
        assert_eq!(clock(3_723_000), "1:02:03");
        assert_eq!(thousands(1204), "1,204");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_234_567), "1,234,567");
        assert_eq!(hour_minute(0).len(), 5);
        let mut node = ProcessNode {
            id: "b1".into(),
            started_ms: 1000,
            ended_ms: Some(8000),
            state: ProcessState::Failed,
            exit: Some(101),
            ..ProcessNode::default()
        };
        assert_eq!(state_words(&node, true), "b1 · exit code 101 · 0:07");
        node.state = ProcessState::Stopped;
        assert_eq!(state_words(&node, true), "b1 · stopped");
    }

    /// `procs.json` can be written by a command where the sandbox cannot hold it
    /// read-only: what it names is not trusted. A log outside the session's folder is not
    /// opened, and the list is never written through a link at its temporary name.
    #[test]
    fn a_rewritten_list_reaches_nothing_outside_the_session() {
        let d = std::env::temp_dir().join(format!("low-procs-own-{}", fastrand::u32(..)));
        let session = d.join("s");
        std::fs::create_dir_all(session.join("spill")).unwrap();
        let outside = d.join("secret.txt");
        std::fs::write(&outside, "SECRET").unwrap();
        std::fs::write(session.join("spill/b1.txt"), "out").unwrap();
        assert!(own_log(&session, &session.join("spill/b1.txt")).is_some());
        assert!(own_log(&session, &outside).is_none());
        assert!(own_log(&session, &session.join("spill/../../secret.txt")).is_none());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, session.join("spill/b2.txt")).unwrap();
            assert!(own_log(&session, &session.join("spill/b2.txt")).is_none());
        }
        let node = |id: &str, log: &Path| ProcessNode {
            id: id.into(),
            command: "x".into(),
            log: Some(log.display().to_string()),
            ..ProcessNode::default()
        };
        let saved = Saved {
            next: 2,
            running: vec![
                node("b1", &session.join("spill/b1.txt")),
                node("b2", &outside),
            ],
        };
        std::fs::write(
            session.join("procs.json"),
            serde_json::to_vec(&saved).unwrap(),
        )
        .unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, session.join("procs.json.tmp")).unwrap();
        let table = ProcTable::open(8, &session);
        let ids: Vec<String> = table.nodes().into_iter().map(|n| n.id).collect();
        assert_eq!(ids, ["b1"], "the log outside is not opened");
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "SECRET");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A folder of the session replaced with a link to one outside: a log named through it
    /// is not opened, though the last part of its path is a plain file.
    #[cfg(unix)]
    #[test]
    fn a_log_through_a_linked_folder_is_not_opened() {
        let d = std::env::temp_dir().join(format!("low-procs-link-{}", fastrand::u32(..)));
        let session = d.join("s");
        let away = d.join("away");
        std::fs::create_dir_all(&session).unwrap();
        std::fs::create_dir_all(&away).unwrap();
        std::fs::write(away.join("secret.txt"), "SECRET").unwrap();
        std::os::unix::fs::symlink(&away, session.join("spill")).unwrap();
        // A link inside the session to another folder of it is no way out, but not a log's
        // place either.
        std::fs::create_dir_all(session.join("real")).unwrap();
        std::fs::write(session.join("real/b3.txt"), "out").unwrap();
        std::os::unix::fs::symlink(session.join("real"), session.join("alias")).unwrap();
        let named = session.join("spill/secret.txt");
        assert!(std::fs::symlink_metadata(&named).unwrap().is_file());
        assert!(own_log(&session, &named).is_none());
        assert!(own_log(&session, &session.join("alias/b3.txt")).is_none());
        assert!(own_log(&session, &session.join("real/b3.txt")).is_some());
        let saved = Saved {
            next: 1,
            running: vec![ProcessNode {
                id: "b1".into(),
                command: "x".into(),
                log: Some(named.display().to_string()),
                ..ProcessNode::default()
            }],
        };
        std::fs::write(
            session.join("procs.json"),
            serde_json::to_vec(&saved).unwrap(),
        )
        .unwrap();
        let table = ProcTable::open(8, &session);
        assert!(table.nodes().is_empty(), "the linked log is not opened");
        assert!(table.tail("b1").is_none());
        let _ = std::fs::remove_dir_all(&d);
    }
}
