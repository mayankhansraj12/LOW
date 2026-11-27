//! What a model needs in memory, derived from GGUF metadata.
//!
//! Handles the layouts seen in practice: plain transformers, sliding-window (SWA) mixes,
//! hybrid recurrent models (e.g. Qwen3.5-style linear attention, where only every Nth layer
//! keeps a KV cache), and looped models whose middle layers run several passes.

use crate::gguf::{GgufMeta, GgufValue};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerKind {
    /// Full attention: KV cache grows with context.
    Full,
    /// Sliding-window attention: KV cache capped at the window.
    Swa,
    /// Recurrent / linear attention: fixed-size state, no KV cache.
    Recurrent,
}

/// KV cache element types llama.cpp supports, with bytes per element as a fraction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KvType {
    F32,
    F16,
    Bf16,
    Q8_0,
    Q5_1,
    Q5_0,
    Q4_1,
    Q4_0,
    Iq4Nl,
}

impl KvType {
    /// (numerator, denominator) bytes per element.
    pub fn bytes_ratio(self) -> (u64, u64) {
        match self {
            KvType::F32 => (4, 1),
            KvType::F16 | KvType::Bf16 => (2, 1),
            KvType::Q8_0 => (34, 32),
            KvType::Q5_1 => (24, 32),
            KvType::Q5_0 => (22, 32),
            KvType::Q4_1 => (20, 32),
            KvType::Q4_0 | KvType::Iq4Nl => (18, 32),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            KvType::F32 => "f32",
            KvType::F16 => "f16",
            KvType::Bf16 => "bf16",
            KvType::Q8_0 => "q8_0",
            KvType::Q5_1 => "q5_1",
            KvType::Q5_0 => "q5_0",
            KvType::Q4_1 => "q4_1",
            KvType::Q4_0 => "q4_0",
            KvType::Iq4Nl => "iq4_nl",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.to_ascii_lowercase().as_str() {
            "f32" => KvType::F32,
            "f16" => KvType::F16,
            "bf16" => KvType::Bf16,
            "q8_0" | "q8" => KvType::Q8_0,
            "q5_1" => KvType::Q5_1,
            "q5_0" => KvType::Q5_0,
            "q4_1" => KvType::Q4_1,
            "q4_0" | "q4" => KvType::Q4_0,
            "iq4_nl" => KvType::Iq4Nl,
            _ => return None,
        })
    }

    pub fn is_quantized(self) -> bool {
        !matches!(self, KvType::F32 | KvType::F16 | KvType::Bf16)
    }

    fn bytes(self, elems: u64) -> u64 {
        let (n, d) = self.bytes_ratio();
        (elems * n).div_ceil(d)
    }
}

/// What the chat template supports, sniffed from `tokenizer.chat_template`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TemplateInfo {
    pub present: bool,
    pub tools: bool,
    /// Template reads `enable_thinking`.
    pub enable_thinking: bool,
    /// Template reads `reasoning_effort`; levels found in the template.
    pub reasoning_effort: bool,
    pub effort_levels: Vec<String>,
}

impl TemplateInfo {
    pub fn sniff(template: Option<&str>) -> Self {
        let Some(t) = template else {
            return Self::default();
        };
        let reasoning_effort = t.contains("reasoning_effort");
        let effort_levels = if reasoning_effort {
            ["low", "medium", "high", "xhigh", "max"]
                .iter()
                .filter(|l| t.contains(&format!("'{l}'")) || t.contains(&format!("\"{l}\"")))
                .map(|l| l.to_string())
                .collect()
        } else {
            Vec::new()
        };
        Self {
            present: true,
            tools: t.contains("tools") || t.contains("tool_call"),
            enable_thinking: t.contains("enable_thinking"),
            reasoning_effort,
            effort_levels,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelShape {
    pub arch: String,
    pub name: Option<String>,
    pub n_layer: u32,
    pub n_ctx_train: u32,
    pub n_embd: u32,
    pub n_head: u32,
    /// Per-layer KV heads.
    pub n_head_kv: Vec<u32>,
    pub key_len: u32,
    pub val_len: u32,
    pub key_len_swa: u32,
    pub val_len_swa: u32,
    pub layers: Vec<LayerKind>,
    /// Passes per layer (looped models run some layers several times).
    pub passes: Vec<u32>,
    pub swa_window: Option<u32>,
    /// Recurrent state for one sequence, in bytes (f32).
    pub recurrent_state_bytes: u64,
    pub expert_count: Option<u32>,
    pub expert_used: Option<u32>,
    /// All tensor bytes.
    pub weights_bytes: u64,
    /// Bytes expected on the GPU (llama.cpp keeps `token_embd` on the CPU).
    pub gpu_weights_bytes: u64,
    pub file_size: u64,
    pub template: TemplateInfo,
}

fn per_layer(v: Option<&GgufValue>, n: usize, default: u32) -> Vec<u32> {
    match v {
        Some(GgufValue::Array(items)) => {
            let mut out: Vec<u32> = items
                .iter()
                .map(|x| x.as_u64().unwrap_or(default as u64) as u32)
                .collect();
            out.resize(n, out.last().copied().unwrap_or(default));
            out
        }
        Some(x) => vec![x.as_u64().map(|v| v as u32).unwrap_or(default); n],
        None => vec![default; n],
    }
}

/// Architectures whose sliding-window layout llama.cpp hard-codes instead of storing it in
/// the GGUF: every Nth layer is full attention, the rest use the window.
fn builtin_swa_pattern(arch: &str) -> Option<u64> {
    Some(match arch {
        "gpt-oss" | "gemma2" => 2,
        "cohere2" | "llama4" | "exaone4" | "smallthinker" => 4,
        "gemma3" | "gemma-embedding" => 6,
        _ => return None,
    })
}

impl ModelShape {
    pub fn from_meta(m: &GgufMeta) -> Self {
        let arch = m.arch().to_string();
        let n_layer = m.arch_u64("block_count").unwrap_or(0) as u32;
        let n = n_layer as usize;
        let n_embd = m.arch_u64("embedding_length").unwrap_or(0) as u32;
        let heads = per_layer(m.arch_value("attention.head_count"), n, 0);
        let n_head = heads.iter().copied().max().unwrap_or(0);
        let n_head_kv = per_layer(m.arch_value("attention.head_count_kv"), n, n_head);
        let default_head_dim = n_embd.checked_div(n_head).unwrap_or(0);
        let key_len = m
            .arch_u64("attention.key_length")
            .map(|v| v as u32)
            .unwrap_or(default_head_dim);
        let val_len = m
            .arch_u64("attention.value_length")
            .map(|v| v as u32)
            .unwrap_or(key_len);
        let key_len_swa = m
            .arch_u64("attention.key_length_swa")
            .map(|v| v as u32)
            .unwrap_or(key_len);
        let val_len_swa = m
            .arch_u64("attention.value_length_swa")
            .map(|v| v as u32)
            .unwrap_or(val_len);
        let swa_window = m
            .arch_u64("attention.sliding_window")
            .map(|v| v as u32)
            .filter(|&w| w > 0);

        let has_ssm =
            m.arch_u64("ssm.state_size").is_some() || m.arch_u64("ssm.inner_size").is_some();
        let mut layers = vec![LayerKind::Full; n];
        if let Some(interval) = m.arch_u64("full_attention_interval").filter(|&i| i > 0) {
            for (i, l) in layers.iter_mut().enumerate() {
                if !(i as u64 + 1).is_multiple_of(interval) {
                    *l = if has_ssm {
                        LayerKind::Recurrent
                    } else {
                        LayerKind::Swa
                    };
                }
            }
        } else if let Some(pattern) = m.arch_value("attention.sliding_window_pattern") {
            match pattern {
                GgufValue::Array(items) => {
                    for (i, l) in layers.iter_mut().enumerate() {
                        if items.get(i).and_then(GgufValue::as_bool).unwrap_or(false) {
                            *l = LayerKind::Swa;
                        }
                    }
                }
                other => {
                    // Integer pattern N: every Nth layer is full attention.
                    if let Some(p) = other.as_u64().filter(|&p| p > 0) {
                        for (i, l) in layers.iter_mut().enumerate() {
                            if !(i as u64 + 1).is_multiple_of(p) {
                                *l = LayerKind::Swa;
                            }
                        }
                    }
                }
            }
        } else if let Some(p) = swa_window.and(builtin_swa_pattern(m.arch())) {
            for (i, l) in layers.iter_mut().enumerate() {
                if !(i as u64 + 1).is_multiple_of(p) {
                    *l = LayerKind::Swa;
                }
            }
        } else if swa_window.is_some() {
            layers.fill(LayerKind::Swa);
        } else if has_ssm && m.arch_u64("attention.head_count").is_none() {
            layers.fill(LayerKind::Recurrent);
        }

        let mut passes = vec![1u32; n];
        if let (Some(count), Some(start), Some(end)) = (
            m.arch_u64("loop.count"),
            m.arch_u64("loop.start"),
            m.arch_u64("loop.end"),
        ) {
            for p in passes
                .iter_mut()
                .take((end as usize).min(n))
                .skip(start as usize)
            {
                *p = count.max(1) as u32;
            }
        }

        let recurrent_layers = layers
            .iter()
            .filter(|l| **l == LayerKind::Recurrent)
            .count() as u64;
        let recurrent_state_bytes = if recurrent_layers > 0 {
            let inner = m.arch_u64("ssm.inner_size").unwrap_or(0);
            let state = m.arch_u64("ssm.state_size").unwrap_or(0);
            let kernel = m.arch_u64("ssm.conv_kernel").unwrap_or(0);
            let conv_dim = m
                .tensors
                .iter()
                .find(|t| t.name.ends_with("ssm_conv1d.weight"))
                .and_then(|t| t.dims.iter().copied().max())
                .unwrap_or(inner);
            recurrent_layers * (inner * state + kernel.saturating_sub(1) * conv_dim) * 4
        } else {
            0
        };

        let weights_bytes = m.weights_bytes();
        let embd = m.tensor("token_embd.weight").map(|t| t.size).unwrap_or(0);
        Self {
            arch,
            name: m.str("general.name").map(str::to_string),
            n_layer,
            n_ctx_train: m.arch_u64("context_length").unwrap_or(4096) as u32,
            n_embd,
            n_head,
            n_head_kv,
            key_len,
            val_len,
            key_len_swa,
            val_len_swa,
            layers,
            passes,
            swa_window,
            recurrent_state_bytes,
            expert_count: m.arch_u64("expert_count").map(|v| v as u32),
            expert_used: m.arch_u64("expert_used_count").map(|v| v as u32),
            weights_bytes,
            gpu_weights_bytes: weights_bytes.saturating_sub(embd),
            file_size: m.file_size,
            template: TemplateInfo::sniff(m.str("tokenizer.chat_template")),
        }
    }

    fn count(&self, kind: LayerKind) -> u32 {
        self.layers.iter().filter(|l| **l == kind).count() as u32
    }

    pub fn full_attn_layers(&self) -> u32 {
        self.count(LayerKind::Full)
    }

    pub fn is_recurrent(&self) -> bool {
        self.recurrent_state_bytes > 0
    }

    pub fn has_swa(&self) -> bool {
        self.count(LayerKind::Swa) > 0
    }

    /// KV cache bytes per context token (full-attention layers only).
    pub fn kv_bytes_per_token(&self, k: KvType, v: KvType) -> u64 {
        let mut total = 0u64;
        for (i, kind) in self.layers.iter().enumerate() {
            if *kind != LayerKind::Full {
                continue;
            }
            let heads = self.n_head_kv.get(i).copied().unwrap_or(0) as u64;
            let passes = self.passes.get(i).copied().unwrap_or(1) as u64;
            total += passes
                * (k.bytes(heads * self.key_len as u64) + v.bytes(heads * self.val_len as u64));
        }
        total
    }

    /// Fixed sliding-window cache for `n_seq` sequences.
    pub fn swa_bytes(&self, k: KvType, v: KvType, n_ubatch: u32, n_seq: u32, n_ctx: u32) -> u64 {
        let Some(window) = self.swa_window else {
            return 0;
        };
        let cells = ((window + n_ubatch).div_ceil(64) * 64).min(n_ctx) as u64 * n_seq as u64;
        let mut per_cell = 0u64;
        for (i, kind) in self.layers.iter().enumerate() {
            if *kind != LayerKind::Swa {
                continue;
            }
            let heads = self.n_head_kv.get(i).copied().unwrap_or(0) as u64;
            let passes = self.passes.get(i).copied().unwrap_or(1) as u64;
            per_cell += passes
                * (k.bytes(heads * self.key_len_swa as u64)
                    + v.bytes(heads * self.val_len_swa as u64));
        }
        per_cell * cells
    }

    pub fn summary(&self) -> String {
        let full = self.full_attn_layers();
        let swa = self.count(LayerKind::Swa);
        let rec = self.count(LayerKind::Recurrent);
        let mut parts = vec![format!("{} layers", self.n_layer)];
        if swa == 0 && rec == 0 {
            parts.push("all full attention".into());
        } else {
            parts.push(format!("{full} full attention"));
            if swa > 0 {
                parts.push(format!(
                    "{swa} sliding-window ({} tok)",
                    self.swa_window.unwrap_or(0)
                ));
            }
            if rec > 0 {
                parts.push(format!("{rec} recurrent"));
            }
        }
        if self.passes.iter().any(|&p| p > 1) {
            parts.push(format!(
                "looped x{}",
                self.passes.iter().max().unwrap_or(&1)
            ));
        }
        if let (Some(e), Some(u)) = (self.expert_count, self.expert_used) {
            parts.push(format!("MoE {u}/{e} experts"));
        }
        parts.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gguf::builder::{Builder, V};
    use crate::gguf::read_from;
    use std::io::Cursor;

    /// Metadata shaped like Bonsai 2.5 27B (Qwen3.5 hybrid).
    pub fn bonsai_like() -> ModelShape {
        let bytes = Builder::new()
            .kv("general.architecture", V::Str("qwen35".into()))
            .kv("qwen35.block_count", V::U32(64))
            .kv("qwen35.context_length", V::U32(262_144))
            .kv("qwen35.embedding_length", V::U32(5120))
            .kv("qwen35.attention.head_count", V::U32(24))
            .kv("qwen35.attention.head_count_kv", V::U32(4))
            .kv("qwen35.attention.key_length", V::U32(256))
            .kv("qwen35.attention.value_length", V::U32(256))
            .kv("qwen35.full_attention_interval", V::U32(4))
            .kv("qwen35.ssm.inner_size", V::U32(6144))
            .kv("qwen35.ssm.state_size", V::U32(128))
            .kv("qwen35.ssm.conv_kernel", V::U32(4))
            .kv("tokenizer.chat_template", V::Str(
                "{% if tools %}..{% endif %}{%- set e = reasoning_effort|default('xhigh') %}{% if e not in ('xhigh', 'medium', 'low') %}{% endif %}{% if enable_thinking %}{% endif %}".into(),
            ))
            .tensor("token_embd.weight", &[5120, 248_320], 143, 64)
            .tensor("blk.0.ssm_conv1d.weight", &[4, 10_240], 0, 64)
            .build();
        let len = bytes.len() as u64;
        let mut shape = ModelShape::from_meta(&read_from(Cursor::new(bytes), len).unwrap());
        shape.gpu_weights_bytes = 5440 * crate::MIB; // as measured on the real file
        shape
    }

    #[test]
    fn bonsai_kv_and_recurrent_sizes_match_the_server_log() {
        let s = bonsai_like();
        assert_eq!(s.full_attn_layers(), 16);
        assert_eq!(s.kv_bytes_per_token(KvType::F16, KvType::F16), 65_536);
        // 65,536 ctx -> 4,096 MiB (log: "llama_kv_cache: size = 4096.00 MiB")
        assert_eq!(
            s.kv_bytes_per_token(KvType::F16, KvType::F16) * 65_536 / crate::MIB,
            4096
        );
        // log: "llama_memory_recurrent: size = 149.62 MiB"
        let rec_mib = s.recurrent_state_bytes as f64 / crate::MIB as f64;
        assert!((rec_mib - 149.62).abs() < 0.01, "{rec_mib}");
        // q8_0 at 131,072 ctx = 4,352 MiB
        assert_eq!(
            s.kv_bytes_per_token(KvType::Q8_0, KvType::Q8_0) * 131_072 / crate::MIB,
            4352
        );
        assert!(s.template.tools && s.template.enable_thinking && s.template.reasoning_effort);
        assert_eq!(s.template.effort_levels, vec!["low", "medium", "xhigh"]);
    }

    #[test]
    fn swa_pattern_and_loops() {
        let pattern: Vec<bool> = (0..24).map(|i| (i + 1) % 6 != 0).collect();
        let bytes = Builder::new()
            .kv("general.architecture", V::Str("looped".into()))
            .kv("looped.block_count", V::U32(24))
            .kv("looped.embedding_length", V::U32(2304))
            .kv("looped.attention.head_count", V::ArrU32(vec![24; 24]))
            .kv("looped.attention.head_count_kv", V::ArrU32(vec![8; 24]))
            .kv("looped.attention.key_length", V::U32(128))
            .kv("looped.attention.value_length", V::U32(128))
            .kv("looped.attention.sliding_window", V::U32(1024))
            .kv(
                "looped.attention.sliding_window_pattern",
                V::ArrBool(pattern),
            )
            .kv("looped.loop.count", V::U32(3))
            .kv("looped.loop.start", V::U32(6))
            .kv("looped.loop.end", V::U32(18))
            .build();
        let len = bytes.len() as u64;
        let s = ModelShape::from_meta(&read_from(Cursor::new(bytes), len).unwrap());
        assert_eq!(s.full_attn_layers(), 4);
        // Global layers 5, 11, 17, 23; 11 and 17 loop 3x -> 8 passes x 8 heads x 256 x 2 B
        assert_eq!(
            s.kv_bytes_per_token(KvType::F16, KvType::F16),
            8 * 8 * 128 * 2 * 2
        );
        assert!(s.summary().contains("looped x3"));
    }

    #[test]
    fn hard_coded_swa_layouts() {
        // gpt-oss stores the window but not the layout: llama.cpp alternates the layers.
        let bytes = Builder::new()
            .kv("general.architecture", V::Str("gpt-oss".into()))
            .kv("gpt-oss.block_count", V::U32(24))
            .kv("gpt-oss.embedding_length", V::U32(2880))
            .kv("gpt-oss.attention.head_count", V::U32(64))
            .kv("gpt-oss.attention.head_count_kv", V::U32(8))
            .kv("gpt-oss.attention.key_length", V::U32(64))
            .kv("gpt-oss.attention.value_length", V::U32(64))
            .kv("gpt-oss.attention.sliding_window", V::U32(128))
            .build();
        let len = bytes.len() as u64;
        let s = ModelShape::from_meta(&read_from(Cursor::new(bytes), len).unwrap());
        assert_eq!(s.full_attn_layers(), 12);
        assert_eq!(s.count(LayerKind::Swa), 12);
        assert_eq!(
            s.kv_bytes_per_token(KvType::F16, KvType::F16),
            12 * 8 * 64 * 2 * 2
        );
    }
}
