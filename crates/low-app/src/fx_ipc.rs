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
    /// A block of the resumed session a link names (`low://session/<id>#6.3`): the
    /// transcript scrolls to it and opens it. Only this process reads it: a link handed
    /// to an app that already runs opens the session at its end.
    pub at: Option<String>,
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

    /// The request as this app takes it at start-up, the handle included.
    pub fn request(&self) -> Option<ExternalRequest> {
        let mut request = self.message().request()?;
        if let ExternalRequest::Open { at, session, .. } = &mut request
            && session.is_some()
        {
            at.clone_from(&self.at);
        }
        Some(request)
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
    match msg.request() {
        Some(request) => serve_request(host, bus, raise, request),
        None => IpcReply::ok(APP),
    }
}

/// Serve a request as if another process had sent it (this app's own start-up link).
pub fn serve_request(host: &Host, bus: &Bus, raise: &Raise, request: ExternalRequest) -> IpcReply {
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
        // Known to the model by its path before the request arrives; a very broad folder
        // (the home folder) that is no project yet is added after its question instead.
        let ask_first = |folder: &std::path::Path| {
            host.broad(folder).is_some() && !host.projects().iter().any(|p| p.path == folder)
        };
        if let Some(folder) = project.as_deref().filter(|f| !ask_first(f)) {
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

/// The scheme of the links the installers register LOW for.
pub const SCHEME: &str = "low";

/// What a `low://` link asks for: always the window, and a project or a session when it
/// names one. Read as the app's own start-up arguments, so a running app is reached the
/// same way ([`forward`]).
///
/// - `low://open?project=<path>&session=<id>`: either or both (percent-encoded).
/// - `low://session/<id>`, `low://project/<path>`; a session link may end in a block's
///   handle, `#6.3` (`low_types::Handle`), which [`Started::at`] keeps.
/// - `low://` or anything else of the scheme: the window only.
///
/// `None`: not a `low:` link at all.
pub fn link(url: &str) -> Option<Started> {
    let (scheme, rest) = url.split_once(':')?;
    if !scheme.eq_ignore_ascii_case(SCHEME) {
        return None;
    }
    let rest = rest.trim_start_matches('/');
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (path, fragment) = path.split_once('#').unwrap_or((path, ""));
    let path = path.trim_end_matches('/');
    let mut out = Started::default();
    // `#6.3`: a handle as `low_types::Handle` reads it; anything else is left out.
    let fragment = fragment.trim_start_matches('#');
    out.at = fragment
        .parse::<low_types::Handle>()
        .ok()
        .map(|h| h.to_string());
    let mut project = None;
    let mut session = None;
    match path.split_once('/') {
        Some(("session", id)) => session = Some(decode(id)),
        Some(("project", p)) => project = Some(decode(p)),
        _ if path == "open" || path.is_empty() => {
            for pair in query.split('#').next().unwrap_or("").split('&') {
                match pair.split_once('=') {
                    Some(("project", v)) => project = Some(decode(v)),
                    Some(("session", v)) => session = Some(decode(v)),
                    _ => {}
                }
            }
        }
        _ => {}
    }
    if session.is_none() {
        out.at = None;
    }
    out.folder = project.filter(|p| !p.trim().is_empty()).map(PathBuf::from);
    // A session id is letters, digits, `-` and `_` (`20261127-0915-k3f9aq`).
    out.resume = session
        .filter(|s| {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        .map(SessionId);
    Some(out)
}

/// Percent-decoding (and `+` as a space in a query), leaving bad escapes as they are.
fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
        match b[i] {
            b'%' if i + 2 < b.len() => match (hex(b[i + 1]), hex(b[i + 2])) {
                (Some(h), Some(l)) => {
                    out.push(h * 16 + l);
                    i += 3;
                    continue;
                }
                _ => out.push(b'%'),
            },
            b'+' => out.push(b' '),
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn started(folder: Option<&str>, resume: Option<&str>) -> Option<Started> {
        Some(Started {
            folder: folder.map(PathBuf::from),
            resume: resume.map(|s| SessionId(s.into())),
            owned_server: None,
            at: None,
        })
    }

    #[test]
    fn a_session_link_keeps_the_handle_it_ends_in() {
        let s = link("low://session/20261127-0915-k3f9aq#6.3").unwrap();
        assert_eq!(s.resume, Some(SessionId("20261127-0915-k3f9aq".into())));
        assert_eq!(s.at.as_deref(), Some("#6.3"));
        match s.request() {
            Some(ExternalRequest::Open { at, .. }) => assert_eq!(at.as_deref(), Some("#6.3")),
            other => panic!("{other:?}"),
        }
        // Not a handle, or no session to put it in: left out.
        assert_eq!(link("low://session/abc#nope").unwrap().at, None);
        assert_eq!(link("low://project/%2Fwork#6.3").unwrap().at, None);
        assert_eq!(link("low://session/abc").unwrap().at, None);
    }

    #[test]
    fn low_links_name_a_session_a_project_or_only_the_window() {
        assert_eq!(
            link("low://session/20261127-0915-k3f9aq"),
            started(None, Some("20261127-0915-k3f9aq"))
        );
        assert_eq!(
            link("low://open?project=%2FUsers%2Fdemo%2Fcode%2Fapi%20server&session=abc-1"),
            started(Some("/Users/demo/code/api server"), Some("abc-1"))
        );
        assert_eq!(
            link("low://project/%2Fwork%2Fnotes-site"),
            started(Some("/work/notes-site"), None)
        );
        assert_eq!(link("LOW://open/"), started(None, None));
        // Unknown, odd or unsafe parts are left out: the window only.
        for url in [
            "low://",
            "low:",
            "low://settings/providers",
            "low://open?theme=dark",
            "low://session/..%2F..%2Fetc",
            "low://open?session=",
            "low://open?project=%zz",
        ] {
            let s = link(url).unwrap_or_else(|| panic!("{url}"));
            assert_eq!(s.resume, None, "{url}");
            if url.ends_with("%zz") {
                assert_eq!(s.folder, Some(PathBuf::from("%zz")));
            } else {
                assert_eq!(s.folder, None, "{url}");
            }
        }
        // Not a link: a folder, as before.
        assert_eq!(link("/Users/demo/code"), None);
        assert_eq!(link("C:\\work"), None);
        assert_eq!(link("lowfolder"), None);
    }
}
