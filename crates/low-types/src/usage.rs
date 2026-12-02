use crate::{CacheMiss, SessionId};
use serde::{Deserialize, Serialize};

/// Token usage for one request. `prompt = input + cache_read + cache_write`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    /// Prompt tokens processed fresh (not served from a cache, not written to one).
    pub input: u64,
    pub cache_read: u64,
    /// Prompt tokens written to the provider's cache, at either lifetime.
    pub cache_write: u64,
    pub output: u64,
    /// The part of `output` the model spent reasoning (a subset, never added to it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<u64>,
    /// The part of `cache_write` written with the provider's longer lifetime (Anthropic's
    /// one hour, OpenAI's twelve hours); the rest has the default one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_long: Option<u64>,
    /// Whether the route reports cache writes. `Some(false)`: it does not, so a
    /// `cache_write` of 0 is unknown, not none ("—"). `None`: as before, reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_reported: Option<bool>,
    /// Web searches the provider ran for the request (its own `web_search` tool), counted
    /// from the answer. Left out when 0, so older records read the same.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub web_searches: u32,
}

impl Usage {
    pub fn prompt_total(&self) -> u64 {
        self.input + self.cache_read + self.cache_write
    }

    pub fn add(&mut self, other: &Usage) {
        self.input += other.input;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
        self.output += other.output;
        self.web_searches += other.web_searches;
        if let Some(r) = other.reasoning {
            *self.reasoning.get_or_insert(0) += r;
        }
        if let Some(w) = other.cache_write_long {
            *self.cache_write_long.get_or_insert(0) += w;
        }
        if let Some(r) = other.cache_write_reported {
            let was = self.cache_write_reported.unwrap_or(true);
            self.cache_write_reported = Some(was && r);
        }
    }

    /// Nothing was counted.
    pub fn is_empty(&self) -> bool {
        *self == Usage::default()
    }

    /// The share of the prompt read from the cache, in whole percent rounded down ("97 %
    /// cached"); `None` when no prompt was counted.
    pub fn cached_pct(&self) -> Option<u8> {
        let total = self.prompt_total();
        (total > 0).then(|| (self.cache_read * 100 / total).min(100) as u8)
    }
}

/// Server-side timings (llama-server reports these; others are derived from wall clock).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Timings {
    /// Prompt tokens actually processed (not reused from cache).
    pub prompt_n: u32,
    pub prompt_ms: f64,
    pub predicted_n: u32,
    pub predicted_ms: f64,
    /// Prompt tokens reused from the cache.
    pub cache_n: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttft_ms: Option<f64>,
}

impl Timings {
    /// Prompt reading speed in tokens per second, if measurable.
    pub fn read_tps(&self) -> Option<f32> {
        (self.prompt_n >= 8 && self.prompt_ms > 0.0)
            .then(|| (self.prompt_n as f64 / (self.prompt_ms / 1000.0)) as f32)
    }

    /// Generation speed in tokens per second, if measurable.
    pub fn gen_tps(&self) -> Option<f32> {
        (self.predicted_n >= 2 && self.predicted_ms > 0.0)
            .then(|| (self.predicted_n as f64 / (self.predicted_ms / 1000.0)) as f32)
    }
}

/// Totals for one user turn (which may span several model requests).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TurnStats {
    pub usage: Usage,
    /// Timings of the last request in the turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timings: Option<Timings>,
    /// Total prompt-reading time across the turn's requests.
    pub read_ms: f64,
    /// Total generation time across the turn's requests.
    pub gen_ms: f64,
    pub wall_ms: u64,
    pub tool_ms: u64,
    pub requests: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// Metered requests that had no price, so `cost_usd` leaves them out. Left out when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub unpriced: u32,
    /// `usage`'s [`Usage::cached_pct`], set when the turn ends: the turn's foot says "97 %
    /// cached". Left out when no prompt was counted, and by older engines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_pct: Option<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionStats {
    pub turns: u32,
    pub requests: u32,
    pub usage: Usage,
    pub read_ms: f64,
    pub gen_ms: f64,
    pub tool_ms: u64,
    pub cost_usd: f64,
    /// Metered requests that had no price, so `cost_usd` leaves them out. Left out when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub unpriced: u32,
    /// Most recent measured speeds, used by the context policy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_read_tps: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_gen_tps: Option<f32>,
}

impl SessionStats {
    pub fn absorb(&mut self, t: &TurnStats) {
        self.turns += 1;
        self.requests += t.requests;
        self.usage.add(&t.usage);
        self.read_ms += t.read_ms;
        self.gen_ms += t.gen_ms;
        self.tool_ms += t.tool_ms;
        self.cost_usd += t.cost_usd.unwrap_or(0.0);
        self.unpriced += t.unpriced;
        if let Some(tm) = &t.timings {
            if let Some(r) = tm.read_tps() {
                self.last_read_tps = Some(r);
            }
            if let Some(g) = tm.gen_tps() {
                self.last_gen_tps = Some(g);
            }
        }
    }

    /// Count one request that ran outside any turn (a `/compact`): its tokens, its cost and
    /// whether it lacked a price. `turns` stays.
    pub fn absorb_request(&mut self, r: &UsageRecord) {
        self.requests += r.requests;
        self.usage.add(&r.usage);
        self.cost_usd += r.cost_usd.unwrap_or(0.0);
        if r.unpriced() {
            self.unpriced += r.requests;
        }
    }
}

fn is_zero<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn one() -> u32 {
    1
}

fn is_one(n: &u32) -> bool {
    *n == 1
}

/// What a usage record was spent on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageKind {
    /// A request of a user turn.
    Turn,
    /// The summary request of a compaction (in a turn, or `/compact`).
    Compaction,
    /// A request of a sub-agent (`task`), written by the child; `parent` names the session.
    SubAgent,
    /// Reading the system prompt into a local server's cache before the first message.
    Prewarm,
    /// A local model's speed measurement.
    Bench,
    /// A kind from a newer LOW.
    #[serde(other)]
    Unknown,
}

impl UsageKind {
    pub fn as_str(self) -> &'static str {
        match self {
            UsageKind::Turn => "turn",
            UsageKind::Compaction => "compaction",
            UsageKind::SubAgent => "sub_agent",
            UsageKind::Prewarm => "prewarm",
            UsageKind::Bench => "bench",
            UsageKind::Unknown => "unknown",
        }
    }
}

/// Who pays for a request, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Billing {
    /// Per token, at a provider's price (which may be unknown: "no price").
    Metered,
    /// Included in a ChatGPT plan.
    Plan,
    /// A model on this computer or a local server: no money.
    Local,
}

impl Billing {
    pub fn as_str(self) -> &'static str {
        match self {
            Billing::Metered => "metered",
            Billing::Plan => "plan",
            Billing::Local => "local",
        }
    }
}

/// One model request (or, with `approx`, one turn of an older log), as the session log
/// (`{"t":"usage","r":…}`) and the usage ledger (`<state>/usage/YYYY-MM.jsonl`) keep it.
/// Defaults are left out when written. A session title never goes in one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsageRecord {
    /// Unix milliseconds when the request ended.
    pub at_ms: i64,
    /// The local date then, `YYYY-MM-DD`: its bucket, and (`day[..7]`) its ledger file.
    pub day: String,
    /// Left out: a benchmark, or `low -p` without a session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionId>,
    /// The request's number in its session, from 1; left out when 0 (no session, or an
    /// `approx` record).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub seq: u32,
    /// The session's turn (`ContextEngine.turn`); left out outside a turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<u32>,
    /// A sub-agent's requests: the session that ran `task`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<SessionId>,
    /// A sub-agent's requests: its task's description, which tells it from its siblings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The session's folder; left out when empty (a benchmark).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub project: String,
    /// `ModelRef.provider`.
    pub provider: String,
    /// `ModelRef.model`: the model asked for.
    pub model: String,
    /// The model that answered (`StreamEvent::Started`), when it differs from `model`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub served: Option<String>,
    pub kind: UsageKind,
    pub billing: Billing,
    pub usage: Usage,
    /// What it cost, when a price applied. Never changed after it is written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// `plan` records: what it would have cost at OpenAI's API price for the served model.
    /// Kept apart from `cost_usd` and never added to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_equiv_usd: Option<f64>,
    /// The id of the price applied ([`crate::Rate::id`]), or `legacy` for an imported cost.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<String>,
    /// From the first attempt to the end, retries included.
    pub wall_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttft_ms: Option<u64>,
    /// Attempts that failed to start before this one did; left out when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub retries: u32,
    /// 1; on an `approx` record, the turn's request count. Left out when 1.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub requests: u32,
    /// Rebuilt from an older log's turn totals; left out when false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub approx: bool,
    /// The provider did not report all of the usage (an interrupt, a failure, a server
    /// that reports none); left out when false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub partial: bool,
    /// The prompt tokens this request was expected to read from the cache: the previous
    /// request's prompt total in the same epoch and model, else 0 (plan-frontier 3.4.5).
    /// Left out when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cache_expect: u64,
    /// It read less than [`crate::CACHE_MISS_BELOW`] of `cache_expect` from the cache, and
    /// why; left out otherwise. `unknown` is the alarm `low doctor` lists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_miss: Option<CacheMiss>,
}

impl UsageRecord {
    /// A metered request that had no price.
    pub fn unpriced(&self) -> bool {
        self.billing == Billing::Metered && self.cost_usd.is_none()
    }

    /// The session its usage counts under: a sub-agent's parent, else its own.
    pub fn root_session(&self) -> Option<&SessionId> {
        self.parent.as_ref().or(self.session.as_ref())
    }

    /// The cache read less than [`crate::CACHE_MISS_BELOW`] of what was expected: a miss
    /// to name ([`UsageRecord::cache_miss`]). False when nothing was expected.
    pub fn missed_cache(&self) -> bool {
        self.cache_expect > 0
            && (self.usage.cache_read as f64) < crate::CACHE_MISS_BELOW * self.cache_expect as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> UsageRecord {
        UsageRecord {
            agent: None,
            at_ms: 1_796_116_512_345,
            day: "2026-11-29".into(),
            session: Some(SessionId("20261129-0915-k3f9aq".into())),
            seq: 14,
            turn: Some(6),
            parent: None,
            project: "/work/api-server".into(),
            provider: "anthropic".into(),
            model: "claude-opus-5-5".into(),
            served: None,
            kind: UsageKind::Turn,
            billing: Billing::Metered,
            usage: Usage {
                input: 1200,
                cache_read: 48000,
                cache_write: 900,
                output: 412,
                ..Default::default()
            },
            cost_usd: Some(0.0123),
            api_equiv_usd: None,
            price: Some("shipped:2026-11-29:3f9a1c2e".into()),
            wall_ms: 8412,
            ttft_ms: Some(912),
            retries: 1,
            requests: 1,
            approx: false,
            partial: false,
            cache_expect: 0,
            cache_miss: None,
        }
    }

    #[test]
    fn a_record_round_trips_and_leaves_out_defaults() {
        let r = record();
        let s = serde_json::to_string(&r).unwrap();
        assert_eq!(
            s,
            r#"{"at_ms":1796116512345,"day":"2026-11-29","session":"20261129-0915-k3f9aq","seq":14,"turn":6,"project":"/work/api-server","provider":"anthropic","model":"claude-opus-5-5","kind":"turn","billing":"metered","usage":{"input":1200,"cache_read":48000,"cache_write":900,"output":412},"cost_usd":0.0123,"price":"shipped:2026-11-29:3f9a1c2e","wall_ms":8412,"ttft_ms":912,"retries":1}"#
        );
        assert_eq!(serde_json::from_str::<UsageRecord>(&s).unwrap(), r);
        let bare = r#"{"at_ms":1,"day":"2026-11-29","provider":"local","model":"m","kind":"bench","billing":"local","usage":{"input":1,"cache_read":0,"cache_write":0,"output":2},"wall_ms":5,"requests":2}"#;
        let b: UsageRecord = serde_json::from_str(bare).unwrap();
        assert_eq!((b.seq, b.requests, b.retries), (0, 2, 0));
        assert_eq!(serde_json::to_string(&b).unwrap(), bare);
    }

    #[test]
    fn a_miss_is_named_only_below_four_fifths_of_what_was_expected() {
        let mut r = record();
        assert!(!r.missed_cache(), "nothing expected");
        r.cache_expect = 50_000;
        assert!(!r.missed_cache(), "48000 of 50000 is 96 %");
        r.cache_expect = 60_000;
        assert!(!r.missed_cache());
        r.cache_expect = 60_001;
        assert!(r.missed_cache());
        r.cache_miss = Some(CacheMiss::Effort);
        let s = serde_json::to_string(&r).unwrap();
        assert!(
            s.ends_with(r#""retries":1,"cache_expect":60001,"cache_miss":"effort"}"#),
            "{s}"
        );
        assert_eq!(serde_json::from_str::<UsageRecord>(&s).unwrap(), r);
        assert_eq!(record().usage.cached_pct(), Some(95));
        assert_eq!(Usage::default().cached_pct(), None);
    }

    #[test]
    fn an_unknown_kind_decodes_as_unknown() {
        let s = serde_json::to_string(&record())
            .unwrap()
            .replace(r#""kind":"turn""#, r#""kind":"dream""#);
        let r: UsageRecord = serde_json::from_str(&s).unwrap();
        assert_eq!(r.kind, UsageKind::Unknown);
    }

    #[test]
    fn usage_add_sums_long_writes_and_a_request_joins_the_session() {
        let mut u = Usage {
            cache_write: 10,
            cache_write_long: Some(4),
            ..Default::default()
        };
        u.add(&Usage {
            cache_write: 5,
            cache_write_long: Some(1),
            ..Default::default()
        });
        assert_eq!((u.cache_write, u.cache_write_long), (15, Some(5)));

        let mut s = SessionStats::default();
        let mut r = record();
        s.absorb_request(&r);
        r.cost_usd = None;
        s.absorb_request(&r);
        r.billing = Billing::Local;
        s.absorb_request(&r);
        assert_eq!((s.turns, s.requests, s.unpriced), (0, 3, 1));
        assert!((s.cost_usd - 0.0123).abs() < 1e-12);
        let t = TurnStats {
            requests: 2,
            unpriced: 2,
            ..Default::default()
        };
        s.absorb(&t);
        assert_eq!((s.turns, s.requests, s.unpriced), (1, 5, 3));
        let json = serde_json::to_string(&TurnStats::default()).unwrap();
        assert!(!json.contains("unpriced"), "{json}");
    }
}
