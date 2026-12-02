//! One running app per user: `low app`, `/app` in the terminal interface and a second
//! `low-app` reach the running one over a local socket.
//!
//! JSON lines over `<state>/app.sock` (`Paths::app_socket`, mode 0600; a stale socket is
//! removed), or the named pipe `\\.\pipe\low-app-<user>` on Windows (with a mark of the
//! state folder when it is not the usual one, as under `LOW_HOME`). The client sends one
//! [`IpcMsg`] and reads one [`IpcReply`]; a connection may carry several in turn.

use crate::config::Paths;
use low_types::{ExternalRequest, SessionId};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

/// The IPC version in [`IpcMsg::Hello`].
pub const VERSION: u32 = 1;

/// How long [`send`] waits for the app's answer.
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);
/// How much one connection may send: a few messages, never a file.
const CONNECTION_LIMIT: u64 = 1024 * 1024;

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
                at: None,
                project: project.clone(),
                session: session.clone(),
                owned_server: owned_server.clone(),
            }),
            IpcMsg::Focus => Some(ExternalRequest::Focus),
        }
    }

    /// `Open` with what is given, or `Focus` when nothing is.
    pub fn open(
        project: Option<PathBuf>,
        session: Option<SessionId>,
        owned_server: Option<String>,
    ) -> IpcMsg {
        if project.is_none() && session.is_none() && owned_server.is_none() {
            IpcMsg::Focus
        } else {
            IpcMsg::Open {
                project,
                session,
                owned_server,
            }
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

impl IpcReply {
    /// A plain yes from `app` (this process).
    pub fn ok(app: &str) -> IpcReply {
        IpcReply {
            ok: true,
            app: app.to_string(),
            pid: std::process::id(),
            error: None,
        }
    }

    /// A no from `app` (this process), saying why.
    pub fn refused(app: &str, error: impl Into<String>) -> IpcReply {
        IpcReply {
            ok: false,
            app: app.to_string(),
            pid: std::process::id(),
            error: Some(error.into()),
        }
    }
}

type Handler = Arc<dyn Fn(IpcMsg) -> IpcReply + Send + Sync>;

/// A listening socket; dropping it stops listening and removes the socket file.
#[derive(Debug)]
pub struct Listener {
    path: PathBuf,
    task: tokio::task::JoinHandle<()>,
    /// The socket file's device and inode, so only our own file is removed.
    #[cfg(unix)]
    file: (u64, u64),
}

impl Listener {
    /// Where it listens.
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.task.abort();
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if let Ok(m) = std::fs::symlink_metadata(&self.path)
                && (m.dev(), m.ino()) == self.file
            {
                let _ = std::fs::remove_file(&self.path);
            }
        }
    }
}

/// Send one message to the running app and wait for its reply. Fails with
/// `NotConnected` when no app is running, and `TimedOut` when it does not answer.
pub async fn send(paths: &Paths, msg: &IpcMsg) -> io::Result<IpcReply> {
    let stream = sys::connect(paths).await?;
    match tokio::time::timeout(REPLY_TIMEOUT, exchange(stream, msg)).await {
        Ok(r) => r,
        Err(_) => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "the LOW app did not answer",
        )),
    }
}

/// Listen for other processes' messages, answering each with `on`. Fails with
/// `AddrInUse` when another app listens already. Must be called inside a tokio runtime.
pub async fn listen(
    paths: &Paths,
    on: impl Fn(IpcMsg) -> IpcReply + Send + Sync + 'static,
) -> io::Result<Listener> {
    sys::listen(paths, Arc::new(on)).await
}

async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    msg: &IpcMsg,
) -> io::Result<IpcReply> {
    let (r, mut w) = tokio::io::split(stream);
    let mut line = serde_json::to_string(msg).map_err(io::Error::other)?;
    line.push('\n');
    w.write_all(line.as_bytes()).await?;
    w.flush().await?;
    let mut reply = String::new();
    BufReader::new(r.take(CONNECTION_LIMIT))
        .read_line(&mut reply)
        .await?;
    if reply.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "the LOW app closed the connection without answering",
        ));
    }
    serde_json::from_str(&reply).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Answer each line of one connection until the client closes it.
async fn serve_connection<S: AsyncRead + AsyncWrite + Unpin>(stream: S, on: Handler) {
    let (r, mut w) = tokio::io::split(stream);
    let mut lines = BufReader::new(r.take(CONNECTION_LIMIT)).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<IpcMsg>(&line) {
            Ok(msg) => on(msg),
            Err(e) => IpcReply::refused("", format!("not a LOW app message: {e}")),
        };
        let Ok(mut out) = serde_json::to_string(&reply) else {
            return;
        };
        out.push('\n');
        if w.write_all(out.as_bytes()).await.is_err() || w.flush().await.is_err() {
            return;
        }
    }
}

#[cfg(unix)]
mod sys {
    use super::*;
    use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
    use tokio::net::{UnixListener, UnixStream};

    pub async fn connect(paths: &Paths) -> io::Result<UnixStream> {
        let path = paths.app_socket();
        UnixStream::connect(&path)
            .await
            .map_err(|e| match e.kind() {
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => io::Error::new(
                    io::ErrorKind::NotConnected,
                    format!("no LOW app listens on {}", path.display()),
                ),
                _ => e,
            })
    }

    pub async fn listen(paths: &Paths, on: Handler) -> io::Result<Listener> {
        let path = paths.app_socket();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        if let Ok(m) = std::fs::symlink_metadata(&path) {
            if UnixStream::connect(&path).await.is_ok() {
                return Err(io::Error::new(
                    io::ErrorKind::AddrInUse,
                    format!("another LOW app listens on {}", path.display()),
                ));
            }
            if !m.file_type().is_socket() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("{} is in the way and is not a socket", path.display()),
                ));
            }
            // Left by an app that did not close normally.
            std::fs::remove_file(&path)?;
        }
        let listener = UnixListener::bind(&path)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        let m = std::fs::symlink_metadata(&path)?;
        let task = tokio::spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((stream, _)) => {
                        tokio::spawn(serve_connection(stream, on.clone()));
                    }
                    Err(e) => {
                        tracing::warn!("app socket: {e}");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
            }
        });
        Ok(Listener {
            path,
            task,
            file: (m.dev(), m.ino()),
        })
    }
}

#[cfg(windows)]
mod sys {
    use super::*;
    use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient, ServerOptions};

    /// Windows' ERROR_PIPE_BUSY: every instance is taken; wait for the next.
    const PIPE_BUSY: i32 = 231;

    /// `\\.\pipe\low-app-<user>` for the user's own state folder; any other state folder
    /// (`LOW_HOME`, every test's) adds a mark of it, as a Unix socket lives in its state
    /// folder: a test never reaches the user's app, nor another test's listener.
    pub fn pipe_name(paths: &Paths) -> String {
        let user: String = std::env::var("USERNAME")
            .unwrap_or_else(|_| "user".into())
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let mut name = format!(r"\\.\pipe\low-app-{user}");
        let usual = Paths::from_env(
            |k| match k {
                "LOW_HOME" => None,
                _ => std::env::var_os(k).map(PathBuf::from),
            },
            std::env::home_dir(),
        );
        if paths.state != usual.state {
            use sha2::Digest;
            let digest = sha2::Sha256::digest(paths.state.to_string_lossy().as_bytes());
            let mark: String = digest[..4].iter().map(|b| format!("{b:02x}")).collect();
            name.push('-');
            name.push_str(&mark);
        }
        name
    }

    pub async fn connect(paths: &Paths) -> io::Result<NamedPipeClient> {
        let name = pipe_name(paths);
        let start = std::time::Instant::now();
        loop {
            match ClientOptions::new().open(&name) {
                Ok(c) => return Ok(c),
                Err(e)
                    if e.raw_os_error() == Some(PIPE_BUSY) && start.elapsed() < REPLY_TIMEOUT =>
                {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    return Err(io::Error::new(
                        io::ErrorKind::NotConnected,
                        format!("no LOW app listens on {name}"),
                    ));
                }
                Err(e) => return Err(e),
            }
        }
    }

    pub async fn listen(paths: &Paths, on: Handler) -> io::Result<Listener> {
        let name = pipe_name(paths);
        let first = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&name)
            .map_err(|e| {
                if e.kind() == io::ErrorKind::PermissionDenied {
                    io::Error::new(
                        io::ErrorKind::AddrInUse,
                        format!("another LOW app listens on {name}"),
                    )
                } else {
                    e
                }
            })?;
        let pipe = name.clone();
        let task = tokio::spawn(async move {
            let mut server = first;
            loop {
                if let Err(e) = server.connect().await {
                    tracing::warn!("app pipe: {e}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
                let next = match ServerOptions::new().create(&pipe) {
                    Ok(n) => n,
                    Err(e) => {
                        tracing::warn!("app pipe: {e}");
                        return;
                    }
                };
                let conn = std::mem::replace(&mut server, next);
                tokio::spawn(serve_connection(conn, on.clone()));
            }
        });
        Ok(Listener {
            path: PathBuf::from(name),
            task,
        })
    }
}

#[cfg(not(any(unix, windows)))]
mod sys {
    use super::*;

    pub async fn connect(_paths: &Paths) -> io::Result<tokio::io::DuplexStream> {
        Err(io::Error::new(
            io::ErrorKind::NotConnected,
            "no LOW app can be reached on this system",
        ))
    }

    pub async fn listen(_paths: &Paths, _on: Handler) -> io::Result<Listener> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "this system has no local sockets for LOW",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn temp_paths(tag: &str) -> (PathBuf, Paths) {
        // Short: a Unix socket path has a length limit.
        let home = std::env::temp_dir().join(format!("low-ipc-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        (home, paths)
    }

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
        assert_eq!(IpcMsg::open(None, None, None), IpcMsg::Focus);
    }

    #[tokio::test]
    async fn a_message_goes_to_the_listener_and_its_reply_comes_back() {
        let (home, paths) = temp_paths("rt");
        let err = send(&paths, &IpcMsg::Focus).await.unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotConnected);

        let heard = Arc::new(Mutex::new(Vec::new()));
        let h = heard.clone();
        let listener = listen(&paths, move |m| {
            h.lock().unwrap().push(m.clone());
            match m {
                IpcMsg::Hello { .. } => IpcReply::ok("low-app"),
                IpcMsg::Focus => IpcReply::refused("low-app", "no window"),
                IpcMsg::Open { .. } => IpcReply::ok("low-app"),
            }
        })
        .await
        .unwrap();

        let reply = send(&paths, &IpcMsg::Hello { v: VERSION }).await.unwrap();
        assert!(reply.ok);
        assert_eq!(reply.app, "low-app");
        assert_eq!(reply.pid, std::process::id());
        let open = IpcMsg::Open {
            project: Some(home.clone()),
            session: Some(SessionId("s1".into())),
            owned_server: Some("tiny".into()),
        };
        assert!(send(&paths, &open).await.unwrap().ok);
        let no = send(&paths, &IpcMsg::Focus).await.unwrap();
        assert_eq!((no.ok, no.error.as_deref()), (false, Some("no window")));
        assert_eq!(
            *heard.lock().unwrap(),
            [IpcMsg::Hello { v: 1 }, open, IpcMsg::Focus]
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(paths.app_socket())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // Dropping the listener aborts its accept loop, and the loop's waiting pipe instance
        // (Windows) closes only when the runtime next drops the task: a client opening the
        // pipe in between finds it ended (`BrokenPipe`). An app that stops is gone for good,
        // so wait for the loop to end, as the socket file (Unix) goes at once.
        let mut listener = listener;
        listener.task.abort();
        let _ = (&mut listener.task).await;
        drop(listener);
        #[cfg(unix)]
        assert!(!paths.app_socket().exists(), "the socket is removed");
        let err = send(&paths, &IpcMsg::Focus).await.unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotConnected);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn a_second_listener_is_refused_while_the_first_runs() {
        let (home, paths) = temp_paths("two");
        let first = listen(&paths, |_| IpcReply::ok("first")).await.unwrap();
        let err = listen(&paths, |_| IpcReply::ok("second"))
            .await
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AddrInUse);
        // The first one still answers.
        assert_eq!(send(&paths, &IpcMsg::Focus).await.unwrap().app, "first");
        drop(first);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn two_state_folders_have_two_apps() {
        let (home, paths) = temp_paths("one");
        let (home2, paths2) = temp_paths("other");
        let _first = listen(&paths, |_| IpcReply::ok("first")).await.unwrap();
        assert_eq!(
            send(&paths2, &IpcMsg::Focus).await.unwrap_err().kind(),
            io::ErrorKind::NotConnected,
            "another state folder's app is never reached"
        );
        let _second = listen(&paths2, |_| IpcReply::ok("second")).await.unwrap();
        assert_eq!(send(&paths, &IpcMsg::Focus).await.unwrap().app, "first");
        assert_eq!(send(&paths2, &IpcMsg::Focus).await.unwrap().app, "second");
        #[cfg(windows)]
        {
            let (a, b) = (sys::pipe_name(&paths), sys::pipe_name(&paths2));
            assert_ne!(a, b);
            assert!(a.starts_with(r"\\.\pipe\low-app-"), "{a}");
        }
        let _ = std::fs::remove_dir_all(&home);
        let _ = std::fs::remove_dir_all(&home2);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_stale_socket_is_removed() {
        let (home, paths) = temp_paths("stale");
        std::fs::create_dir_all(&paths.state).unwrap();
        // A socket nobody listens on any more, as a crashed app leaves it.
        drop(std::os::unix::net::UnixListener::bind(paths.app_socket()).unwrap());
        assert!(paths.app_socket().exists());
        assert_eq!(
            send(&paths, &IpcMsg::Focus).await.unwrap_err().kind(),
            io::ErrorKind::NotConnected
        );
        let _l = listen(&paths, |_| IpcReply::ok("low-app")).await.unwrap();
        assert!(send(&paths, &IpcMsg::Focus).await.unwrap().ok);

        // Anything else in the way is left alone.
        let (home2, paths2) = temp_paths("stale2");
        std::fs::create_dir_all(&paths2.state).unwrap();
        std::fs::write(paths2.app_socket(), "not a socket").unwrap();
        let err = listen(&paths2, |_| IpcReply::ok("low-app"))
            .await
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        let _ = std::fs::remove_dir_all(&home);
        let _ = std::fs::remove_dir_all(&home2);
    }

    #[tokio::test]
    async fn a_line_that_is_not_a_message_is_refused() {
        let (home, paths) = temp_paths("bad");
        let _l = listen(&paths, |_| IpcReply::ok("low-app")).await.unwrap();
        let stream = sys::connect(&paths).await.unwrap();
        let (r, mut w) = tokio::io::split(stream);
        w.write_all(b"{\"type\":\"launch\"}\n{\"type\":\"focus\"}\n")
            .await
            .unwrap();
        let mut lines = BufReader::new(r).lines();
        let bad: IpcReply =
            serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert!(!bad.ok && bad.error.unwrap().contains("not a LOW app message"));
        let good: IpcReply =
            serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert!(good.ok);
        let _ = std::fs::remove_dir_all(&home);
    }
}
