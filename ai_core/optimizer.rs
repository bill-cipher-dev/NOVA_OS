use crate::ai_kernel::predictor::{DeadlockRisk, HealthPrediction, OomRisk};
use crate::spinlock::Spinlock;
use super::inference_engine::InferenceOutput;
use super::security_sentinel::SentinelAction;

#[derive(Debug, Clone, Copy)]
pub struct OptimizationPlan {
    pub recommended_slice_ticks: u32,
    pub reclaim_memory: bool,
    pub throttle_ipc: bool,
    pub isolate_pid: Option<u64>,
    pub ema_risk_score: u32,
}

pub struct SystemOptimizer {
    ema_risk_fp16: u32, // Fixed-point EMA scaled by 16
    cycles: u64,
}

impl SystemOptimizer {
    pub const fn new() -> Self {
        Self {
            ema_risk_fp16: 0,
            cycles: 0,
        }
    }

    pub fn optimize(&mut self, health: &HealthPrediction, infer: &InferenceOutput) -> OptimizationPlan {
        self.cycles = self.cycles.saturating_add(1);

        let sample_fp16 = infer.risk_score.saturating_mul(16);
        self.ema_risk_fp16 = ((self.ema_risk_fp16.saturating_mul(3)) + sample_fp16) / 4;
        let ema_risk = self.ema_risk_fp16 / 16;

        let reclaim_memory = matches!(health.oom, OomRisk::Elevated | OomRisk::Critical);
        let throttle_ipc = matches!(health.deadlock, DeadlockRisk::Elevated | DeadlockRisk::Critical)
            || infer.risk_score >= 31;

        let isolate_pid = match infer.action {
            SentinelAction::IsolateService | SentinelAction::HaltAndRecover => Some(infer.pid),
            _ => None,
        };

        let mut slice_ticks: u32 = 8;
        if matches!(health.deadlock, DeadlockRisk::Critical) {
            slice_ticks = 2;
        } else if ema_risk >= 61 {
            slice_ticks = 3;
        } else if reclaim_memory {
            slice_ticks = 4;
        } else if infer.risk_score == 0 && health.ready_count <= 2 {
            slice_ticks = 12;
        }

        OptimizationPlan {
            recommended_slice_ticks: slice_ticks,
            reclaim_memory,
            throttle_ipc,
            isolate_pid,
            ema_risk_score: ema_risk,
        }
    }

    pub fn cycle_count(&self) -> u64 {
        self.cycles
    }
}

pub static GLOBAL_SYSTEM_OPTIMIZER: Spinlock<SystemOptimizer> = Spinlock::new(SystemOptimizer::new());
