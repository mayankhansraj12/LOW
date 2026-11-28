//! Prices per million tokens, as `low-core`'s price book resolves them and the protocol
//! sends them (`Status.price`, `usage.prices`).

use crate::Usage;
use serde::{Deserialize, Serialize};

/// The price that applies to one model, in USD per million tokens. A rate field left out
/// falls back as [`Rate::cost`] says.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rate {
    /// `<origin>:<as_of>:<8 hex>`: where the row came from (`shipped`, `fetched`, `user`,
    /// `fixed`), its date (`undated` without one) and a hash of its numbers. Records keep
    /// it, so an old record's price can be shown.
    pub id: String,
    pub input: f64,
    pub output: f64,
    /// Left out: cache reads bill as input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read: Option<f64>,
    /// Cache writes at the default lifetime (Anthropic 5 min, OpenAI 30 min). Left out:
    /// billed as input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write: Option<f64>,
    /// Cache writes at the longer lifetime (Anthropic 1 h, OpenAI 12 h). Left out: billed
    /// as `cache_write`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_long: Option<f64>,
    /// Left out: reasoning tokens bill as output, inside `output`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<f64>,
    /// The date the provider's page was read, `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub as_of: Option<String>,
    /// A request whose prompt is above this many tokens has no price (its long-context
    /// price is not known), rather than the short-context one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_prompt: Option<u64>,
    /// Different prices above a prompt size, lowest `above` first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tiers: Vec<RateTier>,
}

/// A price for prompts above `above` tokens ([`Rate::tiers`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RateTier {
    pub above: u64,
    pub input: f64,
    pub output: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_long: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<f64>,
}

impl Rate {
    /// What `u` cost in USD, or `None` when its prompt is above [`Rate::max_prompt`].
    ///
    /// The prompt (`input + cache_read + cache_write`) picks the tier with the highest
    /// `above` it exceeds, else the base price. In that price, cache reads and default
    /// writes fall back to `input`, long writes to `cache_write` then `input`; reasoning
    /// tokens (never more than `output`) bill at `reasoning` when it is set, else inside
    /// `output`.
    pub fn cost(&self, u: &Usage) -> Option<f64> {
        let prompt = u.prompt_total();
        if self.max_prompt.is_some_and(|m| prompt > m) {
            return None;
        }
        let p = match self
            .tiers
            .iter()
            .filter(|t| prompt > t.above)
            .max_by_key(|t| t.above)
        {
            Some(t) => Parts {
                input: t.input,
                output: t.output,
                cache_read: t.cache_read,
                cache_write: t.cache_write,
                cache_write_long: t.cache_write_long,
                reasoning: t.reasoning,
            },
            None => Parts {
                input: self.input,
                output: self.output,
                cache_read: self.cache_read,
                cache_write: self.cache_write,
                cache_write_long: self.cache_write_long,
                reasoning: self.reasoning,
            },
        };
        Some(p.cost(u))
    }
}

struct Parts {
    input: f64,
    output: f64,
    cache_read: Option<f64>,
    cache_write: Option<f64>,
    cache_write_long: Option<f64>,
    reasoning: Option<f64>,
}

impl Parts {
    fn cost(&self, u: &Usage) -> f64 {
        let long = u.cache_write_long.unwrap_or(0).min(u.cache_write);
        let short = u.cache_write - long;
        let write = self.cache_write.unwrap_or(self.input);
        let mut c = u.input as f64 * self.input
            + u.cache_read as f64 * self.cache_read.unwrap_or(self.input)
            + short as f64 * write
            + long as f64 * self.cache_write_long.unwrap_or(write);
        c += match self.reasoning {
            Some(r) => {
                let rs = u.reasoning.unwrap_or(0).min(u.output);
                (u.output - rs) as f64 * self.output + rs as f64 * r
            }
            None => u.output as f64 * self.output,
        };
        c / 1_000_000.0
    }
}

/// Where a price row comes from, in lookup order after a fixed rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriceOrigin {
    /// A rate the embedder fixed (`EngineConfig.pricing`): tests.
    Fixed,
    /// `[[prices]]` in config.toml.
    User,
    /// "Check for latest prices": `<state>/usage/prices-fetched.toml`.
    Fetched,
    /// The table LOW was built with.
    Shipped,
}

/// One row of the price book, as `usage.prices` and `low usage prices` list it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PriceRow {
    /// A provider type (`anthropic`, `openai`) or, in config.toml, a provider's own name.
    pub provider: String,
    /// The exact model id, or a prefix ending in `*`.
    pub model: String,
    pub origin: PriceOrigin,
    /// The provider's price page the row was read from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub rate: Rate,
}

/// The price book's own facts, for "prices as of <date>".
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PricesInfo {
    /// The table's `version`: the date of its newest row.
    pub version: String,
    /// `USD`, the only currency.
    pub currency: String,
    /// The newest `as_of` among the rows in use; left out when no row has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub as_of: Option<String>,
    /// The day a fetched table was saved ("updated <date>"); left out while the shipped
    /// one is in use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated: Option<String>,
}

/// `usage.prices`: every row of the book, and what is wrong with the user's rows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PriceList {
    pub version: String,
    pub currency: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub as_of: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated: Option<String>,
    /// User rows first, then fetched, then shipped: the lookup order.
    pub prices: Vec<PriceRow>,
    /// One sentence per `[[prices]]` row that was ignored, and why.
    pub problems: Vec<String>,
    /// Whether "Check for latest prices" can run: this build has a prices address.
    #[serde(default)]
    pub can_update: bool,
}

/// `usage.update_prices`: what the newer table changed against the one in use.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PricesUpdated {
    /// The new table's newest `as_of`.
    pub as_of: String,
    pub changed: u32,
    pub added: u32,
    pub removed: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rate() -> Rate {
        Rate {
            id: "fixed:undated:00000000".into(),
            input: 2.0,
            output: 10.0,
            ..Default::default()
        }
    }

    fn u(input: u64, cache_read: u64, cache_write: u64, output: u64) -> Usage {
        Usage {
            input,
            cache_read,
            cache_write,
            output,
            ..Default::default()
        }
    }

    fn close(a: Option<f64>, b: f64) {
        let a = a.expect("a cost");
        assert!((a - b).abs() < 1e-9, "{a} != {b}");
    }

    #[test]
    fn missing_rates_fall_back_to_input_then_cache_write() {
        let r = rate();
        // Reads and writes bill as input; output at output.
        close(r.cost(&u(1_000_000, 1_000_000, 1_000_000, 1_000_000)), 16.0);
        let r = Rate {
            cache_read: Some(0.1),
            cache_write: Some(2.5),
            ..rate()
        };
        let mut x = u(0, 1_000_000, 1_000_000, 0);
        close(r.cost(&x), 2.6);
        // Long writes bill as default writes when they have no rate of their own.
        x.cache_write_long = Some(400_000);
        close(r.cost(&x), 2.6);
        let r = Rate {
            cache_write_long: Some(5.0),
            ..r
        };
        close(r.cost(&x), 0.1 + 0.6 * 2.5 + 0.4 * 5.0);
        // More long writes than writes count as all of them.
        x.cache_write_long = Some(9_000_000);
        close(r.cost(&x), 0.1 + 5.0);
    }

    #[test]
    fn reasoning_bills_inside_output_unless_it_has_a_rate() {
        let mut x = u(0, 0, 0, 1_000_000);
        x.reasoning = Some(250_000);
        close(rate().cost(&x), 10.0);
        let r = Rate {
            reasoning: Some(20.0),
            ..rate()
        };
        close(r.cost(&x), 0.75 * 10.0 + 0.25 * 20.0);
    }

    #[test]
    fn a_tier_applies_above_its_prompt_size_and_max_prompt_unprices() {
        let r = Rate {
            tiers: vec![RateTier {
                above: 100,
                input: 5.0,
                output: 50.0,
                ..Default::default()
            }],
            ..rate()
        };
        // 100 is not above 100.
        close(
            r.cost(&u(60, 20, 20, 1_000_000)),
            (100.0 * 2.0 + 10e6) / 1e6,
        );
        close(
            r.cost(&u(61, 20, 20, 1_000_000)),
            (101.0 * 5.0 + 50e6) / 1e6,
        );
        let r = Rate {
            max_prompt: Some(100),
            ..rate()
        };
        assert!(r.cost(&u(100, 0, 0, 5)).is_some());
        assert_eq!(r.cost(&u(50, 51, 0, 5)), None);
    }

    #[test]
    fn rates_leave_out_what_they_lack() {
        let s = serde_json::to_string(&rate()).unwrap();
        assert_eq!(
            s,
            r#"{"id":"fixed:undated:00000000","input":2.0,"output":10.0}"#
        );
        assert_eq!(serde_json::from_str::<Rate>(&s).unwrap(), rate());
    }
}
