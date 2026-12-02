//! The standing cache check (plan-frontier 3.4.3, docs/caching.md).
//!
//! A scripted session runs through tool loops (parallel calls, reasoning with and without
//! words), a permission-mode reminder, an effort change, a queued message, a rewind, a
//! message with an image, a steer while tools run and a skill load (every result with its
//! handle line, the skills index in block B), settings read again mid-epoch (which wait
//! for the next epoch), with the real Responses (ChatGPT
//! plan) and Anthropic adapters against a scripted server on 127.0.0.1. On the Anthropic
//! route the session offers web search, and its last turn searches: the server pauses the
//! turn, and the next request replays the opaque search blocks as they came. Every request body is captured, and for each consecutive pair:
//!
//! - the body without its growing list (`input`, `messages`) is byte-equal, cache markers
//!   left out (breakpoints move to the newest item by design);
//! - the old list is an item-for-item prefix of the new one;
//! - the cache key (`prompt_cache_key`; Anthropic's `cache_control` markers) is present
//!   and the same;
//! - what the server says was written to its cache reaches `Event::Usage`.
//!
//! The server plays an ideal prompt cache: it answers each request with the longest prefix
//! (tools and system, then whole items) it saw before as read. So the session's cached
//! share is what LOW's bodies allow, and the usage records must show no `unknown` miss. A
//! third case pins the Chat Completions builder on the same session's requests.
//!
//! No network beyond 127.0.0.1, a temporary `LOW_HOME`, a static token.

mod cache_prefix {
    use low_core::config::{Config, Paths};
    use low_core::engine::{self, EngineHandle, Extras};
    use low_core::usage::MemorySink;
    use low_core::wiring::{SessionOptions, Target};
    use low_providers::auth::StaticToken;
    use low_providers::http::Secret;
    use low_providers::mock::{MockProvider, MockReply};
    use low_providers::openai_chat::{self, Dialect};
    use low_types::{
        CacheMiss, Event, ImageData, ItemId, Op, Origin, PermissionMode, ProviderKind,
        ReasoningLevel, Usage,
    };
    use serde_json::{Map, Value, json};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::mpsc;

    const PATIENCE: Duration = Duration::from_secs(30);
    /// How long the [`SLOW`] request takes, so that a steer sent with its message comes
    /// while it runs.
    const STEER_TIME: Duration = Duration::from_millis(400);

    /// What request `k` answers.
    #[derive(Clone, Copy)]
    enum Plan {
        /// Reasoning (with words or without), then calls to `read` these files (a
        /// `skill:` name loads that skill instead: [`call_of`]).
        Calls(bool, &'static [&'static str]),
        Text(&'static str),
        /// A web search the server pauses the turn after (Anthropic only).
        Search,
    }

    /// The session's requests, in order (see [`drive`]). The Anthropic route makes all of
    /// them; the others stop before [`SEARCH`].
    const PLANS: [Plan; 19] = [
        // Turn 1: four requests, one with two calls at once and wordless reasoning.
        Plan::Calls(true, &["a.txt"]),
        Plan::Calls(false, &["b.txt", "c.txt"]),
        Plan::Calls(true, &["d.txt"]),
        Plan::Text("done one"),
        // Turn 2.
        Plan::Calls(true, &["a.txt"]),
        Plan::Text("done two"),
        // Turn 3, after a mode change (a reminder on the new message).
        Plan::Calls(true, &["b.txt"]),
        Plan::Text("done three"),
        // Turn 4, after an effort change.
        Plan::Text("done four"),
        // Turns 5 and 6: the second message waits in the queue.
        Plan::Text("done five"),
        Plan::Text("done six"),
        // Turn 7, after a rewind to turn 6's message.
        Plan::Text("done seven"),
        // Turn 8: a message with an image.
        Plan::Text("a red square"),
        // Turn 9: the user steers while the call is under way; it rides on the results.
        Plan::Calls(true, &["c.txt"]),
        Plan::Text("steered"),
        // Turn 10: the model loads a skill the index lists.
        Plan::Calls(true, &["skill:house-style"]),
        Plan::Text("styled"),
        // Turn 11: a web search, paused by the server, then the answer.
        Plan::Search,
        Plan::Text("found it"),
    ];

    /// The request whose list is cut by the rewind (0-based): it is not an extension of
    /// the one before it.
    const REWOUND: usize = 11;
    /// The first request after the effort change.
    const EFFORT: usize = 8;
    /// The request with the image.
    const IMAGE: usize = 12;
    /// The request the server answers slowly, so the steer comes while it runs.
    const SLOW: usize = 13;
    /// The skill load's call.
    const SKILL: usize = 15;
    /// The paused search.
    const SEARCH: usize = 17;
    /// What the steer says.
    const STEER: &str = "and keep it short";

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Route {
        Responses,
        Anthropic,
    }

    impl Route {
        /// The growing list of a body.
        fn list(self) -> &'static str {
            match self {
                Route::Responses => "input",
                Route::Anthropic => "messages",
            }
        }

        /// The requests the route makes: only Anthropic's session searches.
        fn plans(self) -> &'static [Plan] {
            match self {
                Route::Responses => &PLANS[..SEARCH],
                Route::Anthropic => &PLANS,
            }
        }
    }

    /// A call of `Plan::Calls`: `read` of a path, or `skill` of a `skill:` name.
    fn call_of(path: &str) -> (&'static str, Value) {
        match path.strip_prefix("skill:") {
            Some(name) => ("skill", json!({ "name": name })),
            None => ("read", json!({ "path": path })),
        }
    }

    fn image() -> ImageData {
        ImageData {
            media_type: "image/png".into(),
            data: "iVBORw0KGgoAAAANSUhEUg==".into(),
        }
    }

    /// `v` without cache markers, which move to the newest item by design.
    fn unmarked(v: &Value) -> Value {
        match v {
            Value::Object(m) => Value::Object(
                m.iter()
                    .filter(|(k, _)| *k != "cache_control" && *k != "prompt_cache_breakpoint")
                    .map(|(k, v)| (k.clone(), unmarked(v)))
                    .collect::<Map<_, _>>(),
            ),
            Value::Array(a) => Value::Array(a.iter().map(unmarked).collect()),
            other => other.clone(),
        }
    }

    /// A body as the prefix cache sees it: everything but the list (tools, system and
    /// settings, rendered first), then each item of the list.
    fn segments(route: Route, body: &Value) -> Vec<String> {
        let mut head = unmarked(body);
        let list = head
            .as_object_mut()
            .unwrap()
            .remove(route.list())
            .unwrap_or(json!([]));
        let mut out = vec![head.to_string()];
        out.extend(list.as_array().unwrap().iter().map(Value::to_string));
        out
    }

    /// An ideal prompt cache: the tokens (4 bytes each) of the longest prefix of `body`
    /// that an earlier body had, and of the whole body.
    fn ideal(route: Route, earlier: &[Value], body: &Value) -> (u64, u64) {
        let now = segments(route, body);
        let total: usize = now.iter().map(String::len).sum();
        let best = earlier
            .iter()
            .map(|e| {
                let then = segments(route, e);
                now.iter()
                    .zip(&then)
                    .take_while(|(a, b)| a == b)
                    .map(|(a, _)| a.len())
                    .sum::<usize>()
            })
            .max()
            .unwrap_or(0);
        ((best / 4) as u64, (total / 4) as u64)
    }

    fn sse(v: Value) -> String {
        format!("event: {}\ndata: {}\n\n", v["type"].as_str().unwrap(), v)
    }

    /// The Responses stream for request `k` (1-based), reading `cached` of `total` tokens
    /// and writing `written`.
    fn responses_stream(k: usize, plan: Plan, cached: u64, total: u64, written: u64) -> String {
        let mut s = sse(json!({"type":"response.created","response":{"model":"gpt-6-luna"}}));
        match plan {
            Plan::Calls(words, files) => {
                let summary = if words {
                    json!([{"type":"summary_text","text":format!("thinking {k}")}])
                } else {
                    json!([])
                };
                s += &sse(json!({"type":"response.output_item.done","output_index":0,
                    "item":{"id":format!("rs_{k}"),"type":"reasoning","summary":summary,
                        "encrypted_content":format!("ENC{k}")}}));
                for (i, path) in files.iter().enumerate() {
                    let at = i + 1;
                    let call = format!("call_{k}_{i}");
                    let (name, args) = call_of(path);
                    let args = args.to_string();
                    s += &sse(
                        json!({"type":"response.output_item.added","output_index":at,
                        "item":{"id":format!("fc_{k}_{i}"),"type":"function_call",
                            "status":"in_progress","call_id":call,"name":name,"arguments":""}}),
                    );
                    s += &sse(json!({"type":"response.function_call_arguments.delta",
                        "output_index":at,"delta":args}));
                    s += &sse(json!({"type":"response.output_item.done","output_index":at,
                        "item":{"id":format!("fc_{k}_{i}"),"type":"function_call",
                            "status":"completed","call_id":call,"name":name,"arguments":args}}));
                }
            }
            Plan::Text(_) | Plan::Search => {
                let t = match plan {
                    Plan::Text(t) => t,
                    _ => "no search here",
                };
                s += &sse(json!({"type":"response.output_text.delta","output_index":0,
                    "content_index":0,"delta":t}));
                s += &sse(json!({"type":"response.output_item.done","output_index":0,
                    "item":{"id":format!("msg_{k}"),"type":"message","role":"assistant",
                        "content":[{"type":"output_text","text":t}]}}));
            }
        }
        let usage = json!({"input_tokens": total,
            "input_tokens_details": {"cached_tokens": cached, "cache_write_tokens": written,
                "cache_write_tokens_details": {"ttl_30m_tokens": written, "ttl_12h_tokens": 0}},
            "output_tokens": 20, "output_tokens_details": {"reasoning_tokens": 5}});
        s += &sse(json!({"type":"response.completed","response":{"usage":usage}}));
        s
    }

    /// The Messages stream for request `k` (1-based).
    fn anthropic_stream(k: usize, plan: Plan, cached: u64, total: u64, written: u64) -> String {
        let usage = json!({"input_tokens": total - cached - written,
            "cache_read_input_tokens": cached, "cache_creation_input_tokens": written,
            "cache_creation": {"ephemeral_5m_input_tokens": written, "ephemeral_1h_input_tokens": 0},
            "output_tokens": 1});
        let mut s = sse(
            json!({"type":"message_start","message":{"id":format!("msg_{k}"),
            "type":"message","role":"assistant","model":"claude-opus-5-5","content":[],
            "usage":usage}}),
        );
        let block = |s: &mut String, i: usize, start: Value, deltas: Vec<Value>| {
            *s += &sse(json!({"type":"content_block_start","index":i,"content_block":start}));
            for d in deltas {
                *s += &sse(json!({"type":"content_block_delta","index":i,"delta":d}));
            }
            *s += &sse(json!({"type":"content_block_stop","index":i}));
        };
        let stop = match plan {
            Plan::Calls(words, files) => {
                let text = if words {
                    format!("thinking {k}")
                } else {
                    String::new()
                };
                block(
                    &mut s,
                    0,
                    json!({"type":"thinking","thinking":"","signature":""}),
                    vec![
                        json!({"type":"thinking_delta","thinking":text}),
                        json!({"type":"signature_delta","signature":format!("sig{k}")}),
                    ],
                );
                for (i, path) in files.iter().enumerate() {
                    let (name, args) = call_of(path);
                    block(
                        &mut s,
                        i + 1,
                        json!({"type":"tool_use","id":format!("toolu_{k}_{i}"),"name":name,"input":{}}),
                        vec![json!({"type":"input_json_delta",
                            "partial_json": args.to_string()})],
                    );
                }
                "tool_use"
            }
            Plan::Text(t) => {
                block(
                    &mut s,
                    0,
                    json!({"type":"text","text":""}),
                    vec![json!({"type":"text_delta","text":t})],
                );
                "end_turn"
            }
            Plan::Search => {
                let id = format!("srvtoolu_{k}");
                block(
                    &mut s,
                    0,
                    json!({"type":"server_tool_use","id":id,"name":"web_search","input":{}}),
                    vec![json!({"type":"input_json_delta",
                        "partial_json": json!({"query": "low harness"}).to_string()})],
                );
                block(
                    &mut s,
                    1,
                    json!({"type":"web_search_tool_result","tool_use_id":id,"content":[
                        {"type":"web_search_result","url":"https://example.com/low",
                         "title":"LOW","encrypted_content":format!("EC{k}"),"page_age":null}]}),
                    Vec::new(),
                );
                "pause_turn"
            }
        };
        s += &sse(json!({"type":"message_delta","delta":{"stop_reason":stop},
            "usage":{"output_tokens":20}}));
        s += &sse(json!({"type":"message_stop"}));
        s
    }

    /// What the server saw and said of each request: its body, and the cache it reported
    /// (read, prompt total, written).
    #[derive(Clone, Debug)]
    struct Seen {
        body: Value,
        cached: u64,
        total: u64,
        written: u64,
    }

    fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
        hay.windows(needle.len()).position(|w| w == needle)
    }

    /// A scripted server for `route` on 127.0.0.1 that plays an ideal prompt cache.
    async fn serve(route: Route) -> (String, Arc<Mutex<Vec<Seen>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::<Seen>::new()));
        let log = seen.clone();
        tokio::spawn(async move {
            loop {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut req = Vec::new();
                let mut buf = vec![0u8; 256 * 1024];
                let (head, body) = loop {
                    let n = sock.read(&mut buf).await.unwrap();
                    req.extend_from_slice(&buf[..n]);
                    if let Some(pos) = find(&req, b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&req[..pos]).into_owned();
                        let len = head
                            .to_ascii_lowercase()
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:").map(str::to_string))
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        if req.len() >= pos + 4 + len {
                            let b = String::from_utf8_lossy(&req[pos + 4..pos + 4 + len]);
                            break (head, b.into_owned());
                        }
                    }
                    if n == 0 {
                        break (String::from_utf8_lossy(&req).into_owned(), String::new());
                    }
                };
                let (ty, out) = if head.starts_with("POST") {
                    let body: Value = serde_json::from_str(&body).unwrap();
                    let slow = log.lock().unwrap().len() == SLOW;
                    if slow {
                        tokio::time::sleep(STEER_TIME).await;
                    }
                    let mut log = log.lock().unwrap();
                    let earlier: Vec<Value> = log.iter().map(|s| s.body.clone()).collect();
                    let (cached, total) = ideal(route, &earlier, &body);
                    let written = (total - cached) / 2;
                    let k = log.len() + 1;
                    let plan = PLANS.get(k - 1).copied().unwrap_or(Plan::Text("extra"));
                    log.push(Seen {
                        body,
                        cached,
                        total,
                        written,
                    });
                    let stream = match route {
                        Route::Responses => responses_stream(k, plan, cached, total, written),
                        Route::Anthropic => anthropic_stream(k, plan, cached, total, written),
                    };
                    ("text/event-stream", stream)
                } else {
                    ("application/json", r#"{"models":[],"data":[]}"#.to_string())
                };
                let reply = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: {ty}\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{out}",
                    out.len()
                );
                let _ = sock.write_all(reply.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });
        (format!("http://{addr}"), seen)
    }

    fn project(name: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "low-cache-prefix-{name}-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        let (cwd, home) = (root.join("proj"), root.join("home"));
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        // A skill of the user's, which the index lists from the first request.
        let skill = low_core::skills::user_dir(&paths(&home)).join("style");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(
            skill.join(low_core::skills::FILE),
            "---\nname: house-style\ndescription: How names are written\n---\nNames are nouns.\n",
        )
        .unwrap();
        for (f, body) in [
            ("a.txt", "alpha\n"),
            ("b.txt", "bravo\n"),
            ("c.txt", "charlie\n"),
            ("d.txt", "delta\n"),
        ] {
            std::fs::write(cwd.join(f), body).unwrap();
        }
        (cwd, home)
    }

    fn paths(home: &Path) -> Paths {
        let h = home.to_path_buf();
        Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None)
    }

    async fn until_turns(rx: &mut mpsc::UnboundedReceiver<Event>, n: usize) -> Vec<Event> {
        let mut seen = Vec::new();
        let mut left = n;
        tokio::time::timeout(PATIENCE, async {
            while let Some(e) = rx.recv().await {
                let done = matches!(e, Event::TurnFinished { .. });
                seen.push(e);
                if done {
                    left -= 1;
                    if left == 0 {
                        break;
                    }
                }
            }
        })
        .await
        .expect("the turns end in time");
        seen
    }

    /// The scripted session, in [`PLANS`]' order (with the search turn when `search`).
    /// Returns every event.
    async fn drive(
        handle: &EngineHandle,
        low: ReasoningLevel,
        search: bool,
        config: &Path,
    ) -> Vec<Event> {
        let (_snap, mut rx) = handle.attach().await.unwrap();
        let mut all = Vec::new();
        let say = |text: &str| {
            handle.send(Op::user(text));
        };
        say("read the four files");
        all.extend(until_turns(&mut rx, 1).await);
        say("again");
        all.extend(until_turns(&mut rx, 1).await);
        // Settings change what is in the prefix mid-epoch (plan-tui-settings 5.5): the
        // session reads them at once and keeps its prefix until its next epoch, which never
        // comes here; web search stays offered for the search turn.
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        std::fs::write(
            config,
            "[ui]\nreasoning = \"off\"\n\n[cache]\ntail_ttl = \"1h\"\nstable_ttl = \"5m\"\n\n\
             [tools]\nweb_search = false\n\n[memory]\nfiles = [\"NONE.md\"]\n\n\
             [skills]\ndisabled = [\"house-style\"]\n\n[context]\nwarn_pct = 60\n",
        )
        .unwrap();
        handle.send(Op::Reconfigure);
        handle.send(Op::SetMode {
            mode: PermissionMode::AcceptEdits,
        });
        say("third");
        all.extend(until_turns(&mut rx, 1).await);
        handle.send(Op::SetReasoning { level: Some(low) });
        say("quickly now");
        all.extend(until_turns(&mut rx, 1).await);
        // The second waits in the queue while the first runs.
        say("five");
        say("six");
        let two = until_turns(&mut rx, 2).await;
        let six: ItemId = two
            .iter()
            .rev()
            .find_map(|e| match e {
                Event::ItemCommitted(i) if i.origin == Origin::User => Some(i.id),
                _ => None,
            })
            .unwrap();
        all.extend(two);
        handle.send(Op::Rewind {
            to: six,
            conversation: true,
            files: false,
        });
        say("seven instead");
        all.extend(until_turns(&mut rx, 1).await);
        handle.send(Op::UserMessage {
            files: Vec::new(),
            text: "what is in this picture?".into(),
            images: vec![image()],
        });
        all.extend(until_turns(&mut rx, 1).await);
        // The steer comes while the slow request runs, and rides on its call's result.
        say("read c");
        handle.send(Op::Steer {
            text: STEER.into(),
            queued: None,
        });
        all.extend(until_turns(&mut rx, 1).await);
        say("use the house style");
        all.extend(until_turns(&mut rx, 1).await);
        if search {
            say("search the web for low");
            all.extend(until_turns(&mut rx, 1).await);
        }
        handle.send(Op::Shutdown);
        all
    }

    fn target(route: Route, base: &str) -> Target {
        let (provider, model, kind): (Arc<dyn low_providers::Provider>, &str, ProviderKind) =
            match route {
                Route::Responses => (
                    Arc::new(low_providers::responses::OpenAiResponses::plan_route(
                        "chatgpt",
                        &format!("{base}/v1"),
                        Arc::new(StaticToken(Secret::new("tok"))),
                    )),
                    "gpt-6-luna",
                    ProviderKind::OpenAiResponses,
                ),
                Route::Anthropic => (
                    Arc::new(low_providers::anthropic::Anthropic::new(
                        "anthropic",
                        Secret::new("sk-ant-test"),
                        Some(base),
                        false,
                    )),
                    "claude-opus-5-5",
                    ProviderKind::Anthropic,
                ),
            };
        Target {
            provider,
            model: model.into(),
            kind,
            label: format!("test/{model}"),
            thinking: None,
            sampling: Default::default(),
            window: 272_000,
            read_tps: None,
            server: None,
            owned_server: None,
            pricing: None,
        }
    }

    /// Run the session on `route`; return what the server saw, the events and the records.
    async fn run(route: Route) -> (Vec<Seen>, Vec<Event>, Vec<low_types::UsageRecord>) {
        let (cwd, home) = project(&format!("{route:?}"));
        let (base, seen) = serve(route).await;
        let target = target(route, &base);
        let mut opts = SessionOptions::new(cwd.clone());
        opts.mode = Some(PermissionMode::Ask);
        let mut cfg = low_core::wiring::engine_config(
            &opts,
            &Config::default(),
            &paths(&home),
            &target,
            None,
        )
        .unwrap();
        cfg.headless = true;
        let (high, low) = match route {
            Route::Responses => (ReasoningLevel::Medium, ReasoningLevel::Low),
            Route::Anthropic => (ReasoningLevel::High, ReasoningLevel::Low),
        };
        cfg.reasoning = Some(high);
        let sink = Arc::new(MemorySink::default());
        let handle = engine::spawn_with(
            cfg,
            Extras {
                usage: Some(sink.clone()),
                ..Default::default()
            },
        );
        let config = paths(&home).config_file();
        let events = drive(&handle, low, route == Route::Anthropic, &config).await;
        handle.closed().await;
        let seen = seen.lock().unwrap().clone();
        let _ = std::fs::remove_dir_all(cwd.parent().unwrap());
        (seen, events, sink.records())
    }

    /// The body without its list and markers.
    fn head_of(route: Route, body: &Value) -> Value {
        let mut v = unmarked(body);
        v.as_object_mut().unwrap().remove(route.list());
        v
    }

    fn list_of(route: Route, body: &Value) -> Vec<Value> {
        unmarked(&body[route.list()]).as_array().unwrap().clone()
    }

    /// The pair checks, the cache share and the records, for either route.
    fn check(route: Route, seen: &[Seen], events: &[Event], records: &[low_types::UsageRecord]) {
        assert_eq!(seen.len(), route.plans().len(), "one request per plan");
        for (n, w) in seen.windows(2).enumerate() {
            let (old, new) = (&w[0].body, &w[1].body);
            // The plan route sends no `configuration_update`: at the effort change only
            // the top-level effort moves (the engine names it a miss, priced).
            let (mut old_head, new_head) = (head_of(route, old), head_of(route, new));
            if route == Route::Responses && n + 1 == EFFORT {
                assert_eq!(old_head["reasoning"]["effort"], "medium");
                assert_eq!(new_head["reasoning"]["effort"], "low");
                old_head["reasoning"]["effort"] = "low".into();
            }
            assert_eq!(
                old_head.to_string(),
                new_head.to_string(),
                "{route:?}: request {} changed outside its {}",
                n + 2,
                route.list()
            );
            let (a, b) = (list_of(route, old), list_of(route, new));
            if n + 1 == REWOUND {
                // Cut back to before turn 6's message, then the new message.
                assert_eq!(a[..a.len() - 1], b[..b.len() - 1], "{route:?}: the rewind");
            } else {
                assert!(b.len() > a.len());
                assert_eq!(
                    a[..],
                    b[..a.len()],
                    "{route:?}: request {} rewrote history",
                    n + 2
                );
            }
        }
        // The cache key is present and the same on every request.
        match route {
            Route::Responses => {
                let key = &seen[0].body["prompt_cache_key"];
                assert!(key.as_str().is_some_and(|k| k.starts_with("low-")));
                assert!(seen.iter().all(|s| s.body["prompt_cache_key"] == *key));
            }
            Route::Anthropic => {
                let top = &seen[0].body["cache_control"];
                assert_eq!(top["type"], "ephemeral");
                for s in seen {
                    assert_eq!(s.body["cache_control"], *top);
                    let system = s.body["system"].as_array().unwrap();
                    assert_eq!(system.len(), 2, "blocks A and B");
                    assert!(system.iter().all(|b| b["cache_control"]["ttl"] == "1h"));
                }
            }
        }
        // The effort change rides in the list, just before the message it applies to
        // (OpenAI: "before the next user message"); the top keeps the epoch's effort.
        let tail =
            &list_of(route, &seen[EFFORT].body)[list_of(route, &seen[EFFORT - 1].body).len()..];
        let at = match route {
            Route::Responses => {
                // The plan route: no update item, the change is at the top.
                assert!(
                    !seen
                        .iter()
                        .any(|s| s.body.to_string().contains("configuration_update"))
                );
                tail.iter()
                    .position(|i| i["role"] == "user")
                    .map(|u| u.wrapping_sub(1))
            }
            Route::Anthropic => {
                assert_eq!(seen[EFFORT].body["output_config"]["effort"], "high");
                tail.iter()
                    .position(|m| m["role"] == "system" && m["output_config"]["effort"] == "low")
            }
        };
        let at = at.unwrap_or_else(|| panic!("no control item in {tail:?}"));
        assert_eq!(tail[at.wrapping_add(1)]["role"], "user", "{tail:?}");
        let new_input = |v: &Value| v.to_string().contains("quickly now");
        assert!(new_input(&tail[at.wrapping_add(1)]), "{tail:?}");
        assert!(
            !tail[..at.wrapping_add(1)].iter().any(new_input),
            "{tail:?}"
        );
        // The image rides with the text of its message (before it, on Anthropic's route;
        // the Responses adapter puts a message's text first).
        let message = list_of(route, &seen[IMAGE].body)
            .last()
            .unwrap()
            .to_string();
        let (img, text) = (
            message.find("iVBORw0KGgo").expect("the image is sent"),
            message.find("what is in this picture?").unwrap(),
        );
        assert!(route == Route::Responses || img < text, "{message}");
        // The steer is on the slow request's results, in the next request.
        let steered = list_of(route, &seen[SLOW + 1].body);
        let steered = steered
            .iter()
            .rev()
            .find(|i| i.to_string().contains(STEER))
            .unwrap_or_else(|| panic!("no steer in {steered:?}"));
        match route {
            // Its own input item, after the call's output.
            Route::Responses => assert_eq!(steered["role"], "user", "{steered}"),
            Route::Anthropic => {
                let content = steered["content"].as_array().unwrap();
                assert_eq!(content[0]["type"], "tool_result", "{steered}");
                assert!(content[1].to_string().contains(STEER), "{steered}");
            }
        }
        // Every result reaches the model with its handle first: the first call of the
        // first turn is #1.1, and the skill's body comes back under its own.
        let body = seen[0].body.to_string();
        assert!(
            body.contains("- house-style: How names are written"),
            "the index"
        );
        let first = Value::from(list_of(route, &seen[1].body)).to_string();
        assert!(first.contains("[#1.1]\\n"), "{first}");
        let loaded = list_of(route, &seen[SKILL + 1].body);
        let loaded = loaded.last().unwrap().to_string();
        assert!(loaded.contains("Names are nouns."), "{loaded}");
        assert!(loaded.contains("[#9.1]\\n"), "{loaded}");
        if route == Route::Anthropic {
            // Web search is offered from the first request, in the same place.
            let tools = seen[0].body["tools"].as_array().unwrap();
            assert_eq!(tools.last().unwrap()["name"], "web_search", "{tools:?}");
            // The paused turn goes again with nothing of the user's: its answer, with
            // the search blocks as the server sent them, is the last message.
            let (paused, next) = (
                list_of(route, &seen[SEARCH].body),
                list_of(route, &seen[SEARCH + 1].body),
            );
            assert_eq!(next.len(), paused.len() + 1);
            let answer = next.last().unwrap();
            assert_eq!(answer["role"], "assistant");
            let blocks = answer["content"].as_array().unwrap();
            assert_eq!(blocks[0]["type"], "server_tool_use");
            assert_eq!(blocks[0]["input"]["query"], "low harness");
            assert_eq!(blocks[1]["type"], "web_search_tool_result");
            assert_eq!(blocks[1]["content"][0]["encrypted_content"], "EC18");
        }
        // What the server wrote reaches the usage events, request by request.
        let told: Vec<Usage> = events
            .iter()
            .filter_map(|e| match e {
                Event::Usage { usage, .. } => Some(usage.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(told.len(), seen.len());
        for (u, s) in told.iter().zip(seen) {
            assert_eq!((u.cache_read, u.cache_write), (s.cached, s.written));
            assert_eq!(u.prompt_total(), s.total);
        }
        assert!(seen[1..].iter().any(|s| s.written > 0));
        // An ideal cache reads more every request, and nothing is a miss, except the plan
        // route's effort change, which re-reads once and is named.
        for (n, w) in seen.windows(2).enumerate() {
            if route == Route::Responses && n + 1 == EFFORT {
                continue;
            }
            assert!(w[1].cached >= w[0].cached, "{route:?}: cache reads shrank");
        }
        for (n, r) in records.iter().enumerate() {
            if route == Route::Responses && n == EFFORT {
                assert!(
                    matches!(r.cache_miss, None | Some(CacheMiss::Effort)),
                    "{r:?}"
                );
            } else {
                assert!(r.cache_miss.is_none(), "{records:?}");
            }
        }
        assert!(
            !records
                .iter()
                .any(|r| r.cache_miss == Some(CacheMiss::Unknown))
        );
        assert!(records[1..].iter().all(|r| r.cache_expect > 0));
        let (cached, total) = seen
            .iter()
            .fold((0, 0), |(c, t), s| (c + s.cached, t + s.total));
        let turns: Vec<u8> = events
            .iter()
            .filter_map(|e| match e {
                Event::TurnFinished { stats, .. } => stats.cached_pct,
                _ => None,
            })
            .collect();
        eprintln!(
            "{route:?}: {} requests, {cached} of {total} prompt tokens cached ({:.1} %); per turn {turns:?} %",
            seen.len(),
            cached as f64 * 100.0 / total as f64
        );
        assert!(
            cached * 100 / total >= 80,
            "the session reads most of its prompt back"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_chatgpt_route_only_ever_appends() {
        let (seen, events, records) = run(Route::Responses).await;
        check(Route::Responses, &seen, &events, &records);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_anthropic_route_only_ever_appends() {
        let (seen, events, records) = run(Route::Anthropic).await;
        check(Route::Anthropic, &seen, &events, &records);
    }

    /// The mock, answering request [`SLOW`] after [`STEER_TIME`] as the scripted server does.
    struct Slowed {
        inner: Arc<MockProvider>,
        sent: Mutex<usize>,
    }

    #[async_trait::async_trait]
    impl low_providers::Provider for Slowed {
        fn id(&self) -> &str {
            "mock"
        }
        fn kind(&self) -> ProviderKind {
            ProviderKind::Mock
        }
        async fn list_models(
            &self,
        ) -> Result<Vec<low_types::ModelInfo>, low_providers::ProviderError> {
            self.inner.list_models().await
        }
        async fn stream(
            &self,
            req: low_providers::ChatRequest,
            cancel: low_providers::CancellationToken,
        ) -> Result<low_providers::EventStream, low_providers::ProviderError> {
            let n = {
                let mut sent = self.sent.lock().unwrap();
                *sent += 1;
                *sent - 1
            };
            if n == SLOW {
                tokio::time::sleep(STEER_TIME).await;
            }
            self.inner.stream(req, cancel).await
        }
        fn cache_profile(&self) -> low_providers::CacheProfile {
            self.inner.cache_profile()
        }
    }

    /// The Chat Completions builder on the same session, through the mock: the messages
    /// only grow, and the top changes only where the effort changed in place (a route
    /// without control messages reads the conversation again there, priced and named).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_chat_completions_builder_only_ever_appends() {
        let (cwd, home) = project("chat");
        let replies = PLANS[..SEARCH].iter().enumerate().map(|(k, p)| match p {
            Plan::Calls(_, files) => MockReply {
                blocks: files
                    .iter()
                    .enumerate()
                    .map(|(i, f)| {
                        let (name, args) = call_of(f);
                        low_types::ContentBlock::ToolUse {
                            id: format!("call_{k}_{i}"),
                            name: name.into(),
                            raw: Some(args.to_string()),
                            input: args,
                        }
                    })
                    .collect(),
                stop: low_types::StopReason::ToolUse,
            },
            Plan::Text(t) => MockReply::text(*t),
            Plan::Search => unreachable!("only Anthropic's session searches"),
        });
        let mock = Arc::new(MockProvider::new(replies.collect::<Vec<_>>()));
        let target = Target {
            provider: Arc::new(Slowed {
                inner: mock.clone(),
                sent: Mutex::new(0),
            }),
            model: "gpt-5.5".into(),
            kind: ProviderKind::OpenAiCompat,
            label: "openrouter/gpt-5.5".into(),
            thinking: None,
            sampling: Default::default(),
            window: 128_000,
            read_tps: None,
            server: None,
            owned_server: None,
            pricing: None,
        };
        let mut opts = SessionOptions::new(cwd.clone());
        opts.mode = Some(PermissionMode::Ask);
        let mut cfg = low_core::wiring::engine_config(
            &opts,
            &Config::default(),
            &paths(&home),
            &target,
            None,
        )
        .unwrap();
        cfg.headless = true;
        cfg.reasoning = Some(ReasoningLevel::Medium);
        let handle = engine::spawn(cfg);
        drive(
            &handle,
            ReasoningLevel::Low,
            false,
            &paths(&home).config_file(),
        )
        .await;
        handle.closed().await;
        let bodies: Vec<Value> = mock
            .requests
            .lock()
            .unwrap()
            .iter()
            .map(|r| openai_chat::build_body(r, Dialect::OpenRouter))
            .collect();
        assert_eq!(bodies.len(), SEARCH);
        for (n, w) in bodies.windows(2).enumerate() {
            let (a, b) = (
                list_of(Route::Anthropic, &w[0]),
                list_of(Route::Anthropic, &w[1]),
            );
            if n + 1 == REWOUND {
                assert_eq!(a[..a.len() - 1], b[..b.len() - 1]);
            } else {
                assert_eq!(a[..], b[..a.len()], "request {} rewrote history", n + 2);
            }
            let (mut x, mut y) = (
                head_of(Route::Anthropic, &w[0]),
                head_of(Route::Anthropic, &w[1]),
            );
            if n + 1 == EFFORT {
                assert_ne!(
                    x["reasoning"], y["reasoning"],
                    "the effort changes in place"
                );
                x.as_object_mut().unwrap().remove("reasoning");
                y.as_object_mut().unwrap().remove("reasoning");
            }
            assert_eq!(x, y, "request {} changed outside its messages", n + 2);
        }
        let _ = std::fs::remove_dir_all(cwd.parent().unwrap());
    }
}

/// Attached files (plan-attachments 5.2, 10 "Byte stability"): a session with files in
/// turns 2 and 4 and tool calls between, through the mock. On all three body builders
/// (Anthropic, Responses, Chat Completions) request n, without its cache markers, is a
/// prefix of request n + 1; expanding the transcript twice gives the same bytes; the
/// session resumed with a new store sends the same bytes; and a fork's first request
/// equals its parent's up to the fork.
#[path = "support/fake_readers.rs"]
mod fake;

mod files {
    use super::fake::{Fake, pdf, png};
    use low_core::attach::{StageOpts, Store};
    use low_core::config::{AttachConfig, Config, Paths};
    use low_core::engine::{self, EngineHandle, Extras};
    use low_core::session;
    use low_core::wiring::{SessionOptions, Target};
    use low_providers::mock::{MockProvider, MockReply};
    use low_providers::openai_chat::{self, Dialect};
    use low_providers::{CacheProfile, CancellationToken, ChatRequest, EventStream, Provider};
    use low_types::{
        BlobId, ContentBlock, Event, FileSend, ImageTokens, InputLimits, Op, Origin,
        PermissionMode, ProviderKind, Route,
    };
    use serde_json::{Map, Value, json};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::mpsc;

    const PATIENCE: Duration = Duration::from_secs(30);

    struct Takes {
        inner: Arc<MockProvider>,
    }

    fn limits() -> InputLimits {
        InputLimits {
            route: Route::Anthropic,
            vision: true,
            pdf: true,
            image_types: vec!["image/png".into(), "image/jpeg".into()],
            image_edge: 1_568,
            image_max_bytes: 5 * 1024 * 1024,
            image_tokens: ImageTokens::Patch {
                px: 28,
                max_tokens: 1_568,
                times_1000: 1_000,
            },
            max_images: 100,
            pdf_max_pages: 100,
            pdf_max_bytes: 32 * 1024 * 1024,
            pdf_page_tokens: 1_568,
            pdf_detail: false,
            files_room: None,
        }
    }

    #[async_trait::async_trait]
    impl Provider for Takes {
        fn id(&self) -> &str {
            "mock"
        }
        fn kind(&self) -> ProviderKind {
            ProviderKind::Mock
        }
        async fn list_models(
            &self,
        ) -> Result<Vec<low_types::ModelInfo>, low_providers::ProviderError> {
            self.inner.list_models().await
        }
        async fn stream(
            &self,
            req: ChatRequest,
            cancel: CancellationToken,
        ) -> Result<EventStream, low_providers::ProviderError> {
            self.inner.stream(req, cancel).await
        }
        fn cache_profile(&self) -> CacheProfile {
            self.inner.cache_profile()
        }
        fn input_limits(&self, _: &str, _: Option<&low_types::Capabilities>) -> InputLimits {
            limits()
        }
    }

    struct Dirs {
        root: PathBuf,
        cwd: PathBuf,
        paths: Paths,
    }

    impl Drop for Dirs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn dirs() -> Dirs {
        let root = std::env::temp_dir().join(format!(
            "low-cache-files-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        let cwd = root.join("proj");
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::write(cwd.join("a.txt"), "alpha\n").unwrap();
        std::fs::write(cwd.join("r.pdf"), pdf(&["one", "two"])).unwrap();
        std::fs::write(cwd.join("shot.png"), png(2_000, 1_000, 4_000, 7)).unwrap();
        std::fs::write(cwd.join("notes.md"), "# Notes\nbravo\n").unwrap();
        let home = root.join("home");
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| home.clone()), None);
        Dirs { root, cwd, paths }
    }

    fn start(
        d: &Dirs,
        mock: Arc<MockProvider>,
        store: Arc<Store>,
        resume: Option<session::LoadedSession>,
    ) -> EngineHandle {
        let target = Target {
            provider: Arc::new(Takes { inner: mock }),
            model: "mock-model".into(),
            kind: ProviderKind::Mock,
            label: "mock/mock-model".into(),
            thinking: None,
            sampling: Default::default(),
            window: 200_000,
            read_tps: None,
            server: None,
            owned_server: None,
            pricing: None,
        };
        let mut opts = SessionOptions::new(d.cwd.clone());
        opts.mode = Some(PermissionMode::Ask);
        let mut cfg =
            low_core::wiring::engine_config(&opts, &Config::default(), &d.paths, &target, resume)
                .unwrap();
        cfg.headless = true;
        engine::spawn_with(
            cfg,
            Extras {
                files: Some(store),
                ..Default::default()
            },
        )
    }

    async fn turn(rx: &mut mpsc::UnboundedReceiver<Event>) {
        tokio::time::timeout(PATIENCE, async {
            while let Some(e) = rx.recv().await {
                if matches!(e, Event::TurnFinished { .. }) {
                    return;
                }
            }
        })
        .await
        .expect("the turn ends in time");
    }

    async fn staged(store: &Store, d: &Dirs, name: &str) -> BlobId {
        store
            .stage(&d.cwd.join(name), StageOpts::default(), &|_| {})
            .await
            .unwrap()
            .blob
    }

    fn unmarked(v: &Value) -> Value {
        match v {
            Value::Object(m) => Value::Object(
                m.iter()
                    .filter(|(k, _)| *k != "cache_control" && *k != "prompt_cache_breakpoint")
                    .map(|(k, v)| (k.clone(), unmarked(v)))
                    .collect::<Map<_, _>>(),
            ),
            Value::Array(a) => Value::Array(a.iter().map(unmarked).collect()),
            other => other.clone(),
        }
    }

    /// The three builders' bodies of `req`, each with the name of its growing list.
    fn bodies(req: &ChatRequest) -> [(&'static str, &'static str, Value); 3] {
        [
            (
                "anthropic",
                "messages",
                low_providers::anthropic::build_body(req, false),
            ),
            (
                "responses",
                "input",
                low_providers::responses::build_body(
                    req,
                    &low_providers::responses::BodyOptions::default(),
                ),
            ),
            (
                "chat completions",
                "messages",
                openai_chat::build_body(req, Dialect::OpenAi),
            ),
        ]
    }

    fn split(list: &str, body: &Value) -> (Value, Vec<Value>) {
        let mut head = unmarked(body);
        let items = head
            .as_object_mut()
            .unwrap()
            .remove(list)
            .unwrap_or(json!([]));
        (head, items.as_array().unwrap().clone())
    }

    fn has_media(req: &ChatRequest) -> bool {
        req.messages
            .iter()
            .flat_map(|m| &m.content)
            .any(|b| matches!(b, ContentBlock::Media { .. }))
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn files_only_ever_append_and_send_the_same_bytes_after_a_restart_and_a_fork() {
        let d = dirs();
        let fake = Fake::new();
        let store = Store::open_with(&d.paths, &AttachConfig::default(), fake.clone());
        let (report, shot, notes) = (
            staged(&store, &d, "r.pdf").await,
            staged(&store, &d, "shot.png").await,
            staged(&store, &d, "notes.md").await,
        );
        let read = || MockReply::tool("c", "read", json!({"path": "a.txt"}));
        let mock = Arc::new(MockProvider::new([
            MockReply::text("one"),
            read(),
            MockReply::text("two"),
            MockReply::text("three"),
            read(),
            MockReply::text("four"),
        ]));
        let handle = start(&d, mock.clone(), store.clone(), None);
        let (snap, mut rx) = handle.attach().await.unwrap();
        let with = |text: &str, files: Vec<BlobId>| Op::UserMessage {
            text: text.into(),
            images: Vec::new(),
            files: files.into_iter().map(FileSend::auto).collect(),
        };
        handle.send(Op::user("hello"));
        turn(&mut rx).await;
        handle.send(with("read these", vec![report, shot]));
        turn(&mut rx).await;
        handle.send(Op::user("more"));
        turn(&mut rx).await;
        handle.send(with("and this", vec![notes]));
        turn(&mut rx).await;
        handle.send(Op::Shutdown);
        handle.closed().await;
        let reqs = mock.requests.lock().unwrap().clone();
        assert_eq!(reqs.len(), 6);
        assert!(!has_media(&reqs[0]) && has_media(&reqs[1]));

        // Every builder: the head never changes, the list only grows.
        for w in reqs.windows(2) {
            for ((name, list, a), (_, _, b)) in bodies(&w[0]).into_iter().zip(bodies(&w[1])) {
                let ((ha, la), (hb, lb)) = (split(list, &a), split(list, &b));
                assert_eq!(ha, hb, "{name}: the body changed outside its {list}");
                assert!(lb.len() > la.len(), "{name}");
                assert_eq!(la[..], lb[..la.len()], "{name}: a request rewrote history");
            }
        }

        // BP4 (plan-attachments 5.4): on the newest message with a file once a later
        // message follows it, at the stable lifetime; never with the tail's on the last.
        let marks = |req: &ChatRequest| -> Vec<(usize, Value)> {
            let body = low_providers::anthropic::build_body(req, false);
            let msgs = body["messages"].as_array().unwrap().clone();
            let last = msgs.len() - 1;
            msgs.iter()
                .enumerate()
                .filter(|(i, _)| *i < last)
                .filter_map(|(i, m)| {
                    let c = m["content"]
                        .as_array()?
                        .last()?
                        .get("cache_control")?
                        .clone();
                    Some((i, c))
                })
                .collect()
        };
        assert!(
            marks(&reqs[1]).is_empty(),
            "the file's own request has the tail's marker"
        );
        for req in &reqs[2..] {
            let m = marks(req);
            assert_eq!(m.len(), 1, "{m:?}");
            assert_eq!(m[0].0, 2, "on turn 2's message, the newest with a file");
            assert_eq!(m[0].1["ttl"], "1h");
        }

        // Expanding the saved transcript twice gives the same bytes, and the bytes sent.
        let log = d
            .paths
            .sessions_dir()
            .join(engine::project_key(&d.cwd))
            .join(format!("{}.jsonl", snap.session.id.0));
        let loaded = session::load(&log).unwrap();
        let model = "mock-model";
        let once = low_core::attach::expand(&loaded.items, &limits(), model, &store).await;
        let twice = low_core::attach::expand(&loaded.items, &limits(), model, &store).await;
        assert_eq!(once, twice);
        let last = &reqs[5].messages;
        assert_eq!(
            serde_json::to_string(&once[..last.len()]).unwrap(),
            serde_json::to_string(&last[..]).unwrap()
        );

        // A restart, with a new store over the same folder: the same bytes.
        let fake2 = Fake::new();
        let store2 = Store::open_with(&d.paths, &AttachConfig::default(), fake2.clone());
        let mock2 = Arc::new(MockProvider::new([MockReply::text("five")]));
        let handle = start(&d, mock2.clone(), store2.clone(), Some(loaded.clone()));
        let (_, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("five"));
        turn(&mut rx).await;
        handle.send(Op::Shutdown);
        handle.closed().await;
        let resumed = mock2.requests.lock().unwrap()[0].clone();
        for ((name, list, a), (_, _, b)) in bodies(&reqs[5]).into_iter().zip(bodies(&resumed)) {
            let ((ha, la), (hb, lb)) = (split(list, &a), split(list, &b));
            assert_eq!(ha, hb, "{name}: after a restart");
            assert_eq!(la[..], lb[..la.len()], "{name}: after a restart");
        }
        assert_eq!(fake2.jobs(), 0, "no form made again");

        // A fork after turn 2's answer: its first request is the parent's up to there.
        let answer = loaded
            .items
            .iter()
            .rfind(|i| i.turn == 2 && i.origin == Origin::Assistant)
            .unwrap()
            .id;
        let meta = low_core::fork::fork_log(&log, Some(answer)).unwrap();
        let fork = session::load(&log.with_file_name(format!("{}.jsonl", meta.id.0))).unwrap();
        let mock3 = Arc::new(MockProvider::new([MockReply::text("forked")]));
        let handle = start(&d, mock3.clone(), store2, Some(fork));
        let (_, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("more"));
        turn(&mut rx).await;
        handle.send(Op::Shutdown);
        handle.closed().await;
        let forked = mock3.requests.lock().unwrap()[0].clone();
        // reqs[3] is the parent's request for "more", right after turn 2's answer; the
        // fork's new message also carries the note that the session was resumed.
        let (parent, n) = (&reqs[3].messages, reqs[3].messages.len());
        assert_eq!(forked.messages.len(), n);
        assert_eq!(
            serde_json::to_string(&forked.messages[..n - 1]).unwrap(),
            serde_json::to_string(&parent[..n - 1]).unwrap(),
            "the fork reads its parent's cache"
        );
        assert_eq!(forked.messages[n - 1].content[0], parent[n - 1].content[0]);
    }
}

/// A batch of sub-agents (plan-parallel-agents 2.3, 6.1 "Cache prefix"): an answer with
/// three `task` calls whose sub-agents finish in reverse order, then in order, then one at a
/// time. The parent's requests only ever append, and its request after the batch is the
/// same bytes on all three body builders whatever finished first; each sub-agent's own
/// requests keep one cache key of their own and extend their own prefix; the tool list is
/// the same bytes for `parallel = 1` and `parallel = 4`.
#[path = "support/subagents.rs"]
mod subagents;

mod tasks {
    use super::subagents::{Scripted, Step, by_task};
    use low_core::config::{Config, Paths, SamplingProfiles};
    use low_core::engine::{EngineConfig, spawn};
    use low_core::permissions::AutoBasis;
    use low_providers::ChatRequest;
    use low_providers::mock::{MockProvider, MockReply};
    use low_providers::openai_chat::{self, Dialect};
    use low_types::{ContentBlock, Event, ModelRef, Op, PermissionMode, ProviderKind, StopReason};
    use serde_json::{Map, Value, json};
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Duration;

    const PATIENCE: Duration = Duration::from_secs(30);
    const JOBS: [(&str, &str); 3] = [("t1", "Job one"), ("t2", "Job two"), ("t3", "Job three")];

    fn config(provider: Arc<dyn low_providers::Provider>, cwd: &Path, home: &Path) -> EngineConfig {
        let home = home.to_path_buf();
        EngineConfig {
            profile: Default::default(),
            skills: Vec::new(),
            kind: ProviderKind::Mock,
            provider,
            model: "mock-model".into(),
            model_ref: ModelRef::new("mock", "mock-model"),
            window: 128_000,
            max_output: 1024,
            thinking: None,
            sampling: SamplingProfiles::default(),
            reasoning: None,
            mode: PermissionMode::Ask,
            auto_allowed: false,
            auto_basis: AutoBasis::None,
            allow_all_acked: Default::default(),
            trusted: false,
            cwd: cwd.to_path_buf(),
            config: Config::default(),
            paths: Paths::from_env(move |k| (k == "LOW_HOME").then(|| home.clone()), None),
            headless: true,
            max_steps: 10,
            read_tps: None,
            strict_history: false,
            system_extra: None,
            server: None,
            resume: None,
            pricing: None,
            sandbox_roots: Vec::new(),
        }
    }

    /// What one run sent: the parent's requests, each sub-agent's, and the order the
    /// `task` calls finished in.
    struct Sent {
        parent: Vec<ChatRequest>,
        children: Vec<Vec<ChatRequest>>,
        finished: Vec<String>,
    }

    /// One session in `cwd` whose sub-agents report after `delays` (ms, in call order).
    async fn run(cwd: &Path, delays: [u64; 3], parallel: u32) -> Sent {
        let home = cwd
            .parent()
            .unwrap()
            .join(format!("home-{}", fastrand::u32(..)));
        let parent = Arc::new(MockProvider::new([
            MockReply {
                blocks: JOBS
                    .iter()
                    .map(|(id, job)| ContentBlock::ToolUse {
                        id: (*id).into(),
                        name: "task".into(),
                        raw: None,
                        input: json!({"description": job, "prompt": format!("{job}: read a.txt, then report.")}),
                    })
                    .collect(),
                stop: StopReason::ToolUse,
            },
            MockReply::text("All three reported."),
        ]));
        let children: Vec<Arc<Scripted>> = JOBS
            .iter()
            .zip(delays)
            .map(|((id, _), ms)| {
                Scripted::new([
                    Step::Reply(MockReply::tool(
                        &format!("{id}-read"),
                        "read",
                        json!({"path": "a.txt"}),
                    )),
                    Step::After(
                        Duration::from_millis(ms),
                        MockReply::text(format!("Report of {id}: a.txt:1 says alpha.")),
                    ),
                ])
            })
            .collect();
        let model = by_task(
            parent.clone(),
            JOBS.iter()
                .zip(&children)
                .map(|((_, job), c)| (*job, c.clone() as Arc<dyn low_providers::Provider>))
                .collect(),
        );
        let mut cfg = config(model, cwd, &home);
        cfg.config.agents.parallel = parallel;
        let handle = spawn(cfg);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("Look at a.txt three ways"));
        let mut finished = Vec::new();
        tokio::time::timeout(PATIENCE, async {
            while let Some(e) = rx.recv().await {
                match e {
                    Event::ToolFinished { call, .. } => finished.push(call),
                    Event::TurnFinished { .. } => return,
                    _ => {}
                }
            }
        })
        .await
        .expect("the turn ended");
        handle.send(Op::Shutdown);
        handle.closed().await;
        let parent = parent.requests.lock().unwrap().clone();
        let children = children
            .iter()
            .map(|c| c.requests.lock().unwrap().clone())
            .collect();
        Sent {
            parent,
            children,
            finished,
        }
    }

    /// `v` without what names the session: its cache key, and the cache markers.
    fn unkeyed(v: &Value) -> Value {
        match v {
            Value::Object(m) => Value::Object(
                m.iter()
                    .filter(|(k, _)| {
                        !matches!(
                            k.as_str(),
                            "prompt_cache_key" | "cache_control" | "prompt_cache_breakpoint"
                        )
                    })
                    .map(|(k, v)| (k.clone(), unkeyed(v)))
                    .collect::<Map<_, _>>(),
            ),
            Value::Array(a) => Value::Array(a.iter().map(unkeyed).collect()),
            other => other.clone(),
        }
    }

    /// The three builders' bodies of `req`, as the bytes they send (keys left out).
    fn bodies(req: &ChatRequest) -> [String; 3] {
        [
            low_providers::anthropic::build_body(req, false),
            low_providers::responses::build_body(
                req,
                &low_providers::responses::BodyOptions::default(),
            ),
            openai_chat::build_body(req, Dialect::OpenAi),
        ]
        .map(|b| serde_json::to_string(&unkeyed(&b)).unwrap())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_batchs_results_are_the_same_bytes_whatever_finished_first() {
        let root = std::env::temp_dir().join(format!(
            "low-cache-prefix-tasks-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        let cwd = root.join("proj");
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::write(cwd.join("a.txt"), "alpha\n").unwrap();

        let reverse = run(&cwd, [400, 200, 0], 4).await;
        let in_order = run(&cwd, [0, 200, 400], 4).await;
        let one_at_a_time = run(&cwd, [0, 0, 0], 1).await;
        assert_eq!(reverse.finished, ["t3", "t2", "t1"]);
        assert_eq!(in_order.finished, ["t1", "t2", "t3"]);
        assert_eq!(one_at_a_time.finished, ["t1", "t2", "t3"]);

        for sent in [&reverse, &in_order, &one_at_a_time] {
            // The parent only ever appends, with one cache key.
            let p = &sent.parent;
            assert_eq!(p.len(), 2);
            assert_eq!(p[0].messages[..], p[1].messages[..p[0].messages.len()]);
            assert_eq!(p[0].cache_key, p[1].cache_key);
            assert!(p[0].cache_key.is_some());
            // Each sub-agent: its own key, kept, and its own prefix, extended.
            let mut keys = Vec::new();
            for c in &sent.children {
                assert_eq!(c.len(), 2, "a read, then the report");
                assert_eq!(c[0].messages[..], c[1].messages[..c[0].messages.len()]);
                assert_eq!(c[0].cache_key, c[1].cache_key);
                assert_ne!(c[0].cache_key, p[0].cache_key, "not the parent's");
                keys.push(c[0].cache_key.clone());
            }
            keys.dedup();
            assert_eq!(keys.len(), 3, "one key each");
        }
        // The request after the batch: the same bytes whatever finished first, and one at
        // a time.
        let after = bodies(&reverse.parent[1]);
        assert_eq!(after, bodies(&in_order.parent[1]));
        assert_eq!(after, bodies(&one_at_a_time.parent[1]));
        // The tool list does not depend on how many run at once.
        let tools = |s: &Sent| serde_json::to_string(&s.parent[0].tools[..]).unwrap();
        assert_eq!(tools(&reverse), tools(&one_at_a_time));
        assert!(tools(&reverse).contains("call `task` several times in the same step"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
