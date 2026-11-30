//! `attach.*`: attached files (plan-attachments 8), through the host's store
//! (`Host::files()`).
//!
//! - `attach.stage` copies each file into the store and reads it, all at once (the reader
//!   child runs at most two at a time), and answers when all are done: each with its
//!   `StagedFile` or the sentence of why not. Meanwhile `attach.progress` says how far a
//!   file has got, at most four times a second, and never for one done within 300 ms. The
//!   app's own temporary copy (`temp`) is removed either way.
//! - `attach.plan` says how each file would go to a session's model (or a model before a
//!   session is open) and what the tray costs: the readers' plan, with the host's words.
//! - `attach.again`, `attach.preview`, `attach.text`, `attach.page`, `attach.remove`,
//!   `attach.usage` and `attach.sweep` read or change the store. A removal marks the file's
//!   cards `removed` in every attached session.

use crate::dispatch::{Ctx, Reply};
use crate::wire::{
    AttachPlanParams, AttachPlanned, AttachProgress, AttachSwept, AttachTextPart, AttachUsage,
    ErrorKind, Notification, PageParams, PathResult, PreviewParams, Request, RpcError, StageFile,
    StageOutcome, StageParams, Staged, TextParams,
};
use low_core::attach::{FormKey, StageOpts, Store};
use low_types::{
    Billing, BlobId, FileBlock, FileKind, FilePart, FilePlan, InputLimits, Level, Room, SentAs,
    Snapshot, StageProgress, StagedFile,
};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// No progress for a file read within this long.
const PROGRESS_AFTER: Duration = Duration::from_millis(300);
/// At most one progress note a file this often.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);
/// `attach.text` gives at most this much text.
const TEXT_MAX: usize = 64 * 1024;
/// The room a model has before a session is open, when LOW does not know its window.
const UNKNOWN_WINDOW: u32 = 128_000;

pub(crate) async fn handle(ctx: &Arc<Ctx>, req: &Request) -> Option<Reply> {
    use Request as R;
    let files = ctx.host.files();
    Some(match req {
        R::AttachStage(p) => stage(ctx, &files, p).await,
        R::AttachAgain(p) => again(&files, &p.blob),
        R::AttachPlan(p) => plan(ctx, &files, p).await,
        R::AttachPreview(p) => preview(&files, p),
        R::AttachText(p) => text(&files, p).await,
        R::AttachPage(p) => page(&files, p).await,
        R::AttachRemove(p) => remove(ctx, &files, &p.blob),
        R::AttachUsage(_) => {
            let host = ctx.host.clone();
            match tokio::task::spawn_blocking(move || host.files_usage()).await {
                Ok(u) => Reply::ok(&AttachUsage {
                    files: u.files,
                    bytes: u.bytes,
                    unused_files: u.unused_files,
                    unused_bytes: u.unused_bytes,
                }),
                Err(e) => Reply::error(ErrorKind::Io, e.to_string()),
            }
        }
        R::AttachSweep(_) => {
            let host = ctx.host.clone();
            match tokio::task::spawn_blocking(move || host.sweep_files()).await {
                Ok(s) => Reply::ok(&AttachSwept {
                    removed: s.removed,
                    bytes: s.bytes,
                }),
                Err(e) => Reply::error(ErrorKind::Io, e.to_string()),
            }
        }
        _ => return None,
    })
}

// ---------------------------------------------------------------------------------------
// Staging
// ---------------------------------------------------------------------------------------

/// When to pass a file's progress on: not in its first 300 ms, then at most every 250 ms.
struct Throttle {
    start: Instant,
    last: Option<Instant>,
}

impl Throttle {
    fn new() -> Self {
        Self {
            start: Instant::now(),
            last: None,
        }
    }

    fn pass(&mut self, now: Instant) -> bool {
        if now.duration_since(self.start) < PROGRESS_AFTER
            || self
                .last
                .is_some_and(|t| now.duration_since(t) < PROGRESS_EVERY)
        {
            return false;
        }
        self.last = Some(now);
        true
    }
}

async fn stage(ctx: &Arc<Ctx>, store: &Arc<Store>, p: &StageParams) -> Reply {
    // Progress goes out in order, before the reply.
    let (tx, mut rx) = mpsc::unbounded_channel::<AttachProgress>();
    let out = ctx.clone();
    let forward = tokio::spawn(async move {
        while let Some(p) = rx.recv().await {
            out.notify(Notification::AttachProgress(p)).await;
        }
    });
    let jobs = p.files.iter().map(|f| stage_one(store, f, tx.clone()));
    let files = futures_util::future::join_all(jobs).await;
    drop(tx);
    let _ = forward.await;
    Reply::ok(&Staged { files })
}

async fn stage_one(
    store: &Store,
    f: &StageFile,
    tx: mpsc::UnboundedSender<AttachProgress>,
) -> StageOutcome {
    let token = f.token;
    let throttle = Mutex::new(Throttle::new());
    let on = move |p: StageProgress| {
        if throttle.lock().unwrap().pass(Instant::now()) {
            let _ = tx.send(AttachProgress {
                token,
                phase: p.phase,
                done: p.done,
                total: p.total,
            });
        }
    };
    let opts = StageOpts {
        name: f.name.clone(),
        temp: f.temp,
        source: Some(if f.temp { "paste" } else { "app" }.into()),
    };
    let staged = store.stage(&f.path, opts, &on).await;
    // The app's own copy is not kept when the file is refused either.
    if f.temp && staged.is_err() {
        let _ = std::fs::remove_file(&f.path);
    }
    match staged {
        Ok(file) => StageOutcome {
            token,
            file: Some(file),
            refused: None,
        },
        Err(why) => StageOutcome {
            token,
            file: None,
            refused: Some(why),
        },
    }
}

/// A stored file as staging gave it, from its sidecar.
fn staged_file(store: &Store, blob: &BlobId) -> Option<StagedFile> {
    let m = store.meta(blob)?;
    Some(StagedFile {
        blob: blob.clone(),
        name: m.name,
        media_type: m.media_type,
        kind: m.kind,
        bytes: m.bytes,
        facts: m.facts,
        thumb: store.thumb_path(blob).map(|p| p.display().to_string()),
    })
}

fn gone(store: &Store, blob: &BlobId) -> Reply {
    let name = store.meta(blob).map(|m| m.name);
    Reply::err(RpcError::bad_params(low_view::attach::not_here(
        name.as_deref(),
    )))
}

fn again(store: &Store, blob: &BlobId) -> Reply {
    match staged_file(store, blob) {
        Some(f) => {
            store.touch(blob);
            Reply::ok(&f)
        }
        None => gone(store, blob),
    }
}

// ---------------------------------------------------------------------------------------
// Plans
// ---------------------------------------------------------------------------------------

/// What a session's model takes and the room it has, from its snapshot.
fn session_room(snap: &Snapshot) -> (InputLimits, Room) {
    let limits = snap.inputs.clone().unwrap_or_else(InputLimits::text_only);
    let m = &snap.meter;
    let free = if m.free > 0 || m.window == 0 {
        m.free
    } else {
        m.window.saturating_sub(m.used + m.reserved_output)
    };
    let room = Room {
        model: snap.model.model.clone(),
        free_tokens: free,
        bytes_per_token: 4.0,
        read_tps: (snap.billing == Some(Billing::Local) && m.read_tps > 0.0).then_some(m.read_tps),
        input_usd_per_mtok: (snap.billing == Some(Billing::Metered))
            .then(|| snap.price.as_ref().map(|r| r.input))
            .flatten(),
        files_bytes: m.files_bytes,
        files_room: limits.files_room,
    };
    (limits, room)
}

/// What `model` takes and the room a new session of it would have.
fn model_room(ctx: &Ctx, model: &str) -> (InputLimits, Room) {
    let (limits, window) = ctx.host.model_inputs(model);
    let name = model.split_once('/').map_or(model, |(_, m)| m).to_string();
    let room = Room {
        model: name,
        free_tokens: window.unwrap_or(UNKNOWN_WINDOW),
        bytes_per_token: 4.0,
        read_tps: None,
        input_usd_per_mtok: None,
        files_bytes: 0,
        files_room: limits.files_room,
    };
    (limits, room)
}

/// The plan of a file the store no longer has.
fn missing_plan(name: &str) -> FilePlan {
    FilePlan {
        sent: SentAs::None,
        tokens: 0,
        bytes: 0,
        secs: None,
        width: None,
        height: None,
        part: None,
        facts: low_view::attach::gone(low_types::FileState::Missing).into(),
        level: Level::Error,
        note: Some(low_view::attach::not_here(Some(name))),
        short: Some(low_view::attach::gone(low_types::FileState::Missing).to_lowercase()),
        offers: vec![low_types::Offer {
            id: low_types::OfferId::Remove,
            label: low_view::attach::offer::REMOVE.into(),
            send: None,
        }],
    }
}

async fn plan(ctx: &Arc<Ctx>, store: &Store, p: &AttachPlanParams) -> Reply {
    let (limits, room) = match (&p.id, &p.model) {
        (Some(id), _) => {
            let engine = match ctx.engine(id) {
                Ok(e) => e,
                Err(reply) => return reply,
            };
            let Some((snap, _events)) = engine.attach().await else {
                return crate::dispatch::unknown_session(id);
            };
            session_room(&snap)
        }
        (None, Some(model)) => model_room(ctx, model),
        (None, None) => {
            return Reply::err(RpcError::bad_params(
                "attach.plan takes the session (`id`) or a model (`model`)",
            ));
        }
    };
    let readers = store.readers();
    let mut plans = Vec::with_capacity(p.files.len());
    for (i, send) in p.files.iter().enumerate() {
        let Some(meta) = store.meta(&send.blob) else {
            plans.push(missing_plan(send.name.as_deref().unwrap_or("This file")));
            continue;
        };
        let block = FileBlock {
            blob: send.blob.clone(),
            name: low_view::attach::clean_name(send.name.as_deref().unwrap_or(&meta.name)),
            media_type: meta.media_type,
            kind: meta.kind,
            bytes: meta.bytes,
            facts: meta.facts,
            n: i as u32 + 1,
            form: send.form,
            part: send.part,
            edge: send.edge,
        };
        plans.push(readers.plan(&block, &limits, &room));
    }
    let total = readers.total(&plans, &room);
    Reply::ok(&AttachPlanned { plans, total })
}

// ---------------------------------------------------------------------------------------
// Reading the store
// ---------------------------------------------------------------------------------------

fn preview(store: &Store, p: &PreviewParams) -> Reply {
    if !store.has(&p.blob) {
        return gone(store, &p.blob);
    }
    match store.preview_link(&p.blob, &p.name) {
        Ok(path) => Reply::ok(&PathResult { path }),
        Err(e) => Reply::error(ErrorKind::Io, e.to_string()),
    }
}

/// At most [`TEXT_MAX`] bytes of `text`, cut at a line's end where there is one.
fn cut(text: &str) -> &str {
    if text.len() <= TEXT_MAX {
        return text;
    }
    let mut end = TEXT_MAX;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    match text[..end].rfind('\n') {
        Some(nl) if nl > 0 => &text[..nl],
        _ => &text[..end],
    }
}

async fn text(store: &Store, p: &TextParams) -> Reply {
    let Some(meta) = store.meta(&p.blob) else {
        return gone(store, &p.blob);
    };
    if meta.kind == FileKind::Image {
        return Reply::err(RpcError::bad_params(format!(
            "{} is an image; it has no text.",
            meta.name
        )));
    }
    // A form made once (a PDF's text is made when it is staged).
    if meta.kind != FileKind::Text
        && store.form_path(&p.blob, &FormKey::Text).is_none()
        && store.form(&p.blob, &FormKey::Text).await.is_err()
    {
        return Reply::err(RpcError::bad_params(format!(
            "{} has no text LOW can read.",
            meta.name
        )));
    }
    let part = (p.pages.is_some() || p.lines.is_some()).then_some(FilePart {
        pages: p.pages,
        lines: if p.pages.is_some() { None } else { p.lines },
    });
    match store.text(&p.blob, part.as_ref()) {
        Ok(t) => {
            let kept = cut(&t.text);
            // Lines cut off at the end are not given: `to` says where it stops.
            let to = if kept.len() < t.text.len() && p.pages.is_none() {
                t.from.max(1) + kept.lines().count().max(1) as u32 - 1
            } else {
                t.to
            };
            Reply::ok(&AttachTextPart {
                text: kept.to_string(),
                from: t.from,
                to,
                of: t.of,
            })
        }
        Err(_) => gone(store, &p.blob),
    }
}

async fn page(store: &Store, p: &PageParams) -> Reply {
    if !low_core::attach::RENDERER {
        return Reply::err(RpcError::unsupported("attach.page"));
    }
    let Some(meta) = store.meta(&p.blob) else {
        return gone(store, &p.blob);
    };
    let pages = meta.facts.pages.unwrap_or(0);
    if meta.kind != FileKind::Pdf || p.page == 0 || p.page > pages {
        return Reply::err(RpcError::bad_params(format!(
            "{} has no page {}",
            meta.name, p.page
        )));
    }
    let edge = p.edge.clamp(64, low_types::IMAGE_MAX_SIDE);
    let key = FormKey::Page { page: p.page, edge };
    if store.form(&p.blob, &key).await.is_err() {
        return Reply::err(RpcError::bad_params(format!(
            "{}: page {} could not be drawn.",
            meta.name, p.page
        )));
    }
    match store.form_path(&p.blob, &key) {
        Some(path) => Reply::ok(&PathResult { path }),
        None => gone(store, &p.blob),
    }
}

fn remove(ctx: &Ctx, store: &Store, blob: &BlobId) -> Reply {
    if let Err(e) = store.remove(blob) {
        return Reply::error(ErrorKind::Io, e.to_string());
    }
    // Its cards say so in every attached session; the model reads `(removed)` from the
    // next request.
    ctx.views.files_changed(blob);
    Reply::empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_waits_300_ms_then_comes_at_most_four_times_a_second() {
        let mut t = Throttle::new();
        let s = t.start;
        assert!(!t.pass(s + Duration::from_millis(100)));
        assert!(!t.pass(s + Duration::from_millis(299)));
        assert!(t.pass(s + Duration::from_millis(300)));
        assert!(!t.pass(s + Duration::from_millis(500)));
        assert!(t.pass(s + Duration::from_millis(560)));
        let passed = (0..100)
            .filter(|i| t.pass(s + Duration::from_millis(600 + i * 10)))
            .count();
        assert_eq!(passed, 4, "a second of notes, four of them");
    }

    #[test]
    fn text_is_cut_at_64_kb_on_a_line_end() {
        let line = "x".repeat(99) + "\n";
        let long = line.repeat(1_000);
        let kept = cut(&long);
        assert!(kept.len() <= TEXT_MAX);
        assert!(kept.ends_with('x'));
        assert_eq!(kept.lines().count(), TEXT_MAX / 100);
        assert_eq!(cut("short"), "short");
    }
}
