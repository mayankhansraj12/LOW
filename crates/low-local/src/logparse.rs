//! Signals LOW reads from llama-server's log while it starts.

#[derive(Clone, Debug, PartialEq)]
pub enum LogSignal {
    /// `projected to use 10119 MiB of device memory vs. 12123 MiB of free device memory`
    Projection { needed_mib: u64, free_mib: u64 },
    /// Memory breakdown row: device total = free + (self = model + context + compute) ...
    Breakdown {
        device: String,
        model_mib: u64,
        context_mib: u64,
        compute_mib: u64,
    },
    /// `llama_kv_cache: size = 4096.00 MiB`
    KvCache { mib: f64 },
    /// `listening on http://127.0.0.1:8080`
    Listening { url: String },
    /// A line that means startup failed.
    Fatal(String),
}

pub fn parse_line(line: &str) -> Option<LogSignal> {
    if let Some(i) = line.find("projected to use ") {
        let rest = &line[i + "projected to use ".len()..];
        let needed = rest.split_whitespace().next()?.parse().ok()?;
        let free = rest
            .find("vs. ")
            .and_then(|j| rest[j + 4..].split_whitespace().next()?.parse().ok())?;
        return Some(LogSignal::Projection {
            needed_mib: needed,
            free_mib: free,
        });
    }
    if line.contains("memory_breakdown_print") && line.contains("(") && line.contains("= ") {
        // |   - MTL0 (Apple M5)    | 12124 = 12123 + (10119 =  5440 +    4245 +     433) + ...
        let dev = line
            .split('|')
            .nth(1)?
            .trim()
            .trim_start_matches('-')
            .trim();
        let device = dev.split_whitespace().next()?.to_string();
        let inner = line.split('(').nth(2).or_else(|| line.split('(').nth(1))?;
        let inner = inner.split(')').next()?;
        let (_, parts) = inner.split_once('=')?;
        let nums: Vec<u64> = parts
            .split('+')
            .filter_map(|p| p.trim().parse().ok())
            .collect();
        if nums.len() == 3 {
            return Some(LogSignal::Breakdown {
                device,
                model_mib: nums[0],
                context_mib: nums[1],
                compute_mib: nums[2],
            });
        }
        return None;
    }
    if line.contains("llama_kv_cache: size =") {
        let i = line.find("size =")?;
        let mib = line[i + 6..].split_whitespace().next()?.parse().ok()?;
        return Some(LogSignal::KvCache { mib });
    }
    if let Some(i) = line.find("listening on http") {
        let url = line[i + "listening on ".len()..]
            .split_whitespace()
            .next()?
            .to_string();
        return Some(LogSignal::Listening { url });
    }
    let lower = line.to_ascii_lowercase();
    const FATAL: &[&str] = &[
        "failed to allocate",
        "out of memory",
        "error loading model",
        "failed to load model",
        "exiting due to model loading error",
        "unknown model architecture",
        "invalid argument",
        "unknown argument",
        "couldn't bind",
        "address already in use",
    ];
    if FATAL.iter().any(|f| lower.contains(f)) {
        return Some(LogSignal::Fatal(line.trim().to_string()));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_fork_log_lines() {
        assert_eq!(
            parse_line(
                "0.00.165.134 I common_params_fit_impl: projected to use 10119 MiB of device memory vs. 12123 MiB of free device memory"
            ),
            Some(LogSignal::Projection {
                needed_mib: 10119,
                free_mib: 12123
            })
        );
        assert_eq!(
            parse_line(
                "0.00.159.106 I common_memory_breakdown_print: |   - MTL0 (Apple M5)    | 12124 = 12123 + (10119 =  5440 +    4245 +     433) +      -10118 |"
            ),
            Some(LogSignal::Breakdown {
                device: "MTL0".into(),
                model_mib: 5440,
                context_mib: 4245,
                compute_mib: 433
            })
        );
        assert_eq!(
            parse_line(
                "0.01.302.214 I llama_kv_cache: size = 4096.00 MiB ( 65536 cells,  16 layers,  1/1 seqs)"
            ),
            Some(LogSignal::KvCache { mib: 4096.0 })
        );
        assert_eq!(
            parse_line("0.02.152.380 I srv  server_on_li: listening on http://127.0.0.1:8080"),
            Some(LogSignal::Listening {
                url: "http://127.0.0.1:8080".into()
            })
        );
        assert!(matches!(
            parse_line(
                "E ggml_metal_buffer_init: error: failed to allocate buffer, size = 11724.00 MiB"
            ),
            Some(LogSignal::Fatal(_))
        ));
        assert_eq!(
            parse_line("0.02.152.559 I srv  update_slots: all slots are idle"),
            None
        );
    }
}
