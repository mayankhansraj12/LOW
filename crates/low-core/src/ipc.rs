//! One running app per user: `low app`, `/app` in the terminal interface and a second
//! `low-app` reach the running one over a local socket.
//!
//! JSON lines over `<state>/app.sock` (`Paths::app_socket`, mode 0600; a stale socket is
//! removed), or the named pipe `\\.\pipe\low-app-<user>` on Windows. The client sends one
//! [`IpcMsg`] and reads one [`IpcReply`].
//!
//! Seam S2: LAUNCH builds the socket. Until then no app listens: [`send`] finds none and
//! [`listen`] is not supported.

use crate::config::Paths;
use low_types::{ExternalRequest, SessionId};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::PathBuf;

/// What a client asks the running app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum IpcMsg {
    /// Who is there: the app answers with its name and pid. `v` is the IPC version (1).
    Hello { v: u32 },
    /// Open a folder, a saved session, or both, and come to the front. `owned_server`: the
    /// local model id of a llama-server the sender started and hands over.
    Open {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<PathBuf>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<SessionId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owned_server: Option<String>,
    },
    /// Come to the front.
    Focus,
}

impl IpcMsg {
    /// What the app is asked to do, as the app's model and the Mac host take it
    /// (`AppEvent::External`, `host.external`); `None` for `Hello`.
    pub fn request(&self) -> Option<ExternalRequest> {
        match self {
            IpcMsg::Hello { .. } => None,
            IpcMsg::Open {
                project,
                session,
                owned_server,
            } => Some(ExternalRequest::Open {
                project: project.clone(),
                session: session.clone(),
                owned_server: owned_server.clone(),
            }),
            IpcMsg::Focus => Some(ExternalRequest::Focus),
        }
    }
}

/// The running app's answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcReply {
    pub ok: bool,
    /// Which app answered: `LOW.app` or `low-app`.
    pub app: String,
    pub pid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A listening socket; dropping it stops listening and removes the socket file.
#[derive(Debug)]
pub struct Listener {
    path: PathBuf,
}

impl Listener {
    /// Where it listens.
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }
}

/// Send one message to the running app and wait for its reply. Fails with
/// `NotConnected` when no app is running.
pub async fn send(paths: &Paths, _msg: &IpcMsg) -> io::Result<IpcReply> {
    Err(io::Error::new(
        io::ErrorKind::NotConnected,
        format!("no LOW app listens on {}", paths.app_socket().display()),
    ))
}

/// Listen for other processes' messages, answering each with `on`.
pub async fn listen(
    _paths: &Paths,
    _on: impl Fn(IpcMsg) -> IpcReply + Send + Sync + 'static,
) -> io::Result<Listener> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "this LOW cannot listen for other processes yet",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_json_lines_and_name_their_request() {
        let open = IpcMsg::Open {
            project: Some("/work/app".into()),
            session: Some(SessionId("20261127-0915-k3f9aq".into())),
            owned_server: Some("granite-4.2-3b".into()),
        };
        let line = serde_json::to_string(&open).unwrap();
        assert_eq!(
            line,
            r#"{"type":"open","project":"/work/app","session":"20261127-0915-k3f9aq","owned_server":"granite-4.2-3b"}"#
        );
        assert_eq!(serde_json::from_str::<IpcMsg>(&line).unwrap(), open);
        assert_eq!(
            serde_json::to_string(&IpcMsg::Hello { v: 1 }).unwrap(),
            r#"{"type":"hello","v":1}"#
        );
        assert_eq!(IpcMsg::Hello { v: 1 }.request(), None);
        assert_eq!(IpcMsg::Focus.request(), Some(ExternalRequest::Focus));
        let reply: IpcReply =
            serde_json::from_str(r#"{"ok":true,"app":"low-app","pid":42}"#).unwrap();
        assert!(reply.ok && reply.error.is_none());
    }
}
