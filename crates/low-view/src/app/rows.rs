//! What a session row in the sidebar says (ui-spec.md 5.9, 5.13): its state among nine,
//! the second line, the model's short name, and which letters of its title a search
//! matched.

use low_types::SessionStatus;

/// The nine states of a session (ui-spec.md 5.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowState {
    Idle,
    Starting,
    Running,
    NeedsApproval,
    Asked,
    Failed,
    Finished,
    /// Waiting for a local model another session holds. The host has no such status yet
    /// (ui-spec.md 11.4, D2), so such a session shows as running until it does.
    Queued,
    /// LOW's engine is down.
    Disconnected,
}

impl RowState {
    pub const ALL: [RowState; 9] = [
        Self::Idle,
        Self::Starting,
        Self::Running,
        Self::NeedsApproval,
        Self::Asked,
        Self::Failed,
        Self::Finished,
        Self::Queued,
        Self::Disconnected,
    ];

    /// A session's state from its status; every session is disconnected while the engine
    /// is down.
    pub fn of(status: SessionStatus, engine_down: bool) -> RowState {
        if engine_down {
            return Self::Disconnected;
        }
        match status {
            SessionStatus::Idle => Self::Idle,
            SessionStatus::Starting => Self::Starting,
            SessionStatus::Running => Self::Running,
            SessionStatus::NeedsApproval => Self::NeedsApproval,
            SessionStatus::Asked => Self::Asked,
            SessionStatus::Failed => Self::Failed,
            SessionStatus::Finished => Self::Finished,
        }
    }

    /// The word a row's second line starts with and a screen reader says.
    pub fn word(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Starting => "Starting",
            Self::Running => "Working",
            Self::NeedsApproval => "Needs approval",
            Self::Asked => "Asked a question",
            Self::Failed => "Failed",
            Self::Finished => "Finished",
            Self::Queued => "Queued",
            Self::Disconnected => "Disconnected",
        }
    }

    /// Its key in `[status]` of the token file, which gives its glyph and colour role.
    pub fn key(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::NeedsApproval => "needs_approval",
            Self::Asked => "asked",
            Self::Failed => "failed",
            Self::Finished => "finished",
            Self::Queued => "queued",
            Self::Disconnected => "disconnected",
        }
    }

    /// The colour role of the second line: `warning` while it waits for the user, `error`
    /// when it failed, `text_disabled` when disconnected, else `text_muted`.
    pub fn line2_role(self) -> &'static str {
        match self {
            Self::NeedsApproval | Self::Asked => "warning",
            Self::Failed => "error",
            Self::Disconnected => "text_disabled",
            _ => "text_muted",
        }
    }
}

/// A model's name as rows show it: without its provider (`local/bonsai-2.5-27b` is
/// `bonsai-2.5-27b`).
pub fn short_model(model: &str) -> &str {
    model.split_once('/').map_or(model, |(_, name)| name)
}

/// "4 turns", "1 turn".
fn turns(n: u32) -> String {
    match n {
        1 => "1 turn".to_string(),
        n => format!("{n} turns"),
    }
}

/// The second line of a session row (ui-spec.md 5.13), from its state, the host's few
/// words about it (`detail`, 11.4 D1), its model and how many messages the user sent.
/// Without words a state says only its own.
pub fn second_line(state: RowState, detail: Option<&str>, model: &str, n: u32) -> String {
    let detail = detail.map(str::trim).filter(|d| !d.is_empty());
    let with = |word: &str| match detail {
        Some(d) => format!("{word} · {d}"),
        None => word.to_string(),
    };
    let model_or = |s: String| {
        if model.is_empty() {
            s
        } else {
            format!("{s} · {model}")
        }
    };
    match state {
        RowState::Idle if model.is_empty() => turns(n),
        RowState::Idle => format!("{model} · {}", turns(n)),
        RowState::Starting if model.is_empty() => "Starting".to_string(),
        RowState::Starting => format!("Starting {model}"),
        // The phase stands in for the word: "Reading 4.1K of 8.1K · bonsai-2.5-27b".
        RowState::Running => model_or(detail.unwrap_or("Working").to_string()),
        RowState::NeedsApproval => with("Needs approval"),
        RowState::Asked => "Asked a question".to_string(),
        RowState::Failed => with("Failed"),
        RowState::Finished => with("Finished"),
        RowState::Queued if model.is_empty() => "Queued".to_string(),
        RowState::Queued => format!("Queued for {model}"),
        RowState::Disconnected => "Disconnected".to_string(),
    }
}

/// Which characters of `text` match `query`: its letters in order, ignoring case and the
/// query's spaces, the earliest place each can go. `None` when they do not all match.
pub fn matches(query: &str, text: &str) -> Option<Vec<usize>> {
    let mut want = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .peekable();
    let mut at = Vec::new();
    for (i, c) in text.chars().enumerate() {
        let Some(w) = want.peek() else { break };
        if c.to_lowercase().eq(std::iter::once(*w)) {
            at.push(i);
            want.next();
        }
    }
    want.peek().is_none().then_some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 5.13: the second line of every state, with and without the host's words.
    #[test]
    fn second_lines_follow_section_5_13() {
        let m = "bonsai-2.5-27b";
        let cases: [(RowState, Option<&str>, &str); 15] = [
            (RowState::Idle, None, "bonsai-2.5-27b · 4 turns"),
            (RowState::Starting, None, "Starting bonsai-2.5-27b"),
            (RowState::Running, None, "Working · bonsai-2.5-27b"),
            (
                RowState::Running,
                Some("Reading 4.1K of 8.1K"),
                "Reading 4.1K of 8.1K · bonsai-2.5-27b",
            ),
            (RowState::NeedsApproval, None, "Needs approval"),
            (
                RowState::NeedsApproval,
                Some("edit tests/parser.rs"),
                "Needs approval · edit tests/parser.rs",
            ),
            (RowState::Asked, None, "Asked a question"),
            (RowState::Asked, Some("Which file?"), "Asked a question"),
            (RowState::Failed, None, "Failed"),
            (
                RowState::Failed,
                Some("model ran out of memory"),
                "Failed · model ran out of memory",
            ),
            (RowState::Finished, None, "Finished"),
            (
                RowState::Finished,
                Some("6 files changed"),
                "Finished · 6 files changed",
            ),
            (RowState::Queued, None, "Queued for bonsai-2.5-27b"),
            (RowState::Disconnected, None, "Disconnected"),
            (RowState::Disconnected, Some("edit x"), "Disconnected"),
        ];
        for (state, detail, want) in cases {
            assert_eq!(
                second_line(state, detail, m, 4),
                want,
                "{state:?} {detail:?}"
            );
        }
        assert_eq!(
            second_line(RowState::Idle, None, m, 1),
            "bonsai-2.5-27b · 1 turn"
        );
        assert_eq!(second_line(RowState::Idle, None, "", 0), "0 turns");
        assert_eq!(
            second_line(RowState::Finished, Some("  "), m, 1),
            "Finished"
        );
    }

    #[test]
    fn states_have_their_words_keys_and_line_colours() {
        let words: Vec<&str> = RowState::ALL.iter().map(|s| s.word()).collect();
        assert_eq!(
            words,
            [
                "Idle",
                "Starting",
                "Working",
                "Needs approval",
                "Asked a question",
                "Failed",
                "Finished",
                "Queued",
                "Disconnected"
            ]
        );
        for s in RowState::ALL {
            assert!(
                crate::tokens::Tokens::get()
                    .status
                    .entries()
                    .iter()
                    .any(|(k, _)| *k == s.key()),
                "{s:?} has a [status] entry"
            );
        }
        assert_eq!(RowState::Asked.line2_role(), "warning");
        assert_eq!(RowState::Failed.line2_role(), "error");
        assert_eq!(RowState::Disconnected.line2_role(), "text_disabled");
        assert_eq!(RowState::Queued.line2_role(), "text_muted");
        assert_eq!(
            RowState::of(SessionStatus::NeedsApproval, false),
            RowState::NeedsApproval
        );
        assert_eq!(
            RowState::of(SessionStatus::Running, true),
            RowState::Disconnected
        );
    }

    #[test]
    fn model_names_lose_their_provider() {
        assert_eq!(short_model("local/bonsai-2.5-27b"), "bonsai-2.5-27b");
        assert_eq!(short_model("openrouter/a/one"), "a/one");
        assert_eq!(short_model("demo"), "demo");
    }

    #[test]
    fn search_matches_letters_in_order() {
        assert_eq!(matches("fix", "Fix flaky parser test"), Some(vec![0, 1, 2]));
        assert_eq!(
            matches("fx prs", "Fix flaky parser test"),
            Some(vec![0, 2, 10, 12, 13])
        );
        assert_eq!(
            matches("PARSER", "Fix flaky parser test").map(|v| v.len()),
            Some(6)
        );
        assert_eq!(matches("xyz", "Fix flaky parser test"), None);
        assert_eq!(matches("", "anything"), Some(vec![]));
        assert_eq!(matches("tset", "test"), None, "order matters");
    }
}
