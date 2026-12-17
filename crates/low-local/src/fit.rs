//! Memory-fit calculator: choose context size, KV type and batch size that fit the GPU.
//!
//! Stage one is this analytic plan; stage two (in [`crate::server`]) reads the server's own
//! memory projection from its log and aborts before the weights load if it will not fit.

use crate::hw::Hardware;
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

/// Above this share of the budget a plan is [`Verdict::Tight`].
const TIGHT: f64 = 0.95;

/// The most sub-agents one local server runs beside its conversation ([`local_parallel`]).
pub const AGENTS_MAX: u32 = 24;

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
                    if p.est.gpu_mib > budget as f64 * TIGHT {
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

/// The memory LOW plans a local model with on `hw`: the largest GPU's free memory, or the
/// free RAM when there is no GPU (what [`plan_with`] gets as `gpu_free_mib`).
pub fn free_mib(hw: &Hardware) -> u64 {
    hw.gpu_free_mib().unwrap_or(hw.ram_available / MIB)
}

/// What `plan`'s model takes with `slots` server slots (`-np`) of `plan.n_ctx` each.
/// llama-server splits its context (`-c`) evenly between its slots, so every slot keeping
/// `plan.n_ctx` means a context of `slots * n_ctx`: the KV cache grows with every slot, and
/// so do the sliding-window cache, the recurrent state and the context checkpoints, which
/// are kept per slot. The weights, the projector and the compute buffer are shared. One
/// slot is the plan's own estimate.
pub fn estimate_slots(shape: &ModelShape, plan: &FitPlan, slots: u32) -> MemEstimate {
    let one = &plan.est;
    if slots <= 1 {
        return one.clone();
    }
    let n = f64::from(slots);
    let kv = one.kv_mib * n;
    let swa = mib(shape.swa_bytes(plan.ctk, plan.ctv, plan.n_ubatch, slots, plan.n_ctx));
    let recurrent = one.recurrent_mib * n;
    let checkpoints = f64::from(plan.ctx_checkpoints.unwrap_or(0));
    MemEstimate {
        kv_mib: kv,
        swa_mib: swa,
        recurrent_mib: recurrent,
        gpu_mib: one.weights_mib + kv + swa + recurrent + one.compute_mib + one.projector_mib,
        host_mib: one.host_mib + checkpoints * (recurrent - one.recurrent_mib + swa - one.swa_mib),
        ..one.clone()
    }
}

/// How many sub-agents LOW's own llama-server can run beside the conversation on `hw`, each
/// in a server slot of its own with the conversation's window: the most `k` for which
/// `k + 1` slots of `one.n_ctx` (with `one`'s KV cache type) fit in `one`'s budget (the free
/// GPU memory, or free RAM without a GPU, less the headroom) without going into the
/// [`Verdict::Tight`] band, at most half the CPU threads (at least one) and at most
/// [`AGENTS_MAX`]. `one` is the one-slot plan for the model; 0 when it is not
/// [`Verdict::Fits`] or no second slot fits.
pub fn local_parallel(hw: &Hardware, shape: &ModelShape, one: &FitPlan) -> u32 {
    if one.verdict != Verdict::Fits {
        return 0;
    }
    let threads = u32::try_from(hw.cpu_threads / 2).unwrap_or(u32::MAX).max(1);
    let room = one.budget_mib as f64 * TIGHT;
    let mut agents = 0;
    for k in 1..=threads.min(AGENTS_MAX) {
        if estimate_slots(shape, one, k + 1).gpu_mib > room {
            break;
        }
        agents = k;
    }
    agents
}

impl FitPlan {
    /// This plan with `slots` server slots of its `n_ctx` each ([`estimate_slots`]), and a
    /// note that says so; the context and the KV cache type stay the one-slot plan's.
    pub fn with_slots(&self, shape: &ModelShape, slots: u32) -> FitPlan {
        let mut p = self.clone();
        if slots <= 1 {
            return p;
        }
        p.est = estimate_slots(shape, self, slots);
        if p.est.gpu_mib > p.budget_mib as f64 * TIGHT {
            p.verdict = Verdict::Tight;
        }
        p.notes.push(format!(
            "{} slots of {} ctx: the conversation and {} sub-agents at once",
            slots,
            self.n_ctx,
            slots - 1
        ));
        p
    }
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
        self.server_args_slots(model, mmproj, probe, 1)
    }

    /// [`FitPlan::server_args_with`] for a server of `slots` slots (`-np`), each with the
    /// plan's `n_ctx`: the context (`-c`) is `slots * n_ctx`, as llama-server divides it
    /// between them. One slot gives the same arguments as [`FitPlan::server_args_with`].
    pub fn server_args_slots(
        &self,
        model: &Path,
        mmproj: Option<&Path>,
        probe: Option<&BinaryProbe>,
        slots: u32,
    ) -> Vec<String> {
        let slots = slots.max(1);
        let has = |f: &str| probe.map(|p| p.supports(f)).unwrap_or(true);
        let mut a: Vec<String> = vec!["-m".into(), model.display().to_string()];
        if let Some(p) = mmproj {
            a.extend([MMPROJ.into(), p.display().to_string()]);
        }
        a.extend([
            "-c".into(),
            (u64::from(self.n_ctx) * u64::from(slots)).to_string(),
            "-ngl".into(),
            "99".into(),
            "-np".into(),
            slots.to_string(),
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

    /// A dense model of `layers` full-attention layers with `kv_heads` KV heads of 128, a
    /// 128K trained window and `weights_gib` of weights (the 8B and 3B shapes of common
    /// Q4_K_M files).
    fn dense(layers: u32, kv_heads: u32, weights_gib: f64) -> ModelShape {
        let weights = (weights_gib * crate::GIB as f64) as u64;
        let mut s = ModelShape {
            arch: "llama".into(),
            name: None,
            n_layer: layers,
            n_ctx_train: 131_072,
            n_embd: 4096,
            n_head: 32,
            n_head_kv: vec![kv_heads; layers as usize],
            key_len: 128,
            val_len: 128,
            key_len_swa: 128,
            val_len_swa: 128,
            layers: vec![crate::shape::LayerKind::Full; layers as usize],
            passes: vec![1; layers as usize],
            swa_window: None,
            recurrent_state_bytes: 0,
            expert_count: None,
            expert_used: None,
            weights_bytes: weights,
            gpu_weights_bytes: weights - 300 * MIB,
            file_size: weights,
            template: Default::default(),
        };
        s.template.present = true;
        s
    }

    fn machine(threads: usize, ram_gib: u64, gpu_free_mib: Option<(u64, bool)>) -> Hardware {
        Hardware {
            os: "test".into(),
            os_version: String::new(),
            arch: "aarch64".into(),
            cpu: String::new(),
            cpu_threads: threads,
            ram_total: ram_gib * crate::GIB,
            ram_available: ram_gib * crate::GIB * 3 / 4,
            swap_total: 0,
            swap_used: 0,
            apple_silicon: false,
            gpus: gpu_free_mib
                .map(|(free, unified)| crate::hw::Gpu {
                    id: if unified { "MTL0" } else { "CUDA0" }.into(),
                    name: "GPU".into(),
                    backend: if unified {
                        crate::hw::Backend::Metal
                    } else {
                        crate::hw::Backend::Cuda
                    },
                    total_mib: free,
                    free_mib: free,
                    unified,
                })
                .into_iter()
                .collect(),
        }
    }

    /// An Apple Silicon Mac of `ram_gib` with `threads` threads: Metal offers three
    /// quarters of the memory.
    fn mac(ram_gib: u64, threads: usize) -> Hardware {
        machine(threads, ram_gib, Some((ram_gib * 1024 * 3 / 4, true)))
    }

    fn agents_on(hw: &Hardware, shape: &ModelShape, ctx: Option<u32>) -> (u32, FitPlan) {
        let prefs = FitPrefs {
            want_ctx: ctx,
            ..Default::default()
        };
        let one = plan(shape, free_mib(hw), &prefs);
        (local_parallel(hw, shape, &one), one)
    }

    #[test]
    fn sub_agents_on_this_computer_follow_memory_cores_and_the_model() {
        let eight_b = dense(32, 8, 4.6);
        let three_b = dense(36, 2, 1.8);
        // (machine, sub-agents beside the conversation with the 8B at its default 64K and
        // at 32K, then the 3B the same).
        let table = [
            ("8 GB Mac", mac(8, 8), [0, 0, 0, 1]),
            ("16 GB Mac", mac(16, 10), [0, 0, 2, 5]),
            ("36 GB Mac", mac(36, 12), [1, 3, 6, 6]),
            ("128 GB Mac", mac(128, 16), [8, 8, 8, 8]),
            (
                "24 GB GPU",
                machine(32, 64, Some((23_500, false))),
                [1, 3, 7, 15],
            ),
            ("CPU only", machine(16, 64, None), [3, 8, 8, 8]),
        ];
        for (name, hw, want) in &table {
            let mut got = [0; 4];
            for (i, (shape, ctx)) in [
                (&eight_b, None),
                (&eight_b, Some(32_768)),
                (&three_b, None),
                (&three_b, Some(32_768)),
            ]
            .into_iter()
            .enumerate()
            {
                let (n, one) = agents_on(hw, shape, ctx);
                got[i] = n;
                if n > 0 {
                    // Every slot keeps the one-slot plan's window and KV type, and the
                    // whole server stays out of the tight band.
                    let all = one.with_slots(shape, n + 1);
                    assert_eq!((all.n_ctx, all.ctk), (one.n_ctx, one.ctk), "{name}");
                    assert_eq!(all.verdict, Verdict::Fits, "{name}");
                    assert!(all.est.gpu_mib <= all.budget_mib as f64 * TIGHT, "{name}");
                    // One more would not fit, unless the cores or 24 held it.
                    let cap = (hw.cpu_threads as u32 / 2).clamp(1, AGENTS_MAX);
                    if n < cap {
                        let more = estimate_slots(shape, &one, n + 2);
                        assert!(more.gpu_mib > one.budget_mib as f64 * TIGHT, "{name}");
                    }
                }
            }
            assert_eq!(&got, want, "{name}");
        }
    }

    #[test]
    fn at_most_twenty_four_and_none_when_the_one_slot_plan_is_tight() {
        let three_b = dense(36, 2, 1.8);
        let big = machine(96, 512, Some((400_000, true)));
        assert_eq!(agents_on(&big, &three_b, Some(32_768)).0, AGENTS_MAX);
        let few_cores = machine(2, 512, Some((400_000, true)));
        assert_eq!(agents_on(&few_cores, &three_b, Some(32_768)).0, 1);
        // A conversation that only just fits leaves no room for a sub-agent's slot.
        let mut one = agents_on(&big, &three_b, Some(32_768)).1;
        one.verdict = Verdict::Tight;
        assert_eq!(local_parallel(&big, &three_b, &one), 0);
    }

    #[test]
    fn slots_multiply_the_context_and_what_each_slot_keeps() {
        let shape = bonsai();
        let one = plan(&shape, 64_000, &FitPrefs::default());
        assert_eq!(estimate_slots(&shape, &one, 1), one.est);
        let three = estimate_slots(&shape, &one, 3);
        assert!((three.kv_mib - 3.0 * one.est.kv_mib).abs() < 1e-6);
        assert!((three.recurrent_mib - 3.0 * one.est.recurrent_mib).abs() < 1e-6);
        assert_eq!(three.weights_mib, one.est.weights_mib);
        assert_eq!(three.compute_mib, one.est.compute_mib);
        let more = three.gpu_mib - one.est.gpu_mib;
        let want = 2.0 * (one.est.kv_mib + one.est.recurrent_mib);
        assert!((more - want).abs() < 1e-6, "{more} vs {want}");
        assert!(
            three.host_mib > one.est.host_mib,
            "checkpoints are kept per slot"
        );
        let with = one.with_slots(&shape, 3);
        assert_eq!(with.n_ctx, one.n_ctx);
        assert!(
            with.notes.iter().any(|n| n.contains("3 slots")),
            "{:?}",
            with.notes
        );
    }

    #[test]
    fn one_slot_launches_exactly_as_before_and_more_split_a_larger_context() {
        let p = plan(&bonsai(), 12_123, &FitPrefs::default());
        let m = Path::new("/m.gguf");
        let before = p.server_args(m, None);
        assert_eq!(p.server_args_slots(m, None, None, 1), before);
        assert_eq!(p.server_args_slots(m, None, None, 0), before);
        let at = |args: &[String], flag: &str| {
            let i = args.iter().position(|a| a == flag).unwrap();
            args[i + 1].clone()
        };
        assert_eq!(at(&before, "-np"), "1");
        assert_eq!(at(&before, "-c"), "65536");
        let four = p.server_args_slots(m, None, None, 4);
        assert_eq!(at(&four, "-np"), "4");
        assert_eq!(at(&four, "-c"), (65_536 * 4).to_string());
        // Nothing else changes.
        let strip = |a: &[String]| {
            a.iter()
                .filter(|x| !["4", "1", "65536", "262144"].contains(&x.as_str()))
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(strip(&four), strip(&before));
    }
}
