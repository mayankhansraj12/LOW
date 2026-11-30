//! Handles for the model (plan-frontier 3.5): each tool result begins with its handle on
//! its own line (`[#6.3]`), written when the result enters the transcript and never
//! afterwards, and `recall` reads a message or a result back by handle. The grammar is
//! [`low_types::refs::Handle`].
//!
//! A handle names what the transcript holds now: a turn's user message and answer, a
//! call's result, or lines of that result's full output (its spill file when the result
//! was cut to fit). After a rewind a number can name new content; only the live branch is
//! in the transcript, so nothing it names is ambiguous.

use low_types::{ContentBlock, Handle, Origin, ResultPart, TranscriptItem};
use std::path::PathBuf;

/// The line to put before the result of call `call` (from 1) of turn `turn`: `[#6.3]`.
pub fn result_prefix(turn: u32, call: u32) -> Option<String> {
    Some(Handle::call(turn, call).line())
}

/// The most a recalled text holds before it is cut (the engine then budgets it like any
/// tool result, spilling what is over its cap).
const RECALL_MAX_BYTES: usize = 512 * 1024;

/// The text a handle names in a session's items: a turn's message and answer, a call's
/// result, or lines of its full output. `None` when nothing has that handle.
pub fn recall(items: &[TranscriptItem], handle: &Handle) -> Option<String> {
    let text = match handle.call {
        None => turn_text(items, handle.turn)?,
        Some(call) => {
            let result = call_result(items, handle.turn, call)?;
            match (handle.lines, spill_of(&result)) {
                // Lines of the full output, from its spill file when it was cut.
                (Some(_), Some(path)) => std::fs::read_to_string(path).ok()?,
                _ => result,
            }
        }
    };
    let text = match handle.lines {
        Some((first, last)) => lines_of(&text, first, last)?,
        None => text,
    };
    Some(cut(text))
}

/// Turn `turn`'s user message and the answers to it, as text.
fn turn_text(items: &[TranscriptItem], turn: u32) -> Option<String> {
    let mut parts = Vec::new();
    for item in items.iter().filter(|i| i.turn == turn) {
        let who = match item.origin {
            Origin::User => "The user",
            Origin::Assistant => "The answer",
            _ => continue,
        };
        let text = item.message.text();
        let text = text.trim();
        if !text.is_empty() {
            parts.push(format!("{who}:\n{text}"));
        }
    }
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

/// The text of the result of call `call` (from 1) of turn `turn`, without its handle line.
fn call_result(items: &[TranscriptItem], turn: u32, call: u32) -> Option<String> {
    let results = items
        .iter()
        .filter(|i| i.turn == turn && i.origin == Origin::ToolResults)
        .flat_map(|i| &i.message.content)
        .filter_map(|b| match b {
            ContentBlock::ToolResult { content, .. } => Some(content),
            _ => None,
        });
    let content = results.into_iter().nth(call.checked_sub(1)? as usize)?;
    let text: Vec<&str> = content
        .iter()
        .filter_map(|p| match p {
            ResultPart::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    let text = text.join("\n");
    Some(Handle::strip(&text).1.to_string())
}

/// The spill file a result that was cut names ("Full output saved to …").
fn spill_of(result: &str) -> Option<PathBuf> {
    let (_, rest) = result.split_once("Full output saved to ")?;
    let path = rest.split(" — ").next()?.trim();
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// Lines `first` to `last` of `text`, from 1; `None` when it has none of them.
fn lines_of(text: &str, first: u32, last: u32) -> Option<String> {
    let lines: Vec<&str> = text
        .lines()
        .skip(first.saturating_sub(1) as usize)
        .take((last.saturating_sub(first) + 1) as usize)
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn cut(mut text: String) -> String {
    if text.len() > RECALL_MAX_BYTES {
        let at = (0..=RECALL_MAX_BYTES)
            .rev()
            .find(|i| text.is_char_boundary(*i))
            .unwrap_or(0);
        text.truncate(at);
        text.push_str("\n… [cut: ask for fewer lines]");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::{ItemId, Message, Role, Shown, TokenCount};

    fn item(id: u64, turn: u32, origin: Origin, content: Vec<ContentBlock>) -> TranscriptItem {
        let role = if origin == Origin::Assistant {
            Role::Assistant
        } else {
            Role::User
        };
        TranscriptItem {
            id: ItemId(id),
            epoch: 0,
            turn,
            origin,
            message: Message::new(role, content),
            tokens: TokenCount { n: 1, exact: false },
            shown: Shown::default(),
        }
    }

    fn text(t: &str) -> ContentBlock {
        ContentBlock::Text { text: t.into() }
    }

    fn result(t: &str) -> ContentBlock {
        ContentBlock::ToolResult {
            tool_use_id: "x".into(),
            content: vec![ResultPart::Text { text: t.into() }],
            is_error: false,
        }
    }

    fn session(spill: &std::path::Path) -> Vec<TranscriptItem> {
        vec![
            item(1, 1, Origin::User, vec![text("read the files")]),
            item(2, 1, Origin::Assistant, vec![text("Reading.")]),
            item(
                3,
                1,
                Origin::ToolResults,
                vec![result("[#1.1]\nalpha"), result("[#1.2]\nbravo")],
            ),
            item(4, 1, Origin::Assistant, vec![text("Both read.")]),
            item(
                5,
                1,
                Origin::ToolResults,
                vec![result(&format!(
                    "[#1.3]\nhead\n… [9 lines (~40 tokens) omitted to save context. Full output saved to {} — read it with offset/limit or grep it.]\ntail",
                    spill.display()
                ))],
            ),
            item(6, 2, Origin::User, vec![text("and now?")]),
        ]
    }

    #[test]
    fn a_result_starts_with_its_handle() {
        assert_eq!(result_prefix(6, 3).as_deref(), Some("[#6.3]"));
    }

    #[test]
    fn recall_reads_turns_results_and_lines_of_full_outputs() {
        let dir = std::env::temp_dir().join(format!("low-refs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let spill = dir.join("0001-bash.txt");
        let full: String = (1..=12).map(|i| format!("line {i}\n")).collect();
        std::fs::write(&spill, &full).unwrap();
        let items = session(&spill);
        let get = |h: &str| recall(&items, &h.parse().unwrap());

        assert_eq!(
            get("#1").as_deref(),
            Some("The user:\nread the files\n\nThe answer:\nReading.\n\nThe answer:\nBoth read.")
        );
        assert_eq!(get("#1.1").as_deref(), Some("alpha"));
        assert_eq!(
            get("#1.2").as_deref(),
            Some("bravo"),
            "counted across steps"
        );
        assert!(get("#1.3").unwrap().starts_with("head\n… [9 lines"));
        assert_eq!(
            get("#1.3:2-3").as_deref(),
            Some("line 2\nline 3"),
            "from the spill"
        );
        assert_eq!(get("#1.1:1").as_deref(), Some("alpha"));
        assert_eq!(get("#2").as_deref(), Some("The user:\nand now?"));
        assert_eq!(get("#1.4"), None);
        assert_eq!(get("#3"), None);
        assert_eq!(get("#1.1:5-9"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
