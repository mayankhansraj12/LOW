//! The effort levels a model takes, as a provider's model list names them: a ChatGPT
//! plan's `supported_reasoning_levels`, Venice's `reasoningEffortOptions`.

use low_types::ReasoningLevel;
use serde_json::Value;

/// The effort levels a model takes, as its provider's model list names them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Efforts(u8);

impl Efforts {
    /// What one entry of a ChatGPT plan's `/models` answer lists in
    /// `supported_reasoning_levels` (`{"effort": "xhigh", …}` or a bare word). `None` when
    /// the entry has no such list.
    pub fn listed(model: &Value) -> Option<Self> {
        let levels = model.get("supported_reasoning_levels")?.as_array()?;
        Some(Self::words(
            levels
                .iter()
                .filter_map(|l| l.get("effort").unwrap_or(l).as_str()),
        ))
    }

    /// The levels these effort words name: `none` as `off`; words LOW has no level for
    /// (`minimal`, …) left out.
    pub fn words<'a>(words: impl IntoIterator<Item = &'a str>) -> Self {
        Self::of(words.into_iter().filter_map(|w| match w {
            "none" => Some(ReasoningLevel::Off),
            "low" => Some(ReasoningLevel::Low),
            "medium" => Some(ReasoningLevel::Medium),
            "high" => Some(ReasoningLevel::High),
            "xhigh" => Some(ReasoningLevel::XHigh),
            "max" => Some(ReasoningLevel::Max),
            _ => None,
        }))
    }

    /// A set of these levels.
    pub fn of(levels: impl IntoIterator<Item = ReasoningLevel>) -> Self {
        Self(levels.into_iter().fold(0, |m, l| m | Self::bit(l)))
    }

    fn bit(l: ReasoningLevel) -> u8 {
        1 << ReasoningLevel::ALL
            .iter()
            .position(|x| *x == l)
            .unwrap_or(0)
    }

    pub fn contains(self, l: ReasoningLevel) -> bool {
        self.0 & Self::bit(l) != 0
    }

    /// The levels, lowest first.
    pub fn levels(self) -> Vec<ReasoningLevel> {
        ReasoningLevel::ALL
            .into_iter()
            .filter(|l| self.contains(*l))
            .collect()
    }

    /// The level sent for `l`: `l` when taken; `off` not taken sends none; another level
    /// the nearest lower one taken, else the lowest.
    pub fn fit(self, l: ReasoningLevel) -> Option<ReasoningLevel> {
        if self.contains(l) {
            return Some(l);
        }
        if l == ReasoningLevel::Off {
            return None;
        }
        let on = || {
            self.levels()
                .into_iter()
                .filter(|x| *x != ReasoningLevel::Off)
        };
        on().filter(|x| *x <= l).max().or_else(|| on().min())
    }
}
