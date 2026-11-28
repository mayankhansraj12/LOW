//! One app per user: `low-app` started a second time, `low app` and `/app` in a terminal
//! reach the app that runs (`low_core::ipc`).
//!
//! Before its window opens, the app offers what it was started with to an app already
//! running ([`forward`]) and exits when that one answers. While it runs it listens
//! ([`listen`]), and each request is [served](serve): a handed-over llama-server is adopted
//! (so the model is not loaded again), a named folder becomes a project, the request
//! reaches the model as `AppAction::External`, and the window comes to the front
//! ([`Raise`]).

use crate::bus::Bus;
use low_core::config::Paths;
use low_core::host::Host;
use low_core::ipc::{self, IpcMsg, IpcReply, Listener};
use low_types::{ExternalRequest, SessionId};
use low_view::app::{AppAction, Outcome};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// How this app names itself to other processes.
pub const APP: &str = "low-app";

/// What the app was started with: `low-app [FOLDER] [--resume ID] [--owned-server MODEL]`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Started {
    pub folder: Option<PathBuf>,
    pub resume: Option<SessionId>,
    pub owned_server: Option<String>,
}

impl Started {
    /// The same request as a message to a running app (`Focus` when nothing was given).
    pub fn message(&self) -> IpcMsg {
        IpcMsg::open(
            self.folder.clone(),
            self.resume.clone(),
            self.owned_server.clone(),
        )
    }
}

/// The window should come to the front: set by a request, taken by the next frame.
#[derive(Clone, Debug, Default)]
pub struct Raise(Arc<AtomicBool>);

impl Raise {
    pub fn request(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// Whether a request came since the last call.
    pub fn take(&self) -> bool {
        self.0.swap(false, Ordering::SeqCst)
    }
}

/// Hand what this app was started with to an app already running. `true`: one answered,
/// and this process should exit.
pub fn forward(rt: &tokio::runtime::Runtime, paths: &Paths, started: &Started) -> bool {
    match rt.block_on(ipc::send(paths, &started.message())) {
        Ok(reply) => {
            if let Some(e) = reply.error.filter(|_| !reply.ok) {
                eprintln!("low-app: the LOW app that runs (pid {}): {e}", reply.pid);
            }
            true
        }
        Err(_) => false,
    }
}

/// Serve one message from another process in this app.
pub fn serve(host: &Host, bus: &Bus, raise: &Raise, msg: IpcMsg) -> IpcReply {
    let Some(request) = msg.request() else {
        return IpcReply::ok(APP);
    };
    if let ExternalRequest::Open {
        project,
        owned_server,
        ..
    } = &request
    {
        if let Some(model) = owned_server {
            // The sender started it and leaves it running: this app stops it as its own.
            host.local_hub().adopt(model);
        }
        if let Some(folder) = project {
            // Known to the model by its path before the request arrives.
            match host.add_project(folder) {
                Ok(_) => bus.action(AppAction::Done(Outcome::Projects(host.projects()))),
                Err(e) => {
                    raise.request();
                    bus.waker().now();
                    return IpcReply::refused(
                        APP,
                        format!("cannot open {}: {e}", folder.display()),
                    );
                }
            }
        }
    }
    raise.request();
    bus.action(AppAction::External(request));
    IpcReply::ok(APP)
}

/// Listen for other processes while the app runs; dropping the listener stops it. `None`
/// when another app took the socket meanwhile, or the system has none.
pub fn listen(
    rt: &tokio::runtime::Handle,
    paths: &Paths,
    host: Host,
    bus: Bus,
    raise: Raise,
) -> Option<Listener> {
    let on = move |msg| serve(&host, &bus, &raise, msg);
    match rt.block_on(ipc::listen(paths, on)) {
        Ok(l) => Some(l),
        Err(e) => {
            eprintln!("low-app: other LOW programs cannot reach this app: {e}");
            None
        }
    }
}
