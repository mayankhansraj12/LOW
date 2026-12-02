//! `low local bench` and the `bench` job: a local model's prompt-reading and generation
//! speeds, measured with llama-server's own timings for a fixed prompt (twice, the second
//! run counted), while holding the model's lease so no session's turn interleaves. The
//! speeds go to the model's `[[local.models]]` entry (`config::edit_local`), where the
//! switch price and the model pickers read them. Both runs are one `bench` record in the
//! usage ledger.

use crate::config::{Config, Paths, edit_local};
use crate::local_hub::{LocalHub, ManagerStarter};
use low_providers::CancellationToken;
use low_types::{BenchResult, Billing, SessionId, Usage, UsageKind, UsageRecord};
use serde::Deserialize;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How many tokens each run writes.
pub const GENERATE: u32 = 64;

/// How long one run may take before the measurement gives up.
const RUN_LIMIT: Duration = Duration::from_secs(600);

/// The prompt every run reads: plain prose of a few hundred tokens, the same for every
/// model so the numbers compare.
pub const PROMPT: &str = "\
The following notes describe how a small team keeps a long-lived software project healthy. \
Every change starts with a short description of the problem it solves and how it was tested. \
Reviews look first at correctness, then at clarity, and only then at style, which a formatter \
settles. Tests run on every change; a test that fails at random is fixed or removed the same \
week, because a suite nobody trusts is worse than none. Releases follow a written checklist: \
update the changelog, tag the commit, build the artifacts on clean machines, and check that \
each installer starts the program. Dependencies are added only when they save more work than \
they cost, and each one is reviewed for its license and its maintenance. Documentation lives \
beside the code and changes in the same commit as the behaviour it describes. When something \
breaks for users, the first goal is to restore service; the second is a short written account \
of what happened, what was learnt, and which small changes make it less likely to happen \
again. Performance is measured before it is improved, on the slowest machine the project \
supports, and the measurements are kept so later changes can be compared with them. New \
contributors get a small first task, a named person to ask, and a review within a day. \
Decisions that are hard to undo are written down with the options that were considered and \
why one was chosen. The project prefers boring technology, small interfaces and code that is \
easy to delete. Summarise these notes in three sentences, then list the five rules that seem \
most important, each with one line explaining why.";

/// llama-server's timings of one request (its `/completion` endpoint).
#[derive(Debug, Default, Deserialize)]
struct Timings {
    #[serde(default)]
    prompt_n: f64,
    #[serde(default)]
    prompt_ms: f64,
    #[serde(default)]
    predicted_n: f64,
    #[serde(default)]
    predicted_ms: f64,
}

#[derive(Debug, Deserialize)]
struct Completion {
    timings: Option<Timings>,
}

/// The speeds of one run, in tokens a second.
fn speeds(t: &Timings) -> anyhow::Result<(f32, f32)> {
    if t.prompt_n <= 0.0 || t.prompt_ms <= 0.0 || t.predicted_n <= 0.0 || t.predicted_ms <= 0.0 {
        anyhow::bail!("the server did not say how long it took");
    }
    Ok((
        (t.prompt_n * 1000.0 / t.prompt_ms) as f32,
        (t.predicted_n * 1000.0 / t.predicted_ms) as f32,
    ))
}

/// What [`measure`] found: the second run's speeds, and what both runs read and wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct Measured {
    pub read_tps: f32,
    pub gen_tps: f32,
    /// Both runs' tokens, from the server's timings.
    pub usage: Usage,
    /// From the first run's start to the second's end.
    pub wall_ms: u64,
}

/// Read [`PROMPT`] and write [`GENERATE`] tokens on the llama-server at `base_url` (its
/// OpenAI address, ending in `/v1`, or its root), twice, with the cache off so the prompt
/// is read each time; the second run's speeds.
pub async fn measure(
    base_url: &str,
    api_key: &str,
    cancel: &CancellationToken,
) -> anyhow::Result<Measured> {
    let root = base_url.trim_end_matches('/').trim_end_matches("/v1");
    let url = format!("{root}/completion");
    let client = low_providers::http::client(Duration::from_secs(10));
    let body = serde_json::json!({
        "prompt": PROMPT,
        "n_predict": GENERATE,
        "cache_prompt": false,
        "ignore_eos": true,
        "temperature": 0.0,
        "stream": false,
    });
    let begun = Instant::now();
    let mut usage = Usage::default();
    let mut last = None;
    for _ in 0..2 {
        let mut req = client.post(&url).timeout(RUN_LIMIT).json(&body);
        if !api_key.is_empty() {
            req = req.bearer_auth(api_key);
        }
        let resp = tokio::select! {
            r = req.send() => r?,
            _ = cancel.cancelled() => anyhow::bail!("cancelled"),
        };
        if !resp.status().is_success() {
            anyhow::bail!("the server answered {}", resp.status());
        }
        let c: Completion = tokio::select! {
            r = resp.json() => r?,
            _ = cancel.cancelled() => anyhow::bail!("cancelled"),
        };
        let t = c.timings.unwrap_or_default();
        last = Some(speeds(&t)?);
        usage.input += t.prompt_n as u64;
        usage.output += t.predicted_n as u64;
    }
    let (read_tps, gen_tps) = last.ok_or_else(|| anyhow::anyhow!("nothing was measured"))?;
    Ok(Measured {
        read_tps,
        gen_tps,
        usage,
        wall_ms: begun.elapsed().as_millis() as u64,
    })
}

/// The measurement of the local model `id` as one record of its two requests: no
/// session, no project, no money.
fn bench_record(id: &str, m: &Measured) -> UsageRecord {
    let at_ms = crate::usage::now_ms();
    UsageRecord {
        agent: None,
        at_ms,
        day: crate::usage::day_of(at_ms),
        session: None,
        seq: 0,
        turn: None,
        parent: None,
        project: String::new(),
        provider: "local".into(),
        model: id.to_string(),
        served: None,
        kind: UsageKind::Bench,
        billing: Billing::Local,
        usage: m.usage.clone(),
        cost_usd: None,
        api_equiv_usd: None,
        price: None,
        wall_ms: m.wall_ms,
        ttft_ms: None,
        retries: 0,
        requests: 2,
        approx: false,
        partial: m.usage.is_empty(),
        cache_expect: 0,
        cache_miss: None,
    }
}

/// The config id of `model`, which must have a `[[local.models]]` entry to write to.
fn config_id(cfg: &Config, model: &str) -> anyhow::Result<String> {
    let id = model.strip_prefix("local/").unwrap_or(model);
    match cfg.local_model(id) {
        Some(m) => Ok(m.id.clone()),
        None => anyhow::bail!(
            "{id} is not a model in config.toml; add it first (low local pull, or [[local.models]])"
        ),
    }
}

/// Measure `model` (an id in config.toml) and write its speeds to config.toml, for
/// `low local bench`: a server already running is used as it is; otherwise one is started
/// for the measurement and stopped after it.
pub async fn run(
    paths: &Paths,
    cfg: &Config,
    model: &str,
    cancel: &CancellationToken,
) -> anyhow::Result<BenchResult> {
    let c = cfg.clone();
    let hub = LocalHub::new(
        paths.clone(),
        Arc::new(move || c.clone()),
        Arc::new(ManagerStarter::new(paths.clone())),
    );
    let result = run_on(&hub, paths, cfg, model, cancel).await;
    hub.shutdown().await;
    result
}

/// [`run`] through the host's hub (the `bench` job): the model is started when it is not
/// running, and its lease is held for the measurement, so it waits for a session's turn
/// to end and no turn starts meanwhile.
pub async fn run_on(
    hub: &Arc<LocalHub>,
    paths: &Paths,
    cfg: &Config,
    model: &str,
    cancel: &CancellationToken,
) -> anyhow::Result<BenchResult> {
    let id = config_id(cfg, model)?;
    let user = SessionId(format!("bench:{id}"));
    let gate = hub.gate(&id);
    if gate.acquire(&user, cancel).await.is_none() {
        anyhow::bail!("cancelled");
    }
    let measured = async {
        let target = hub.ensure(&id, cancel).await?;
        measure(&target.record.base_url, &target.record.api_key, cancel).await
    }
    .await;
    gate.release(&user);
    let m = measured?;
    crate::usage::ledger_sink(paths, cfg).record(&bench_record(&id, &m));
    let (read_tps, gen_tps) = (m.read_tps, m.gen_tps);
    edit_local::set_speeds(paths, &id, read_tps, gen_tps)?;
    Ok(BenchResult {
        model: id,
        read_tps: (read_tps * 10.0).round() / 10.0,
        gen_tps: (gen_tps * 10.0).round() / 10.0,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::local::{self, LocalSetupError, LocalTarget};
    use crate::local_hub::{LoadProgress, Starter};
    use low_local::server::ServerRecord;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A llama-server that answers `/completion` with fixed timings: 800 prompt tokens in
    /// 2 s, 64 tokens in 1.6 s. Counts the requests.
    pub(crate) async fn fake_server(hits: Arc<AtomicUsize>) -> u16 {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = l.accept().await {
                let hits = hits.clone();
                tokio::spawn(async move {
                    let mut req = Vec::new();
                    let mut buf = [0u8; 8192];
                    let head_end = loop {
                        let n = sock.read(&mut buf).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        req.extend_from_slice(&buf[..n]);
                        if let Some(i) = req.windows(4).position(|w| w == b"\r\n\r\n") {
                            break i + 4;
                        }
                    };
                    let head = String::from_utf8_lossy(&req[..head_end]).to_ascii_lowercase();
                    let len: usize = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    while req.len() < head_end + len {
                        let n = sock.read(&mut buf).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        req.extend_from_slice(&buf[..n]);
                    }
                    let body_in = String::from_utf8_lossy(&req[head_end..]).to_string();
                    let ok = head.starts_with("post /completion")
                        && body_in.contains("\"cache_prompt\":false");
                    if ok {
                        hits.fetch_add(1, Ordering::SeqCst);
                    }
                    let body = if ok {
                        r#"{"content":"…","timings":{"prompt_n":800,"prompt_ms":2000.0,"predicted_n":64,"predicted_ms":1600.0}}"#
                    } else {
                        r#"{"error":"not found"}"#
                    };
                    let status = if ok { "200 OK" } else { "404 Not Found" };
                    let resp = format!(
                        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        port
    }

    /// "Starts" every model on the fake server.
    pub(crate) struct OnPort {
        pub port: u16,
        pub starts: AtomicUsize,
    }

    #[async_trait::async_trait]
    impl Starter for OnPort {
        async fn ensure(
            &self,
            cfg: &Config,
            model: &str,
            _progress: &dyn LoadProgress,
            _cancel: &CancellationToken,
        ) -> Result<LocalTarget, LocalSetupError> {
            self.starts.fetch_add(1, Ordering::SeqCst);
            let rec = ServerRecord {
                model_id: model.into(),
                pid: std::process::id(),
                port: self.port,
                api_key: "key".into(),
                base_url: format!("http://127.0.0.1:{}/v1", self.port),
                model_path: "/models/tiny.gguf".into(),
                spec_hash: "fake".into(),
                log: "/dev/null".into(),
                started_unix: 1,
                n_ctx: Some(4096),
            };
            Ok(local::target_of(cfg, rec, true, None))
        }
        async fn stop(&self, _model: &str) -> Result<bool, LocalSetupError> {
            Ok(true)
        }
        fn list(&self) -> Vec<ServerRecord> {
            Vec::new()
        }
        fn alive(&self, _record: &ServerRecord) -> bool {
            true
        }
    }

    #[tokio::test]
    async fn bench_measures_twice_and_writes_both_speeds() {
        let home = std::env::temp_dir().join(format!("low-bench-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        std::fs::create_dir_all(paths.config_file().parent().unwrap()).unwrap();
        std::fs::write(
            paths.config_file(),
            "# mine\n[[local.models]]\nid = \"tiny\" # small\npath = \"/models/tiny.gguf\"\n",
        )
        .unwrap();
        let cfg = crate::config::load_user(&paths).unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let port = fake_server(hits.clone()).await;
        let starter = Arc::new(OnPort {
            port,
            starts: AtomicUsize::new(0),
        });
        let c = cfg.clone();
        let hub = LocalHub::new(paths.clone(), Arc::new(move || c.clone()), starter.clone());

        // A session's turn has the model: the bench waits for it.
        let turn = SessionId("s1".into());
        let never = CancellationToken::new();
        hub.gate("tiny").acquire(&turn, &never).await.unwrap();
        let (h2, p2, c2) = (hub.clone(), paths.clone(), cfg.clone());
        let bench = tokio::spawn(async move { run_on(&h2, &p2, &c2, "local/tiny", &never).await });
        while hub.gate_view("tiny").waiting.is_empty() {
            tokio::task::yield_now().await;
        }
        assert_eq!(hits.load(Ordering::SeqCst), 0, "waits for the turn");
        hub.gate("tiny").release(&turn);
        let r = bench.await.unwrap().unwrap();
        assert_eq!(
            r,
            BenchResult {
                model: "tiny".into(),
                read_tps: 400.0,
                gen_tps: 40.0
            }
        );
        assert_eq!(hits.load(Ordering::SeqCst), 2, "measured twice");
        assert!(hub.gate_view("tiny").is_free(), "the lease is given back");
        let text = std::fs::read_to_string(paths.config_file()).unwrap();
        assert!(text.contains("id = \"tiny\" # small"), "{text}");
        let cfg = crate::config::load_user(&paths).unwrap();
        let m = cfg.local_model("tiny").unwrap();
        assert_eq!((m.read_tps, m.gen_tps), (Some(400.0), Some(40.0)));

        // Both runs are one `bench` record in the ledger, with what they read and wrote.
        let dir = paths.usage_dir();
        let ledger = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|x| x == "jsonl") && !p.ends_with("prices.jsonl"))
            .expect("a ledger");
        let (records, _) = crate::usage::ledger::read_ledger(&ledger).unwrap();
        assert_eq!(records.len(), 1, "{records:?}");
        let b = &records[0];
        assert_eq!(
            (b.kind, b.billing, b.requests),
            (UsageKind::Bench, Billing::Local, 2)
        );
        assert_eq!((b.provider.as_str(), b.model.as_str()), ("local", "tiny"));
        assert_eq!((b.usage.input, b.usage.output), (1600, 128));
        assert_eq!(
            (b.session.as_ref(), b.project.as_str(), b.cost_usd),
            (None, "", None)
        );

        let err = run_on(&hub, &paths, &cfg, "nope", &CancellationToken::new())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("not a model in config.toml"));
        let _ = std::fs::remove_dir_all(&home);
    }
}
