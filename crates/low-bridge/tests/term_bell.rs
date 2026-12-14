//! The bell is never frame content (plan-windows-shell 2.6): with `[ui] bell = "always"`,
//! a turn in the app's terminal view that waits on an approval and then ends sends no BEL
//! and no escape sequence through `term.frame` (or anything else the host writes). `low`
//! in a real terminal rings by writing to that terminal (`low_tui::bell`); the host draws
//! a `TuiSession` into a grid and never runs it.

mod common;

use common::{Client, Got, Home, PATIENCE};
use low_bridge::MockScript;
use low_bridge::mock::MockReply;
use low_bridge::wire::TermFrame;
use serde_json::{Value, json};

/// Every string in `v` (keys too), for a search through a whole message.
fn strings<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    match v {
        Value::String(s) => out.push(s),
        Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
        Value::Object(o) => {
            for (k, x) in o {
                out.push(k);
                strings(x, out);
            }
        }
        _ => {}
    }
}

/// The rows a frame sends, each with its runs at their columns (the text here is ASCII).
fn frame_text(g: &Got) -> String {
    let f: TermFrame = serde_json::from_value(g.msg["params"].clone()).unwrap();
    f.lines
        .iter()
        .map(|l| {
            let mut row = vec![' '; usize::from(f.cols)];
            for r in &l.runs {
                for (i, ch) in r.t.chars().enumerate() {
                    if let Some(cell) = row.get_mut(usize::from(r.x) + i) {
                        *cell = ch;
                    }
                }
            }
            row.into_iter().collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

async fn until_frame_shows(c: &mut Client, what: &str) {
    let deadline = tokio::time::Instant::now() + PATIENCE;
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        let got = c
            .wait_for(left, |g| g.method() == Some("term.frame"))
            .await
            .unwrap_or_else(|| panic!("no frame showed {what:?}"));
        if frame_text(&got).contains(what) {
            return;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_terminal_view_never_sends_the_bell() {
    let home = Home::new("term-bell");
    let config = home.paths.config.join("config.toml");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(&config, "[ui]\nbell = \"always\"\n").unwrap();
    let script = MockScript::replies([
        MockReply::tool("bash", json!({"command": "make bell-test"})),
        MockReply::text("All done here."),
    ]);
    let mut c = Client::start(&home, script);
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("proj")).await;
    c.ok("term.open", json!({"id": id, "cols": 120, "rows": 30}))
        .await;
    c.ok(
        "term.input",
        json!({"id": id, "paste": "Run the bell test"}),
    )
    .await;
    c.ok(
        "term.input",
        json!({"id": id, "key": {"code": "enter", "mods": []}}),
    )
    .await;
    // The approval waits: `always` would ring here in a real terminal. Denied, so
    // nothing runs; the turn then ends.
    until_frame_shows(&mut c, "[y] once").await;
    c.ok(
        "term.input",
        json!({"id": id, "key": {"code": "char", "ch": "n", "mods": []}}),
    )
    .await;
    until_frame_shows(&mut c, "All done here.").await;
    c.drain(std::time::Duration::from_millis(200)).await;

    let mut texts = Vec::new();
    for g in &c.log {
        strings(&g.msg, &mut texts);
    }
    assert!(c.log.iter().any(|g| g.method() == Some("term.frame")));
    for t in texts {
        assert!(
            !t.contains('\u{7}') && !t.contains('\u{1b}'),
            "the host wrote a control sequence: {t:?}"
        );
    }
    c.shutdown().await;
}
