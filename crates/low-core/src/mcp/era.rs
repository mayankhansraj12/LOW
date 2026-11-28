//! Which era a server speaks, found over any [`Transport`] (wave 5 plan 1.2): modern
//! (`2026-07-28`, `_meta` on every request, `server/discover`) or legacy (an
//! `initialize` handshake). Then a [`Session`] sends requests the way that era wants.
//!
//! - A `DiscoverResult` (or `-32022` listing a version LOW speaks) means modern. A legacy
//!   version listed instead goes to `initialize`.
//! - `-32021`, `-32020` and other modern errors are surfaced; they never fall back.
//! - Any other error, or no answer within the probe time (stdio), falls back to
//!   `initialize`. A `DiscoverResult` arriving late, while `initialize` is still out,
//!   still makes it modern (`notifications/initialized` has not been sent then), and an
//!   `initialize` rejected after a probe timeout probes once more (a slow modern server).
//! - Over HTTP, `400`, `404` or `405` to both, with no JSON-RPC body, is the old HTTP+SSE
//!   transport, which LOW does not speak.

use super::jsonrpc::{self, MODERN, RpcError, UNSUPPORTED_VERSION};
use async_trait::async_trait;
use low_types::McpPeer;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Era {
    Modern,
    Legacy,
}

/// How one request is sent.
#[derive(Clone, Debug, Default)]
pub struct CallOpts {
    /// How long to wait for the answer.
    pub timeout: Duration,
    pub cancel: Option<CancellationToken>,
    /// Extra HTTP headers (`Mcp-Param-*`); stdio ignores them.
    pub headers: Vec<(String, String)>,
    /// Tell the server when the request is given up (timeout or cancel). `initialize`
    /// is never cancelled.
    pub cancellable: bool,
}

impl CallOpts {
    pub fn within(timeout: Duration) -> CallOpts {
        CallOpts {
            timeout,
            cancellable: true,
            ..Default::default()
        }
    }
}

/// Why a request got no result.
#[derive(Clone, Debug, PartialEq)]
pub enum CallError {
    /// The server answered with a JSON-RPC error.
    Rpc(RpcError),
    Timeout,
    Cancelled,
    /// The process exited, or the connection failed.
    Closed(String),
    /// An HTTP status with no JSON-RPC error in the body.
    Http(u16),
    /// `401` or `403`; `oauth` when `WWW-Authenticate` names `resource_metadata`.
    Auth {
        status: u16,
        oauth: bool,
    },
    /// A legacy HTTP session the server ended (`404` to a request with its id).
    SessionGone,
    /// An answer LOW cannot read, or one over 8 MiB.
    Invalid(String),
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CallError::Rpc(e) => write!(f, "{e}"),
            CallError::Timeout => write!(f, "no answer in time"),
            CallError::Cancelled => write!(f, "cancelled"),
            CallError::Closed(why) => write!(f, "{why}"),
            CallError::Http(status) => write!(f, "the server answered HTTP {status}"),
            CallError::Auth {
                status,
                oauth: true,
            } => write!(
                f,
                "the server asks for an OAuth sign-in (HTTP {status}), which LOW does not do yet"
            ),
            CallError::Auth { status, .. } => {
                write!(f, "the server refused the key (HTTP {status})")
            }
            CallError::SessionGone => write!(f, "the server ended the session"),
            CallError::Invalid(why) => write!(f, "{why}"),
        }
    }
}

/// The most a message from a server may be.
pub const MAX_MESSAGE: usize = 8 << 20;

/// A way to send JSON-RPC to one server: a process's stdin and stdout, or HTTP POSTs.
#[async_trait]
pub trait Transport: Send + Sync {
    fn is_stdio(&self) -> bool;
    /// The era and version agreed, for what the transport adds (HTTP headers, answers to
    /// a legacy server's `ping`).
    fn agreed(&self, era: Era, version: &str);
    async fn request(
        &self,
        method: &str,
        params: Value,
        opts: CallOpts,
    ) -> Result<Value, CallError>;
    async fn notify(&self, method: &str, params: Option<Value>) -> Result<(), CallError>;
}

/// What the start found.
#[derive(Clone, Debug, PartialEq)]
pub struct Agreed {
    pub era: Era,
    pub version: String,
    pub server: Option<McpPeer>,
    /// The server says it tells when its tools change.
    pub list_changed: bool,
    /// `ttlMs` of the discover result, if any.
    pub ttl_ms: Option<u64>,
}

/// The message for a server that did not answer as Streamable HTTP at all.
pub const OLD_SSE: &str = "This address did not answer as a Streamable HTTP server. It may only \
     speak the old HTTP+SSE transport, which LOW does not support.";

/// How long the stdio probe waits for `server/discover` before trying `initialize`.
pub const PROBE: Duration = Duration::from_secs(5);

fn peer(v: Option<&Value>) -> Option<McpPeer> {
    let v = v?;
    Some(McpPeer {
        name: v.get("name")?.as_str()?.to_string(),
        version: v
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
    })
}

fn tools_list_changed(caps: Option<&Value>) -> bool {
    caps.and_then(|c| c.get("tools"))
        .and_then(|t| t.get("listChanged"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// What a probe's answer says.
enum Probe {
    Modern(Agreed),
    /// Modern, but only a legacy version both speak: `initialize` with it.
    LegacyListed,
    /// An error to surface.
    Fail(CallError),
    /// Not modern: fall back.
    NotModern {
        http_bare: bool,
    },
}

fn read_discover(r: Result<Value, CallError>, stdio: bool) -> Probe {
    let pick = |supported: &[String]| -> Option<Probe> {
        if supported.iter().any(|v| v == MODERN) {
            None
        } else if supported.iter().any(|v| jsonrpc::legacy_accepted(v, stdio)) {
            Some(Probe::LegacyListed)
        } else {
            Some(Probe::Fail(CallError::Invalid(format!(
                "the server speaks {}; LOW speaks {MODERN} and {}",
                if supported.is_empty() {
                    "no version it names".to_string()
                } else {
                    supported.join(", ")
                },
                jsonrpc::LEGACY_ACCEPTED.join(", ")
            ))))
        }
    };
    match r {
        Ok(result) => {
            let supported: Vec<String> = result
                .get("supportedVersions")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            if result.get("supportedVersions").is_none() {
                return Probe::NotModern { http_bare: false };
            }
            if let Some(other) = pick(&supported) {
                return other;
            }
            Probe::Modern(Agreed {
                era: Era::Modern,
                version: MODERN.into(),
                server: peer(
                    result
                        .get("_meta")
                        .and_then(|m| m.get("io.modelcontextprotocol/serverInfo")),
                ),
                list_changed: tools_list_changed(result.get("capabilities")),
                ttl_ms: result.get("ttlMs").and_then(Value::as_u64),
            })
        }
        Err(CallError::Rpc(e)) if e.code == UNSUPPORTED_VERSION => match pick(&e.supported()) {
            Some(p) => p,
            // It lists the version LOW asked for, yet refused it.
            None => Probe::Fail(CallError::Rpc(e)),
        },
        Err(CallError::Rpc(e)) if jsonrpc::is_modern_code(e.code) => Probe::Fail(CallError::Rpc(e)),
        Err(CallError::Http(400 | 404 | 405)) => Probe::NotModern { http_bare: true },
        Err(CallError::Rpc(_)) | Err(CallError::Invalid(_)) | Err(CallError::Http(_)) => {
            Probe::NotModern { http_bare: false }
        }
        Err(e) => Probe::Fail(e),
    }
}

/// Find the era (or use `known`: a pin from config, or the cache's), within `start`.
pub async fn connect(
    t: &dyn Transport,
    known: Option<(Era, String)>,
    start: Duration,
    cancel: &CancellationToken,
) -> Result<Agreed, CallError> {
    connect_within(t, known, start, PROBE, cancel).await
}

/// [`connect`] with the stdio probe waiting `probe` (tests).
pub async fn connect_within(
    t: &dyn Transport,
    known: Option<(Era, String)>,
    start: Duration,
    probe_for: Duration,
    cancel: &CancellationToken,
) -> Result<Agreed, CallError> {
    let deadline = Instant::now() + start;
    if let Some((era, version)) = known {
        let r = match era {
            Era::Modern => discover(t, deadline, cancel).await,
            Era::Legacy => initialize(t, &version, deadline, cancel).await,
        };
        match r {
            Ok(a) => return Ok(a),
            Err(CallError::Cancelled) => return Err(CallError::Cancelled),
            Err(e @ CallError::Auth { .. }) => return Err(e),
            Err(e @ CallError::Closed(_)) => return Err(e),
            // The cached assumption failed: probe once.
            Err(_) => {}
        }
    }
    probe(t, deadline, probe_for, cancel).await
}

fn left(deadline: Instant) -> Duration {
    deadline.saturating_duration_since(Instant::now())
}

fn opts(deadline: Instant, cancel: &CancellationToken, cancellable: bool) -> CallOpts {
    CallOpts {
        timeout: left(deadline),
        cancel: Some(cancel.clone()),
        headers: Vec::new(),
        cancellable,
    }
}

async fn discover(
    t: &dyn Transport,
    deadline: Instant,
    cancel: &CancellationToken,
) -> Result<Agreed, CallError> {
    let r = t
        .request(
            "server/discover",
            jsonrpc::with_meta(json!({}), MODERN),
            opts(deadline, cancel, true),
        )
        .await;
    match read_discover(r, t.is_stdio()) {
        Probe::Modern(a) => {
            t.agreed(Era::Modern, &a.version);
            Ok(a)
        }
        Probe::Fail(e) => Err(e),
        Probe::LegacyListed | Probe::NotModern { .. } => {
            Err(CallError::Invalid("the server is not modern".into()))
        }
    }
}

async fn initialize(
    t: &dyn Transport,
    _asked: &str,
    deadline: Instant,
    cancel: &CancellationToken,
) -> Result<Agreed, CallError> {
    let r = t
        .request(
            "initialize",
            jsonrpc::initialize_params(),
            opts(deadline, cancel, false),
        )
        .await?;
    finish_initialize(t, r).await
}

async fn finish_initialize(t: &dyn Transport, r: Value) -> Result<Agreed, CallError> {
    let version = r
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if !jsonrpc::legacy_accepted(&version, t.is_stdio()) {
        return Err(CallError::Invalid(format!(
            "the server speaks {}; LOW speaks {MODERN} and {}",
            if version.is_empty() {
                "no version it names"
            } else {
                &version
            },
            jsonrpc::LEGACY_ACCEPTED.join(", ")
        )));
    }
    t.agreed(Era::Legacy, &version);
    t.notify("notifications/initialized", None).await?;
    Ok(Agreed {
        era: Era::Legacy,
        version,
        server: peer(r.get("serverInfo")),
        list_changed: tools_list_changed(r.get("capabilities")),
        ttl_ms: None,
    })
}

async fn probe(
    t: &dyn Transport,
    deadline: Instant,
    probe_for: Duration,
    cancel: &CancellationToken,
) -> Result<Agreed, CallError> {
    let stdio = t.is_stdio();
    let disc = t.request(
        "server/discover",
        jsonrpc::with_meta(json!({}), MODERN),
        opts(deadline, cancel, false),
    );
    tokio::pin!(disc);
    let wait = if stdio {
        probe_for.min(left(deadline))
    } else {
        left(deadline)
    };
    let first = tokio::select! {
        r = &mut disc => Some(r),
        () = tokio::time::sleep(wait) => None,
    };
    let (timed_out, http_bare) = match first.map(|r| read_discover(r, stdio)) {
        Some(Probe::Modern(a)) => {
            t.agreed(Era::Modern, &a.version);
            return Ok(a);
        }
        Some(Probe::Fail(e)) => return Err(e),
        Some(Probe::LegacyListed) => (false, false),
        Some(Probe::NotModern { http_bare }) => (false, http_bare),
        None => (true, false),
    };
    if cancel.is_cancelled() {
        return Err(CallError::Cancelled);
    }
    let init = t.request(
        "initialize",
        jsonrpc::initialize_params(),
        opts(deadline, cancel, false),
    );
    tokio::pin!(init);
    let mut disc_open = timed_out;
    let answer = loop {
        tokio::select! {
            r = &mut disc, if disc_open => {
                disc_open = false;
                if let Probe::Modern(a) = read_discover(r, stdio) {
                    t.agreed(Era::Modern, &a.version);
                    return Ok(a);
                }
            }
            r = &mut init => break r,
        }
    };
    match answer {
        Ok(r) => finish_initialize(t, r).await,
        Err(CallError::Http(400 | 404 | 405)) if http_bare => {
            Err(CallError::Invalid(OLD_SSE.into()))
        }
        Err(CallError::Rpc(_)) if timed_out => {
            // A slow modern server may have rejected `initialize`: ask once more.
            discover(t, deadline, cancel).await
        }
        Err(e) => Err(e),
    }
}

/// Requests to a server whose era is known.
pub struct Session {
    pub agreed: Agreed,
}

impl Session {
    /// `params` as the era wants them: with the modern `_meta`, or as they are.
    pub fn params(&self, params: Value) -> Value {
        match self.agreed.era {
            Era::Modern => jsonrpc::with_meta(params, &self.agreed.version),
            Era::Legacy => params,
        }
    }

    /// Send one request; a result whose `resultType` LOW does not know is invalid.
    pub async fn call(
        &self,
        t: &dyn Transport,
        method: &str,
        params: Value,
        opts: CallOpts,
    ) -> Result<Value, CallError> {
        let r = t.request(method, self.params(params), opts).await?;
        if jsonrpc::result_type(&r) == jsonrpc::ResultType::Unknown {
            return Err(CallError::Invalid(format!(
                "the server answered with a result type LOW does not know ({})",
                r["resultType"]
            )));
        }
        Ok(r)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    /// A scripted answer: the method it is for, the answer, and how long it takes.
    pub type Answer = (String, Result<Value, CallError>, Duration);

    /// A transport that answers each request from a script, recording what was sent.
    #[derive(Default)]
    pub struct Scripted {
        pub stdio: bool,
        /// (method, answer, delay)
        pub answers: Mutex<VecDeque<Answer>>,
        pub sent: Mutex<Vec<(String, Value)>>,
        pub era: Mutex<Option<(Era, String)>>,
    }

    impl Scripted {
        pub fn new(stdio: bool, answers: Vec<(&str, Result<Value, CallError>, u64)>) -> Self {
            Scripted {
                stdio,
                answers: Mutex::new(
                    answers
                        .into_iter()
                        .map(|(m, a, d)| (m.to_string(), a, Duration::from_millis(d)))
                        .collect(),
                ),
                ..Default::default()
            }
        }
        pub fn methods(&self) -> Vec<String> {
            self.sent
                .lock()
                .unwrap()
                .iter()
                .map(|(m, _)| m.clone())
                .collect()
        }
    }

    #[async_trait]
    impl Transport for Scripted {
        fn is_stdio(&self) -> bool {
            self.stdio
        }
        fn agreed(&self, era: Era, version: &str) {
            *self.era.lock().unwrap() = Some((era, version.into()));
        }
        async fn request(
            &self,
            method: &str,
            params: Value,
            opts: CallOpts,
        ) -> Result<Value, CallError> {
            self.sent.lock().unwrap().push((method.into(), params));
            let next = {
                let mut a = self.answers.lock().unwrap();
                let at = a.iter().position(|(m, _, _)| m == method);
                at.and_then(|i| a.remove(i))
            };
            let Some((_, answer, delay)) = next else {
                return Err(CallError::Rpc(RpcError {
                    code: -32601,
                    message: "Method not found".into(),
                    data: None,
                }));
            };
            if delay > opts.timeout {
                tokio::time::sleep(opts.timeout).await;
                return Err(CallError::Timeout);
            }
            tokio::time::sleep(delay).await;
            answer
        }
        async fn notify(&self, method: &str, params: Option<Value>) -> Result<(), CallError> {
            self.sent
                .lock()
                .unwrap()
                .push((method.into(), params.unwrap_or(Value::Null)));
            Ok(())
        }
    }

    fn discover_ok(versions: &[&str]) -> Result<Value, CallError> {
        Ok(json!({"resultType":"complete","supportedVersions":versions,
            "capabilities":{"tools":{"listChanged":true}},
            "_meta":{"io.modelcontextprotocol/serverInfo":{"name":"srv","version":"1.0"}},
            "ttlMs":300000,"cacheScope":"public"}))
    }

    fn init_ok(v: &str) -> Result<Value, CallError> {
        Ok(json!({"protocolVersion":v,"capabilities":{"tools":{}},
            "serverInfo":{"name":"old","version":"0.6.2"}}))
    }

    fn rpc(code: i64, data: Option<Value>) -> Result<Value, CallError> {
        Err(CallError::Rpc(RpcError {
            code,
            message: "no".into(),
            data,
        }))
    }

    /// A probe of 100 ms instead of 5 s.
    async fn run(t: &Scripted) -> Result<Agreed, CallError> {
        connect_within(
            t,
            None,
            Duration::from_secs(30),
            Duration::from_millis(100),
            &CancellationToken::new(),
        )
        .await
    }

    #[tokio::test]
    async fn a_modern_server_answers_the_probe() {
        for stdio in [true, false] {
            let t = Scripted::new(stdio, vec![("server/discover", discover_ok(&[MODERN]), 10)]);
            let a = run(&t).await.unwrap();
            assert_eq!(a.era, Era::Modern);
            assert_eq!(a.server.unwrap().name, "srv");
            assert!(a.list_changed);
            assert_eq!(t.methods(), ["server/discover"]);
            let sent = &t.sent.lock().unwrap()[0].1;
            assert_eq!(
                sent["_meta"]["io.modelcontextprotocol/protocolVersion"],
                MODERN
            );
        }
    }

    #[tokio::test]
    async fn a_legacy_server_gets_initialize_after_an_error_or_silence() {
        for (stdio, probe) in [
            (true, ("server/discover", rpc(-32601, None), 10)),
            (true, ("server/discover", rpc(-32602, None), 10)),
            (true, ("never", Ok(json!({})), 0)),
            (false, ("server/discover", Err(CallError::Http(400)), 10)),
            (false, ("server/discover", rpc(-32600, None), 10)),
        ] {
            let silent = probe.0 == "never";
            let mut answers = vec![("initialize", init_ok("2025-06-18"), 10)];
            if !silent {
                answers.insert(0, probe);
            } else {
                answers.insert(0, ("server/discover", Ok(json!({})), 60_000));
            }
            let t = Scripted::new(stdio, answers);
            let a = run(&t).await.unwrap();
            assert_eq!(a.era, Era::Legacy, "{stdio} {silent}");
            assert_eq!(a.version, "2025-06-18");
            assert_eq!(
                t.methods(),
                ["server/discover", "initialize", "notifications/initialized"]
            );
            let init = &t.sent.lock().unwrap()[1].1;
            assert_eq!(init["protocolVersion"], "2025-11-25");
            assert_eq!(init["capabilities"], json!({}));
            assert_eq!(init["clientInfo"]["name"], "low");
        }
    }

    #[tokio::test]
    async fn a_modern_server_slower_than_the_probe_is_still_modern() {
        // The discover answer comes after the probe time, while initialize is out.
        let t = Scripted::new(
            true,
            vec![
                ("server/discover", discover_ok(&[MODERN]), 150),
                ("initialize", rpc(-32601, None), 400),
            ],
        );
        let a = run(&t).await.unwrap();
        assert_eq!(a.era, Era::Modern);
        assert!(
            !t.methods()
                .contains(&"notifications/initialized".to_string())
        );

        // It rejects initialize before its discover answer is in: probe once more.
        let t = Scripted::new(
            true,
            vec![
                ("server/discover", Err(CallError::Timeout), 60_000),
                ("initialize", rpc(-32601, None), 100),
                ("server/discover", discover_ok(&[MODERN]), 100),
            ],
        );
        let a = run(&t).await.unwrap();
        assert_eq!(a.era, Era::Modern);
        assert_eq!(
            t.methods(),
            ["server/discover", "initialize", "server/discover"]
        );
    }

    #[tokio::test]
    async fn unsupported_version_picks_a_listed_one_and_never_falls_back_blindly() {
        // A dual-era server whose modern version is not LOW's: initialize with a listed one.
        let t = Scripted::new(
            true,
            vec![
                (
                    "server/discover",
                    rpc(
                        -32022,
                        Some(json!({"supported":["2027-01-01","2025-11-25"]})),
                    ),
                    10,
                ),
                ("initialize", init_ok("2025-11-25"), 10),
            ],
        );
        assert_eq!(run(&t).await.unwrap().era, Era::Legacy);
        // Nothing in common: an error naming both sides, and no initialize.
        let t = Scripted::new(
            false,
            vec![(
                "server/discover",
                rpc(-32022, Some(json!({"supported":["2027-01-01"]}))),
                10,
            )],
        );
        let e = run(&t).await.unwrap_err().to_string();
        assert!(e.contains("2027-01-01") && e.contains(MODERN), "{e}");
        assert_eq!(t.methods(), ["server/discover"]);
        // A capability error is modern: surfaced, not a fallback.
        let t = Scripted::new(true, vec![("server/discover", rpc(-32021, None), 10)]);
        assert!(run(&t).await.is_err());
        assert_eq!(t.methods(), ["server/discover"]);
        // A discover result listing only a legacy version: initialize.
        let t = Scripted::new(
            true,
            vec![
                ("server/discover", discover_ok(&["2025-11-25"]), 10),
                ("initialize", init_ok("2025-11-25"), 10),
            ],
        );
        assert_eq!(run(&t).await.unwrap().era, Era::Legacy);
    }

    #[tokio::test]
    async fn versions_outside_the_accepted_list_are_refused() {
        let t = Scripted::new(
            false,
            vec![
                ("server/discover", Err(CallError::Http(404)), 10),
                ("initialize", init_ok("2024-11-05"), 10),
            ],
        );
        let e = run(&t).await.unwrap_err().to_string();
        assert!(e.contains("2024-11-05"), "{e}");
        let t = Scripted::new(
            true,
            vec![
                ("server/discover", rpc(-32601, None), 10),
                ("initialize", init_ok("2024-11-05"), 10),
            ],
        );
        assert_eq!(run(&t).await.unwrap().version, "2024-11-05");
    }

    #[tokio::test]
    async fn http_that_is_not_streamable_at_all_says_so() {
        for status in [400, 404, 405] {
            let t = Scripted::new(
                false,
                vec![
                    ("server/discover", Err(CallError::Http(status)), 10),
                    ("initialize", Err(CallError::Http(status)), 10),
                ],
            );
            assert_eq!(
                run(&t).await.unwrap_err(),
                CallError::Invalid(OLD_SSE.into())
            );
        }
        let t = Scripted::new(
            false,
            vec![(
                "server/discover",
                Err(CallError::Auth {
                    status: 401,
                    oauth: true,
                }),
                10,
            )],
        );
        assert_eq!(
            run(&t).await,
            Err(CallError::Auth {
                status: 401,
                oauth: true
            })
        );
    }

    #[tokio::test]
    async fn a_cached_era_skips_the_probe_and_reprobes_when_it_fails() {
        let t = Scripted::new(true, vec![("initialize", init_ok("2025-11-25"), 10)]);
        let a = connect(
            &t,
            Some((Era::Legacy, "2025-11-25".into())),
            Duration::from_secs(30),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(a.era, Era::Legacy);
        assert_eq!(t.methods(), ["initialize", "notifications/initialized"]);
        // Cached modern, but the server is legacy now.
        let t = Scripted::new(
            true,
            vec![
                ("server/discover", rpc(-32601, None), 10),
                ("server/discover", rpc(-32601, None), 10),
                ("initialize", init_ok("2025-11-25"), 10),
            ],
        );
        let a = connect(
            &t,
            Some((Era::Modern, MODERN.into())),
            Duration::from_secs(30),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(a.era, Era::Legacy);
    }
}
