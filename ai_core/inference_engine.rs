use super::anomaly_detector::GLOBAL_ANOMALY_DETECTOR;
use super::audit_pipeline::GLOBAL_AUDIT_PIPELINE;
use super::security_sentinel::{RiskLevel, SecuritySentinel, SentinelAction};
use super::tensor_engine::{FEATURE_DIM, TensorEngine};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InferenceModelId {
    KernelBehavioral,
    MemoryPressure,
    IpcFlood,
}

#[derive(Debug, Clone, Copy)]
pub struct InferenceOutput {
    pub pid: u64,
    pub model: InferenceModelId,
    pub risk_score: u32,
    pub confidence_pct: u32,
    pub level: RiskLevel,
    pub action: SentinelAction,
}

pub struct InferenceEngine;

impl InferenceEngine {
    pub fn run_for_pid(pid: u64, model: InferenceModelId) -> InferenceOutput {
        let features = {
            let mut detector = GLOBAL_ANOMALY_DETECTOR.lock();
            detector.extract_features(pid)
        };
        Self::run_features(pid, model, &features)
    }

    pub fn run_features(
        pid: u64,
        model: InferenceModelId,
        features: &[i8; FEATURE_DIM],
    ) -> InferenceOutput {
        let risk_score = TensorEngine::infer_risk_score(features);
        let (level, action) = SecuritySentinel::classify_risk(risk_score);

        let mut energy: u32 = 0;
        for &f in features.iter() {
            energy = energy.saturating_add(f.unsigned_abs() as u32);
        }
        let dist_from_mid = if risk_score >= 50 {
            risk_score - 50
        } else {
            50 - risk_score
        };
        let confidence_pct = core::cmp::min(100, 60 + (dist_from_mid / 2) + core::cmp::min(energy / 8, 15));

        if risk_score >= 31 {
            let action_code = match action {
                SentinelAction::MonitorOnly => 0,
                SentinelAction::AlertAndLog => 1,
                SentinelAction::IsolateService => 2,
                SentinelAction::HaltAndRecover => 3,
            };
            GLOBAL_AUDIT_PIPELINE
                .lock()
                .log_decision(pid, risk_score, action_code, "AI_CORE_INFERENCE_ALERT");
        }

        InferenceOutput {
            pid,
            model,
            risk_score,
            confidence_pct,
            level,
            action,
        }
    }
}
