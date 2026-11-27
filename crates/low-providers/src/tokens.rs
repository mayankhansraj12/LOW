//! Token estimation fallback (tier 3 of the accounting scheme).
//!
//! Exact counts come from provider usage or llama-server `/tokenize`; this heuristic is
//! only used before a request is sent. The ratio is recalibrated per model from reported
//! usage, starting at 3.6 bytes per token.

pub const DEFAULT_BYTES_PER_TOKEN: f32 = 3.6;

/// Estimate tokens for text at a given bytes-per-token ratio.
pub fn estimate(text: &str, bytes_per_token: f32) -> u32 {
    if text.is_empty() {
        return 0;
    }
    let ratio = if bytes_per_token.is_finite() && bytes_per_token > 0.5 {
        bytes_per_token
    } else {
        DEFAULT_BYTES_PER_TOKEN
    };
    ((text.len() as f32 / ratio).ceil() as u32).max(1)
}

/// Running estimate of a model's bytes-per-token ratio.
#[derive(Clone, Debug)]
pub struct Calibrator {
    ratio: f32,
    samples: u32,
}

impl Default for Calibrator {
    fn default() -> Self {
        Self {
            ratio: DEFAULT_BYTES_PER_TOKEN,
            samples: 0,
        }
    }
}

impl Calibrator {
    pub fn ratio(&self) -> f32 {
        self.ratio
    }

    /// Record that `bytes` of text measured `tokens` tokens.
    pub fn observe(&mut self, bytes: usize, tokens: u32) {
        if bytes < 64 || tokens == 0 {
            return;
        }
        let r = bytes as f32 / tokens as f32;
        if !(0.8..=12.0).contains(&r) {
            return;
        }
        self.samples += 1;
        let w = 1.0 / (self.samples.min(20) as f32);
        self.ratio = self.ratio * (1.0 - w) + r * w;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_is_monotonic_and_non_zero() {
        assert_eq!(estimate("", 3.6), 0);
        assert_eq!(estimate("a", 3.6), 1);
        assert!(estimate(&"x".repeat(3600), 3.6) == 1000);
    }

    #[test]
    fn calibrator_moves_toward_observations() {
        let mut c = Calibrator::default();
        for _ in 0..50 {
            c.observe(4000, 1000);
        }
        assert!((c.ratio() - 4.0).abs() < 0.05);
    }
}
