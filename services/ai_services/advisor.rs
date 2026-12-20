#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u64)]
pub enum AdviceCode {
    NominalContinue = 0,
    ThrottleSyscalls = 1,
    ReclaimIdleMemory = 2,
    IsolateService = 3,
    TriggerRecoveryVault = 4,
}

pub struct SystemAdvisor {
    pub recommendations_issued: u64,
}

impl SystemAdvisor {
    pub const fn new() -> Self {
        Self {
            recommendations_issued: 0,
        }
    }

    // Thresholds aligned with .config/ai_policies.yaml
    pub fn recommend(&mut self, risk_score: u32, oom_pressure: u32, deadlock_flag: bool) -> AdviceCode {
        self.recommendations_issued = self.recommendations_issued.saturating_add(1);
        if risk_score >= 86 || deadlock_flag {
            AdviceCode::TriggerRecoveryVault
        } else if risk_score >= 61 {
            AdviceCode::IsolateService
        } else if oom_pressure >= 2 {
            AdviceCode::ReclaimIdleMemory
        } else if risk_score >= 31 {
            AdviceCode::ThrottleSyscalls
        } else {
            AdviceCode::NominalContinue
        }
    }
}
