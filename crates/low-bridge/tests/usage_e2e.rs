//! The usage history's end-to-end gate (plan section 7.4): a mock session whose turn runs a
//! sub-agent, then a `/compact`, then a second turn, through the real host; then its
//! records in the ledger; then `usage.summary` and `usage.records` over the protocol. The
//! summary's session row and total equal the session's `SessionStats`, and the sum of its
//! records in the ledger. The mock model only: no network, no local server.

mod common;

use common::{Client, Home};
use low_bridge::MockScript;
use low_bridge::mock::MockReply;
use low_core::usage::ledger::read_ledger;
use low_types::{SessionStats, Usage, UsageKind, UsageRecord};
use serde_json::{Value, json};

/// Every record in the home's ledgers, in the order they were written.
fn ledger(home: &Home) -> Vec<UsageRecord> {
    let dir = home.paths.usage_dir();
    let mut months: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            let name = p.file_name().unwrap().to_string_lossy();
            // `2026-11.jsonl`, not the price journal.
            name.ends_with(".jsonl") && name.as_bytes()[0].is_ascii_digit()
        })
        .collect();
    months.sort();
    let mut out = Vec::new();
    for m in months {
        let (records, skipped) = read_ledger(&m).unwrap();
        assert_eq!(skipped, 0, "{}", m.display());
        out.extend(records);
    }
    out
}

fn sum(records: &[UsageRecord]) -> (u32, Usage, u64) {
    let mut usage = Usage::default();
    let mut requests = 0;
    let mut retries = 0;
    for r in records {
        usage.add(&r.usage);
        requests += r.requests;
        retries += u64::from(r.retries);
    }
    (requests, usage, retries)
}

fn usage_of(v: &Value) -> Usage {
    serde_json::from_value(v["usage"].clone()).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_with_a_sub_agent_and_a_compaction_sums_to_its_usage_summary() {
    let home = Home::new("usage-e2e");
    // The replies in the order the session's requests take them.
    let script = MockScript::replies([
        // Turn 1: the parent hands a job to a sub-agent,
        MockReply::tool(
            "task",
            json!({"description": "Find the parser", "prompt": "Where is the parser? Name the file."}),
        ),
        // which answers with its report in one request of its own,
        MockReply::text("Report: the parser is in src/parse.rs, from line 12."),
        // and the parent answers.
        MockReply::text("The parser is in src/parse.rs."),
        // `/compact`: the summary.
        MockReply::text(
            "The user asked where the parser is; a sub-agent found it in src/parse.rs at line 12.",
        ),
        // Turn 2, on the new epoch.
        MockReply::text("Yes: src/parse.rs, line 12."),
    ]);
    let mut c = Client::start(&home, script);
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("work")).await;
    let mut m = c.attach(&id, 200).await;
    let idle_after = |turns: u32| {
        move |m: &common::Mirror| {
            let s = &m.state.status;
            !s.busy && !s.compacting && s.stats.turns == turns
        }
    };

    c.ok(
        "session.send",
        json!({"id": id, "text": "Where is the parser?"}),
    )
    .await;
    c.follow(&mut m, idle_after(1)).await;
    let after_turn = m.state.status.stats.requests;
    assert_eq!(
        after_turn, 3,
        "two of the parent's requests, one of the sub-agent's"
    );

    c.ok("session.send", json!({"id": id, "text": "/compact"}))
        .await;
    c.follow(&mut m, |m| {
        let s = &m.state.status;
        !s.busy && !s.compacting && s.stats.requests == after_turn + 1
    })
    .await;

    c.ok(
        "session.send",
        json!({"id": id, "text": "Is that the right file?"}),
    )
    .await;
    c.follow(&mut m, idle_after(2)).await;
    let stats: SessionStats = m.state.status.stats.clone();
    assert_eq!(stats.requests, 5);
    assert!(stats.usage.prompt_total() > 0 && stats.usage.output > 0);
    assert_eq!(m.state.status.billing, Some(low_types::Billing::Local));

    // The ledger: every request once, the sub-agent's under its own session naming the
    // parent, the compaction outside any turn.
    let all = ledger(&home);
    let mine: Vec<UsageRecord> = all
        .iter()
        .filter(|r| r.root_session().map(|s| s.0.as_str()) == Some(id.as_str()))
        .cloned()
        .collect();
    assert_eq!(mine.len(), all.len(), "only this session recorded: {all:?}");
    let kinds: Vec<UsageKind> = mine.iter().map(|r| r.kind).collect();
    assert_eq!(
        kinds,
        [
            UsageKind::Turn,
            UsageKind::SubAgent,
            UsageKind::Turn,
            UsageKind::Compaction,
            UsageKind::Turn
        ],
        "{mine:#?}"
    );
    let child = &mine[1];
    assert_eq!(
        child.parent.as_ref().map(|p| p.0.as_str()),
        Some(id.as_str())
    );
    assert_ne!(child.session, child.parent);
    assert_eq!(mine[3].turn, None, "`/compact` runs outside a turn");
    assert_eq!(
        mine.iter()
            .filter(|r| r.session == mine[0].session)
            .map(|r| r.seq)
            .collect::<Vec<_>>(),
        [1, 2, 3, 4],
        "the parent's own requests, numbered in order"
    );
    let (requests, usage, retries) = sum(&mine);
    assert_eq!(requests, stats.requests);
    assert_eq!(usage, stats.usage, "the records sum to the session's stats");
    assert!(mine.iter().all(|r| r.cost_usd.is_none() && !r.unpriced()));

    // Over the protocol: the session's row and the total are the same figures.
    let summary = c
        .ok("usage.summary", json!({"range": "all", "group": "session"}))
        .await;
    let rows = summary["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{summary}");
    let row = &rows[0];
    assert_eq!(row["key"], id.as_str());
    assert_eq!(row["has_log"], true);
    for t in [row, &summary["total"]] {
        assert_eq!(
            t["requests"].as_u64(),
            Some(u64::from(stats.requests)),
            "{t}"
        );
        assert_eq!(usage_of(t), stats.usage, "{t}");
        assert_eq!(t["retries"].as_u64(), Some(retries), "{t}");
        assert_eq!(
            t["wall_ms"].as_u64(),
            Some(mine.iter().map(|r| r.wall_ms).sum::<u64>()),
            "{t}"
        );
        // A mock costs nothing and needs no price.
        for k in ["cost_usd", "unpriced", "approx", "partial"] {
            assert!(t.get(k).is_none(), "{k} in {t}");
        }
    }
    assert_eq!(summary["billing"].as_array().unwrap().len(), 1);
    assert_eq!(summary["billing"][0]["billing"], "local");
    assert_eq!(usage_of(&summary["billing"][0]), stats.usage);
    let series: Vec<&Value> = summary["series"].as_array().unwrap().iter().collect();
    let mut by_day = Usage::default();
    for p in &series {
        by_day.add(&usage_of(p));
    }
    assert_eq!(by_day, stats.usage, "the chart's bars hold the same tokens");

    // By kind, the sub-agent's and the compaction's requests are their own rows.
    let kinds = c
        .ok("usage.summary", json!({"range": "all", "group": "kind"}))
        .await;
    let count = |k: &str| {
        kinds["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["key"] == k)
            .and_then(|r| r["requests"].as_u64())
    };
    assert_eq!(
        (count("turn"), count("sub_agent"), count("compaction")),
        (Some(3), Some(1), Some(1)),
        "{kinds}"
    );

    // The drill-down lists the ledger's records, newest first, with the same row.
    let page = c
        .ok("usage.records", json!({"session": id, "limit": 100}))
        .await;
    assert_eq!(page["more"], false);
    let mut listed: Vec<UsageRecord> = serde_json::from_value(page["records"].clone()).unwrap();
    listed.reverse();
    assert_eq!(listed, mine);
    assert_eq!(page["session"]["requests"], row["requests"]);
    assert_eq!(usage_of(&page["session"]), stats.usage);

    c.shutdown().await;
}
