//! A long saved session, built the same every time: what the history tests of every
//! interface and the apps' `history` self-test case scroll through and measure. Always
//! built (unlike [`crate::fixtures`]), so the shipped apps can run that case.

use low_types::{
    ContentBlock, ItemId, Message, ModelRef, Origin, PermissionMode, Role, SessionId, SessionInfo,
    SessionStats, Snapshot, TranscriptItem,
};
use serde_json::json;

/// A long saved session, the same every time, for measuring replay and for every
/// interface's history tests (the plan for seamless history, section 1). Each of its
/// `turns` turns is a user message; an answer with reasoning, one sentence and three tool
/// calls (`read`, `grep`, `bash`); their three results of 60 lines each, after the handle
/// line the model reads; and a final answer of about 1 KB of markdown with a code block
/// and a table. Seven cells a turn: `long_session(715)` is R5K (5,005 cells) and
/// `long_session(1430)` is R10K.
pub fn long_session(turns: usize) -> Snapshot {
    use low_types::{Handle, ProviderKind, ResultPart};
    let mut items = Vec::with_capacity(turns * 4);
    let mut push = |turn: u32, origin: Origin, message: Message| {
        let id = ItemId(items.len() as u64 + 1);
        items.push(TranscriptItem {
            id,
            epoch: 0,
            turn,
            origin,
            message,
            tokens: Default::default(),
            shown: Default::default(),
        });
    };
    for t in 1..=turns {
        let turn = u32::try_from(t).unwrap_or(u32::MAX);
        let m = t % 37;
        push(
            turn,
            Origin::User,
            Message::user_text(format!(
                "Turn {t}: the parser in src/m{m}/mod.rs rejects nested groups. Find why and \
                 fix it."
            )),
        );
        let calls = [
            ("read", json!({"path": format!("src/m{m}/mod.rs")})),
            ("grep", json!({"pattern": "parse_group", "path": "src"})),
            (
                "bash",
                json!({"command": format!("cargo test m{m}::groups")}),
            ),
        ];
        let mut answer = vec![
            ContentBlock::Thinking {
                text: format!(
                    "The failure is in turn {t}'s module, m{m}. Nested groups go through \
                     parse_group twice, so the depth it passes down matters. Read the module \
                     first, then find every caller, then run its tests to see the failure."
                ),
                signature: None,
                origin: ProviderKind::Anthropic,
            },
            ContentBlock::Text {
                text: "I'll read the parser, find its callers and run its tests.".into(),
            },
        ];
        for (k, (name, input)) in calls.iter().enumerate() {
            answer.push(ContentBlock::ToolUse {
                id: format!("toolu_{t}_{k}"),
                name: (*name).into(),
                input: input.clone(),
                raw: None,
            });
        }
        push(
            turn,
            Origin::Assistant,
            Message::new(Role::Assistant, answer),
        );
        let results = (0..calls.len())
            .map(|k| {
                let mut text = format!("[{}]\n", Handle::call(turn, k as u32 + 1));
                for i in 0..60 {
                    text.push_str(&format!(
                        "src/m{m}/part{k}.rs:{}:    let node_{i} = parse_group(&tokens[{i}..{}], \
                         depth + {k})?;\n",
                        100 + i,
                        i + 8
                    ));
                }
                ContentBlock::ToolResult {
                    tool_use_id: format!("toolu_{t}_{k}"),
                    content: vec![ResultPart::text(text)],
                    is_error: false,
                }
            })
            .collect();
        push(turn, Origin::ToolResults, Message::new(Role::User, results));
        push(
            turn,
            Origin::Assistant,
            Message::new(
                Role::Assistant,
                vec![ContentBlock::Text {
                    text: long_answer(t, m),
                }],
            ),
        );
    }
    Snapshot {
        processes: Vec::new(),
        agents_off: None,
        agents: Vec::new(),
        inputs: None,
        profile: None,
        vision: None,
        session: SessionInfo {
            id: SessionId("20261203-0900-long00".into()),
            cwd: "/Users/demo/code/parsekit".into(),
            title: Some("Nested groups".into()),
            created: "2026-12-03T09:00:00Z".into(),
        },
        items,
        live: None,
        pending: Vec::new(),
        meter: Default::default(),
        todos: Vec::new(),
        changes: Vec::new(),
        pins: Vec::new(),
        queued: Vec::new(),
        mode: PermissionMode::Ask,
        model: ModelRef::new("local", "bonsai-2.5-27b"),
        reasoning: None,
        reasoning_control: None,
        stats: SessionStats::default(),
        server: None,
        busy: false,
        problem: None,
        place: None,
        auto_allowed: None,
        modes: Vec::new(),
        billing: None,
        price: None,
    }
}

/// The final answer of [`long_session`]'s turn `t`: about 1 KB of markdown.
fn long_answer(t: usize, m: usize) -> String {
    format!(
        "The nested group failed in `m{m}` because `parse_group` returned at the first \
         closing bracket of the inner group, so the outer group saw its own end too early \
         (turn {t}).\n\n\
         ## What changed\n\n\
         - `parse_group` counts depth and returns at the bracket that closes its own group.\n\
         - The error names the line and column of the bracket that was never closed.\n\
         - A test covers groups three deep.\n\n\
         ```rust\n\
         fn parse_group(tokens: &[Token], depth: usize) -> Result<Node, ParseError> {{\n\
         \x20   let mut open = 0;\n\
         \x20   for (at, token) in tokens.iter().enumerate() {{\n\
         \x20       match token {{\n\
         \x20           Token::Open => open += 1,\n\
         \x20           Token::Close if open == 0 => return Ok(Node::group(&tokens[..at], depth)),\n\
         \x20           Token::Close => open -= 1,\n\
         \x20           _ => {{}}\n\
         \x20       }}\n\
         \x20   }}\n\
         \x20   Err(ParseError::unclosed(tokens, depth))\n\
         }}\n\
         ```\n\n\
         | Case | Before | After |\n\
         |---|---|---|\n\
         | `(a)` | ok | ok |\n\
         | `((a))` | failed | ok |\n\
         | `(((a)))` | failed | ok |\n\
         | `((a)` | panicked | error at 1:1 |\n\n\
         All {} tests pass, including the three new ones in `tests/groups.rs`.",
        200 + t % 50
    )
}
