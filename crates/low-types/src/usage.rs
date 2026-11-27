use serde::{Deserialize, Serialize};

/// Token usage for one request. `prompt = input + cache_read + cache_write`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    /// Prompt tokens processed fresh (not served from a cache).
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub output: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<u64>,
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
        if let Some(r) = other.reasoning {
            *self.reasoning.get_or_insert(0) += r;
        }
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
        if let Some(tm) = &t.timings {
            if let Some(r) = tm.read_tps() {
                self.last_read_tps = Some(r);
            }
            if let Some(g) = tm.gen_tps() {
                self.last_gen_tps = Some(g);
            }
        }
    }
}
