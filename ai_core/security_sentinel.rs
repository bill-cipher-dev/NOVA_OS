use super::anomaly_detector::GLOBAL_ANOMALY_DETECTOR;
use super::tensor_engine::TensorEngine;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiskLevel {
    Low,
    Medium,
    High,
    Critical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SentinelAction {
    MonitorOnly,
    AlertAndLog,
    IsolateService,
    HaltAndRecover,
}

#[derive(Clone, Copy, Debug)]
pub struct SentinelDecision {
    pub pid: u64,
    pub risk_score: u32,
    pub risk_level: RiskLevel,
    pub action: SentinelAction,
}

pub struct SecuritySentinel;

impl SecuritySentinel {
    pub fn classify_risk(score: u32) -> (RiskLevel, SentinelAction) {
        match score {
            0..=30 => (RiskLevel::Low, SentinelAction::MonitorOnly),
            31..=60 => (RiskLevel::Medium, SentinelAction::AlertAndLog),
            61..=85 => (RiskLevel::High, SentinelAction::IsolateService),
            _ => (RiskLevel::Critical, SentinelAction::HaltAndRecover),
        }
    }

    pub fn evaluate_process(pid: u64) -> SentinelDecision {
        let features = {
            let mut detector = GLOBAL_ANOMALY_DETECTOR.lock();
            detector.extract_features(pid)
        };
        let risk_score = TensorEngine::infer_risk_score(&features);
        let (risk_level, action) = Self::classify_risk(risk_score);
        SentinelDecision {
            pid,
            risk_score,
            risk_level,
            action,
        }
    }
}
