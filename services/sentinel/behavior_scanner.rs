pub const MAX_BEHAVIOR_SLOTS: usize = 8;

#[derive(Clone, Copy)]
pub struct BehaviorProfile {
    pub pid: u64,
    pub syscall_rate: u32,
    pub mem_growth_mb: u32,
    pub ipc_rate: u32,
    pub cap_denials: u32,
    pub last_risk: u32,
}

impl BehaviorProfile {
    pub const fn empty() -> Self {
        Self {
            pid: 0,
            syscall_rate: 0,
            mem_growth_mb: 0,
            ipc_rate: 0,
            cap_denials: 0,
            last_risk: 0,
        }
    }
}

pub struct BehaviorScanner {
    profiles: [BehaviorProfile; MAX_BEHAVIOR_SLOTS],
}

impl BehaviorScanner {
    pub const fn new() -> Self {
        Self {
            profiles: [BehaviorProfile::empty(); MAX_BEHAVIOR_SLOTS],
        }
    }

    pub fn record_telemetry(
        &mut self,
        pid: u64,
        syscall_delta: u32,
        mem_mb: u32,
        ipc_delta: u32,
        cap_denied: bool,
    ) -> u32 {
        let mut target_idx = None;
        for i in 0..MAX_BEHAVIOR_SLOTS {
            if self.profiles[i].pid == pid {
                target_idx = Some(i);
                break;
            }
            if self.profiles[i].pid == 0 && target_idx.is_none() {
                target_idx = Some(i);
            }
        }

        let idx = target_idx.unwrap_or((pid as usize) % MAX_BEHAVIOR_SLOTS);
        let p = &mut self.profiles[idx];
        if p.pid != pid {
            *p = BehaviorProfile::empty();
            p.pid = pid;
        }
        p.syscall_rate = p.syscall_rate.saturating_add(syscall_delta);
        p.mem_growth_mb = mem_mb;
        p.ipc_rate = p.ipc_rate.saturating_add(ipc_delta);
        if cap_denied {
            p.cap_denials = p.cap_denials.saturating_add(1);
        }

        let risk = Self::score_profile(p);
        p.last_risk = risk;
        risk
    }

    // Thresholds aligned with .config/ai_policies.yaml (500 syscalls, 50 MB, 1000 IPC)
    fn score_profile(p: &BehaviorProfile) -> u32 {
        let mut score: u32 = 0;
        if p.syscall_rate > 500 {
            score = score.saturating_add(30);
        } else {
            score = score.saturating_add((p.syscall_rate * 20) / 500);
        }

        if p.mem_growth_mb > 50 {
            score = score.saturating_add(30);
        } else {
            score = score.saturating_add((p.mem_growth_mb * 15) / 50);
        }

        if p.ipc_rate > 1000 {
            score = score.saturating_add(25);
        } else {
            score = score.saturating_add((p.ipc_rate * 15) / 1000);
        }

        score = score.saturating_add(core::cmp::min(p.cap_denials.saturating_mul(15), 40));
        core::cmp::min(score, 100)
    }
}
