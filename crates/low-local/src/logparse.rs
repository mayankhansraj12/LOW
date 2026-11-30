//! Signals LOW reads from llama-server's log while it starts.
//!
//! Besides the memory lines, the load's phase markers ([`LoadMark`], research R2 on
//! build 12232): the log prints no progress inside a phase, only where each begins.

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
    /// A phase of the load begins.
    Mark(LoadMark),
}

/// Where a phase of the load begins, in the order they come.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LoadMark {
    /// `llama_model_loader: loaded meta data with 48 key-value pairs and 851 tensors …`
    Read,
    /// `load_tensors: loading model tensors, this can take a while... (load_mode = mmap)`
    Weights,
    /// `load_tensors: offloaded 65/65 layers to GPU`: the weights are in; device setup
    /// and the graph reserve follow with no marker inside.
    Setup,
    /// `common_init_: warming up the model with an empty run - please wait …`
    Warm,
    /// `srv  server_run_i: model loaded`. (`listening on` also ends a load, but only once
    /// the weights started: newer builds listen before they load.)
    Ready,
}

/// `offloaded N/M layers`, with numbers either side of the slash.
fn offloaded(line: &str) -> bool {
    let Some(i) = line.find("offloaded ") else {
        return false;
    };
    let rest = &line[i + "offloaded ".len()..];
    let Some((n, after)) = rest.split_once('/') else {
        return false;
    };
    let m = after.split_whitespace().next().unwrap_or("");
    !n.is_empty()
        && n.bytes().all(|b| b.is_ascii_digit())
        && !m.is_empty()
        && m.bytes().all(|b| b.is_ascii_digit())
        && after.contains("layers")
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
    if line.contains("loaded meta data with") {
        return Some(LogSignal::Mark(LoadMark::Read));
    }
    if line.contains("loading model tensors") {
        return Some(LogSignal::Mark(LoadMark::Weights));
    }
    if offloaded(line) {
        return Some(LogSignal::Mark(LoadMark::Setup));
    }
    if line.contains("warming up the model") {
        return Some(LogSignal::Mark(LoadMark::Warm));
    }
    if line.trim_end().ends_with("model loaded") {
        return Some(LogSignal::Mark(LoadMark::Ready));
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

    /// The markers as build 12232 prints them (research R2, LOW's own logs).
    #[test]
    fn parses_the_load_markers_of_build_12232() {
        let mark = |l: &str| match parse_line(l) {
            Some(LogSignal::Mark(m)) => Some(m),
            _ => None,
        };
        assert_eq!(
            mark(
                "0.00.174.946 I llama_model_loader: loaded meta data with 48 key-value pairs and 851 tensors from /m/model.gguf (version GGUF V3 (latest))"
            ),
            Some(LoadMark::Read)
        );
        assert_eq!(
            mark(
                "0.00.230.112 I load_tensors: loading model tensors, this can take a while... (load_mode = mmap)"
            ),
            Some(LoadMark::Weights)
        );
        assert_eq!(
            mark("0.05.272.031 I load_tensors: offloaded 65/65 layers to GPU"),
            Some(LoadMark::Setup)
        );
        assert_eq!(
            mark("0.04.205.300 I load_tensors: offloaded 30/65 layers to GPU"),
            Some(LoadMark::Setup),
            "a partial offload ends the weights too"
        );
        assert_eq!(
            mark(
                "0.12.908.400 I cmn  common_init_: warming up the model with an empty run - please wait ... (--no-warmup to disable)"
            ),
            Some(LoadMark::Warm)
        );
        assert_eq!(
            mark("0.13.648.020 I srv  server_run_i: model loaded"),
            Some(LoadMark::Ready)
        );
        // Lines around them that are not markers.
        for l in [
            "0.00.180.000 I llama_model_loader: - type  f32:  449 tensors",
            "0.05.272.100 I load_tensors:  MTL0_Mapped model buffer size =  5175.07 MiB",
            "0.05.300.000 I ggml_metal_init: allocating",
            "0.07.518.000 I sched_reserve: graph (pp bs=512, tg bs=1): nodes = 4309 / 4359",
            "0.08.000.000 I srv  load_model: initializing, n_slots = 1, n_ctx_slot = 65536",
            "0.00.100.000 I print_info: file size   = 5.57 GiB (1.78 BPW)",
        ] {
            assert_eq!(mark(l), None, "{l}");
        }
        assert!(matches!(
            parse_line("E llama_model_load: error loading model: tensor data is not aligned"),
            Some(LogSignal::Fatal(_))
        ));
    }
}
