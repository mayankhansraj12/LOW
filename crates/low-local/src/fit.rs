//! Memory-fit calculator: choose context size, KV type and batch size that fit the GPU.
//!
//! Stage one is this analytic plan; stage two (in [`crate::server`]) reads the server's own
//! memory projection from its log and aborts before the weights load if it will not fit.

use crate::shape::{KvType, ModelShape};
use crate::{MIB, binary::BinaryProbe};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// llama-server's flag for a vision projector file.
pub const MMPROJ: &str = "--mmproj";

/// Contexts tried, from large to small.
const CTX_LADDER: &[u32] = &[
    262_144, 196_608, 131_072, 98_304, 65_536, 49_152, 32_768, 24_576, 16_384, 12_288, 8_192, 4_096,
];
const UBATCH_LADDER: &[u32] = &[512, 256, 128, 64, 32, 16];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FitPrefs {
    /// Requested context; `None` = automatic.
    pub want_ctx: Option<u32>,
    /// Force a KV cache type.
    pub kv: Option<KvType>,
    /// Measured prompt-reading speed: a context that takes over 10 minutes to fill is not
    /// a useful default.
    pub read_tps: Option<f32>,
    /// GPU memory left for the OS and other apps.
    pub headroom_mib: u64,
    /// Whether flash attention works for this architecture (`false` makes the compute
    /// buffer scale with ubatch x context).
    pub flash_attn: bool,
}

impl Default for FitPrefs {
    fn default() -> Self {
        Self {
            want_ctx: None,
            kv: None,
            read_tps: None,
            headroom_mib: 1024,
            flash_attn: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MemEstimate {
    pub weights_mib: f64,
    pub kv_mib: f64,
    pub swa_mib: f64,
    pub recurrent_mib: f64,
    pub compute_mib: f64,
    /// A vision model's projector (`--mmproj`), loaded beside the weights
    /// (plan-attachments 6.4); 0 without one.
    #[serde(default)]
    pub projector_mib: f64,
    /// Everything on the GPU.
    pub gpu_mib: f64,
    /// Host RAM besides the GPU part (CPU-side weights, checkpoints).
    pub host_mib: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Fits,
    /// Fits, but with little margin.
    Tight,
    NoFit,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FitPlan {
    pub n_ctx: u32,
    pub ctk: KvType,
    pub ctv: KvType,
    pub n_ubatch: u32,
    pub flash_attn_on: bool,
    pub ctx_checkpoints: Option<u32>,
    pub budget_mib: u64,
    pub est: MemEstimate,
    pub verdict: Verdict,
    pub notes: Vec<String>,
}

fn mib(bytes: u64) -> f64 {
    bytes as f64 / MIB as f64
}

/// Compute-buffer heuristic fitted to measurements (433 MiB at ubatch 512 on Bonsai).
fn compute_mib(shape: &ModelShape, n_ctx: u32, n_ubatch: u32, flash_attn: bool) -> f64 {
    let mut m = 300.0 + 0.26 * n_ubatch as f64;
    if !flash_attn {
        // The attention score matrix is materialised (twice, as observed in practice).
        m += 2.0 * mib(n_ubatch as u64 * n_ctx as u64 * shape.n_head.max(1) as u64 * 4);
    }
    m
}

pub fn estimate(
    shape: &ModelShape,
    n_ctx: u32,
    ctk: KvType,
    ctv: KvType,
    n_ubatch: u32,
    flash_attn: bool,
    checkpoints: u32,
) -> MemEstimate {
    let weights = mib(shape.gpu_weights_bytes);
    let kv = mib(shape.kv_bytes_per_token(ctk, ctv) * n_ctx as u64);
    let swa = mib(shape.swa_bytes(ctk, ctv, n_ubatch, 1, n_ctx));
    let recurrent = mib(shape.recurrent_state_bytes);
    let compute = compute_mib(shape, n_ctx, n_ubatch, flash_attn);
    let cpu_weights = mib(shape.weights_bytes.saturating_sub(shape.gpu_weights_bytes));
    let host = cpu_weights + checkpoints as f64 * (recurrent + swa);
    MemEstimate {
        weights_mib: weights,
        kv_mib: kv,
        swa_mib: swa,
        recurrent_mib: recurrent,
        compute_mib: compute,
        projector_mib: 0.0,
        gpu_mib: weights + kv + swa + recurrent + compute,
        host_mib: host,
    }
}

/// [`estimate`] with a projector of `projector_bytes` on the GPU too (llama-server offloads
/// it by default).
#[allow(clippy::too_many_arguments)]
pub fn estimate_with(
    shape: &ModelShape,
    n_ctx: u32,
    ctk: KvType,
    ctv: KvType,
    n_ubatch: u32,
    flash_attn: bool,
    checkpoints: u32,
    projector_bytes: u64,
) -> MemEstimate {
    let mut est = estimate(shape, n_ctx, ctk, ctv, n_ubatch, flash_attn, checkpoints);
    est.projector_mib = mib(projector_bytes);
    est.gpu_mib += est.projector_mib;
    est
}

/// Default context target: 64K, the trained window, or what can be read in ten minutes.
pub fn default_target(shape: &ModelShape, read_tps: Option<f32>) -> u32 {
    let mut target = 65_536u32.min(shape.n_ctx_train.max(4096));
    if let Some(tps) = read_tps.filter(|t| t.is_finite() && *t > 0.0) {
        let ten_minutes = ((tps * 600.0) as u32 / 1024).max(8) * 1024;
        target = target.min(ten_minutes);
    }
    target
}

/// Pick the best plan for `gpu_free_mib` (or system RAM when there is no GPU).
pub fn plan(shape: &ModelShape, gpu_free_mib: u64, prefs: &FitPrefs) -> FitPlan {
    plan_with(shape, gpu_free_mib, prefs, 0)
}

/// [`plan`] for a model served with a vision projector of `projector_bytes` (its file's
/// size; 0 for none), which takes GPU memory beside the weights and the context.
pub fn plan_with(
    shape: &ModelShape,
    gpu_free_mib: u64,
    prefs: &FitPrefs,
    projector_bytes: u64,
) -> FitPlan {
    let budget = gpu_free_mib.saturating_sub(prefs.headroom_mib);
    let target = prefs
        .want_ctx
        .unwrap_or_else(|| default_target(shape, prefs.read_tps));
    let target = target.min(shape.n_ctx_train.max(4096));
    let floor = 8_192u32.min(target);
    let mut ladder = vec![target];
    ladder.extend(
        CTX_LADDER
            .iter()
            .copied()
            .filter(|&c| c < target && c >= floor),
    );
    let kvs: Vec<KvType> = match prefs.kv {
        Some(k) => vec![k],
        None => vec![KvType::F16, KvType::Q8_0, KvType::Q4_0],
    };
    let ubatches: &[u32] = if prefs.flash_attn {
        &UBATCH_LADDER[..1]
    } else {
        UBATCH_LADDER
    };
    let checkpoints = if shape.is_recurrent() || shape.has_swa() {
        4
    } else {
        0
    };

    let make = |n_ctx: u32, kv: KvType, ub: u32, verdict: Verdict| {
        let est = estimate_with(
            shape,
            n_ctx,
            kv,
            kv,
            ub,
            prefs.flash_attn,
            checkpoints,
            projector_bytes,
        );
        FitPlan {
            n_ctx,
            ctk: kv,
            ctv: kv,
            n_ubatch: ub,
            flash_attn_on: kv.is_quantized() || prefs.flash_attn,
            ctx_checkpoints: (checkpoints > 0).then_some(checkpoints),
            budget_mib: budget,
            est,
            verdict,
            notes: Vec::new(),
        }
    };

    for &n_ctx in &ladder {
        for &kv in &kvs {
            for &ub in ubatches {
                let mut p = make(n_ctx, kv, ub, Verdict::Fits);
                if p.est.gpu_mib <= budget as f64 {
                    if p.est.gpu_mib > budget as f64 * 0.95 {
                        p.verdict = Verdict::Tight;
                    }
                    if n_ctx < target {
                        p.notes.push(format!(
                            "context reduced from {} to {} to fit {} MiB",
                            target, n_ctx, budget
                        ));
                    }
                    if kv != KvType::F16 && prefs.kv.is_none() {
                        p.notes
                            .push(format!("KV cache quantised to {} to fit", kv.as_str()));
                    }
                    if ub < 512 {
                        p.notes.push(format!(
                            "ubatch {ub}: flash attention is unavailable, so prompt reading will be slower"
                        ));
                    }
                    return p;
                }
            }
        }
    }

    // Nothing fits: report the smallest configuration and how far off it is.
    let kv = *kvs.last().unwrap();
    let ub = *ubatches.last().unwrap();
    let mut p = make(*ladder.last().unwrap(), kv, ub, Verdict::NoFit);
    p.notes.push(format!(
        "needs about {:.0} MiB of GPU memory but only {} MiB is available; try a smaller \
         quantisation of this model",
        p.est.gpu_mib, budget
    ));
    p
}

impl FitPlan {
    /// llama-server arguments (without host, port and API key, which the manager adds).
    pub fn server_args(&self, model: &Path, probe: Option<&BinaryProbe>) -> Vec<String> {
        self.server_args_with(model, None, probe)
    }

    /// [`FitPlan::server_args`] with the model's vision projector, `--mmproj <path>`, right
    /// after the model (plan-attachments 2.3). A missing file is the server manager's start
    /// error ([`crate::server::missing_projector`]).
    pub fn server_args_with(
        &self,
        model: &Path,
        mmproj: Option<&Path>,
        probe: Option<&BinaryProbe>,
    ) -> Vec<String> {
        let has = |f: &str| probe.map(|p| p.supports(f)).unwrap_or(true);
        let mut a: Vec<String> = vec!["-m".into(), model.display().to_string()];
        if let Some(p) = mmproj {
            a.extend([MMPROJ.into(), p.display().to_string()]);
        }
        a.extend([
            "-c".into(),
            self.n_ctx.to_string(),
            "-ngl".into(),
            "99".into(),
            "-np".into(),
            "1".into(),
            "--jinja".into(),
        ]);
        if self.ctk != KvType::F16 || self.ctv != KvType::F16 {
            a.extend([
                "-ctk".into(),
                self.ctk.as_str().into(),
                "-ctv".into(),
                self.ctv.as_str().into(),
            ]);
        }
        if has("--flash-attn") {
            a.extend([
                "-fa".into(),
                if self.flash_attn_on { "on" } else { "auto" }.into(),
            ]);
        }
        if self.n_ubatch != 512 {
            a.extend(["-ub".into(), self.n_ubatch.to_string()]);
        }
        if has("--cache-ram") {
            a.extend(["-cram".into(), "0".into()]);
        }
        if let Some(k) = self.ctx_checkpoints
            && has("--ctx-checkpoints")
        {
            a.extend(["-ctxcp".into(), k.to_string()]);
        }
        if has("--log-verbosity") {
            // Level 4 prints the memory projection LOW uses to abort early.
            a.extend(["-lv".into(), "4".into()]);
        }
        a
    }

    pub fn describe(&self) -> String {
        let projector = if self.est.projector_mib > 0.0 {
            format!(" + {:.0} image projector", self.est.projector_mib)
        } else {
            String::new()
        };
        format!(
            "{} ctx · KV {} · ubatch {} · {:.0} of {} MiB GPU ({:.0} weights + {:.0} KV + {:.0} state + {:.0} compute{projector})",
            self.n_ctx,
            self.ctk.as_str(),
            self.n_ubatch,
            self.est.gpu_mib,
            self.budget_mib,
            self.est.weights_mib,
            self.est.kv_mib + self.est.swa_mib,
            self.est.recurrent_mib,
            self.est.compute_mib
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::ModelShape;

    fn bonsai() -> ModelShape {
        // Same metadata as shape::tests::bonsai_like, built inline to keep tests independent.
        let mut s = ModelShape {
            arch: "qwen35".into(),
            name: None,
            n_layer: 64,
            n_ctx_train: 262_144,
            n_embd: 5120,
            n_head: 24,
            n_head_kv: vec![4; 64],
            key_len: 256,
            val_len: 256,
            key_len_swa: 256,
            val_len_swa: 256,
            layers: (0..64)
                .map(|i| {
                    if (i + 1) % 4 == 0 {
                        crate::shape::LayerKind::Full
                    } else {
                        crate::shape::LayerKind::Recurrent
                    }
                })
                .collect(),
            passes: vec![1; 64],
            swa_window: None,
            recurrent_state_bytes: 48 * (6144 * 128 + 3 * 10_240) * 4,
            expert_count: None,
            expert_used: None,
            weights_bytes: 5_993_834_848,
            gpu_weights_bytes: 5440 * MIB,
            file_size: 5_993_834_848,
            template: Default::default(),
        };
        s.template.present = true;
        s
    }

    #[test]
    fn bonsai_on_this_mac_matches_the_server_projection() {
        // `llama-server --list-devices`: MTL0 12123 MiB free. Log: projected 10119 MiB.
        let p = plan(&bonsai(), 12_123, &FitPrefs::default());
        assert_eq!(p.n_ctx, 65_536);
        assert_eq!(p.ctk, KvType::F16);
        assert_eq!(p.verdict, Verdict::Fits);
        let off = (p.est.gpu_mib - 10_119.0).abs() / 10_119.0;
        assert!(
            off < 0.01,
            "estimate {:.0} MiB vs 10119 measured",
            p.est.gpu_mib
        );
        assert_eq!(p.ctx_checkpoints, Some(4));
    }

    #[test]
    fn asking_for_128k_quantises_the_kv_cache() {
        let prefs = FitPrefs {
            want_ctx: Some(131_072),
            ..Default::default()
        };
        let p = plan(&bonsai(), 12_123, &prefs);
        assert_eq!(p.n_ctx, 131_072);
        assert_eq!(p.ctk, KvType::Q8_0);
        assert!((p.est.gpu_mib - 10_375.0).abs() < 10.0, "{}", p.est.gpu_mib);
    }

    #[test]
    fn slow_readers_get_a_smaller_default_context() {
        // At 43 tok/s, ten minutes of reading is ~26K tokens.
        let prefs = FitPrefs {
            read_tps: Some(43.0),
            ..Default::default()
        };
        let p = plan(&bonsai(), 12_123, &prefs);
        assert!(p.n_ctx <= 26_624 && p.n_ctx >= 24_576, "{}", p.n_ctx);
    }

    #[test]
    fn small_gpus_walk_down_the_ladder_or_report_no_fit() {
        let p = plan(&bonsai(), 8_000, &FitPrefs::default());
        assert_ne!(p.verdict, Verdict::NoFit);
        assert!(p.n_ctx < 65_536);
        assert!(p.est.gpu_mib <= p.budget_mib as f64);
        let p = plan(&bonsai(), 4_000, &FitPrefs::default());
        assert_eq!(p.verdict, Verdict::NoFit);
        assert!(p.notes[0].contains("needs about"));
    }

    #[test]
    fn missing_flash_attention_shrinks_ubatch() {
        let prefs = FitPrefs {
            want_ctx: Some(131_072),
            kv: Some(KvType::Q4_0),
            flash_attn: false,
            ..Default::default()
        };
        let p = plan(&bonsai(), 12_123, &prefs);
        assert!(p.n_ubatch < 512, "{}", p.n_ubatch);
        let args = p.server_args(Path::new("/m.gguf"), None);
        assert!(args.windows(2).any(|w| w[0] == "-ub"));
        assert!(args.contains(&"-cram".to_string()));
    }

    #[test]
    fn a_projector_counts_and_goes_to_the_server() {
        let prefs = FitPrefs {
            want_ctx: Some(32_768),
            ..Default::default()
        };
        let without = plan(&bonsai(), 24_000, &prefs);
        let with = plan_with(&bonsai(), 24_000, &prefs, 900 * MIB);
        assert_eq!(with.est.projector_mib, 900.0);
        assert!((with.est.gpu_mib - without.est.gpu_mib - 900.0).abs() < 1e-6);
        assert!(with.describe().contains("+ 900 image projector"));
        assert!(!without.describe().contains("projector"));
        // On a GPU it no longer fits beside, the plan gives up context for it.
        let tight = without.est.gpu_mib as u64 + prefs.headroom_mib + 100;
        let p = plan_with(&bonsai(), tight, &FitPrefs::default(), 900 * MIB);
        assert!(p.est.gpu_mib <= p.budget_mib as f64, "{}", p.describe());

        let args = with.server_args_with(
            Path::new("/m/model.gguf"),
            Some(Path::new("/m/mmproj-F16.gguf")),
            None,
        );
        assert_eq!(
            args[..4],
            ["-m", "/m/model.gguf", "--mmproj", "/m/mmproj-F16.gguf"]
        );
        assert_eq!(
            crate::server::projector_of(&args),
            Some(Path::new("/m/mmproj-F16.gguf"))
        );
        assert!(
            !without
                .server_args(Path::new("/m.gguf"), None)
                .contains(&MMPROJ.to_string())
        );
    }
}
