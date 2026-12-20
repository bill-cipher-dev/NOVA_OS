#![allow(dead_code)]

use crate::process::ProcessState;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeadlockRisk {
    Nominal = 0,
    Elevated = 1,
    Critical = 2,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OomRisk {
    Nominal = 0,
    Elevated = 1,
    Critical = 2,
}

#[derive(Clone, Copy, Debug)]
pub struct HealthPrediction {
    pub deadlock: DeadlockRisk,
    pub oom: OomRisk,
    pub blocked_count: usize,
    pub ready_count: usize,
    pub remaining_kb: u64,
}

pub fn predict_deadlock() -> (DeadlockRisk, usize, usize) {
    let mut states = [(0u64, ProcessState::Terminated); 16];
    let n = crate::scheduler::snapshot_process_states(&mut states);

    let mut ready = 0usize;
    let mut running = 0usize;
    let mut blocked = 0usize;

    for i in 0..n {
        match states[i].1 {
            ProcessState::Ready => ready += 1,
            ProcessState::Running => running += 1,
            ProcessState::Blocked(_) => blocked += 1,
            ProcessState::Terminated => {}
        }
    }

    let risk = if blocked > 0 && ready == 0 && running == 0 {
        DeadlockRisk::Critical
    } else if blocked >= 2 && ready <= 1 {
        DeadlockRisk::Elevated
    } else {
        DeadlockRisk::Nominal
    };

    (risk, blocked, ready)
}

pub fn predict_oom() -> (OomRisk, u64) {
    let rem_bytes = match crate::frame_allocator::remaining_usable_bytes() {
        Some(b) => b,
        None => return (OomRisk::Nominal, 0),
    };
    let rem_kb = rem_bytes / 1024;
    let risk = if rem_kb < 512 {
        OomRisk::Critical
    } else if rem_kb < 2048 {
        OomRisk::Elevated
    } else {
        OomRisk::Nominal
    };
    (risk, rem_kb)
}

pub fn assess_system_health() -> HealthPrediction {
    let (deadlock, blocked_count, ready_count) = predict_deadlock();
    let (oom, remaining_kb) = predict_oom();

    super::with_arena(|arena| {
        arena.deadlock_risk = deadlock as u8;
        arena.oom_risk = oom as u8;
    });

    HealthPrediction {
        deadlock,
        oom,
        blocked_count,
        ready_count,
        remaining_kb,
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SentinelState {
    Normal = 0,
    Watch = 1,
    Alert = 2,
}

impl SentinelState {
    pub fn as_str(&self) -> &'static str {
        match self {
            SentinelState::Normal => "NORMAL",
            SentinelState::Watch => "WATCH",
            SentinelState::Alert => "ALERT",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SentinelPosture {
    pub state: SentinelState,
    pub risk_score: u32,
    pub reason: &'static str,
    pub net_active: bool,
    pub audit_total: usize,
    pub denied_events: usize,
    pub quarantined_pids: usize,
    pub remaining_kb: u64,
}

pub fn assess_sentinel_posture() -> SentinelPosture {
    let health = assess_system_health();
    let net_active = crate::pci::is_network_active() && crate::pci::is_bus_mastering_enabled();

    let (audit_total, denied_events) = {
        let ap = crate::ai_core::GLOBAL_AUDIT_PIPELINE.lock();
        let mut buf = [None; 8];
        let n = ap.recent_records(&mut buf);
        let mut denied = 0usize;
        for i in 0..n {
            if let Some(r) = buf[i] {
                if r.action_code >= 2 {
                    denied += 1;
                }
            }
        }
        (ap.count(), denied)
    };

    let (quarantined_pids, arena_anomalies) = super::with_arena(|arena| {
        let mut q = 0usize;
        for entry in arena.per_pid.iter() {
            if entry.pid != 0 && entry.quarantined != 0 {
                q += 1;
            }
        }
        (q, arena.total_anomalies)
    })
    .unwrap_or((0, 0));

    let mut risk: u32 = 0;
    let mut reason: &'static str = "ALL_GUARDS_NOMINAL";

    if health.oom == OomRisk::Critical {
        risk = risk.max(85);
        reason = "LOW_FREE_RAM_CRITICAL";
    } else if health.deadlock == DeadlockRisk::Critical {
        risk = risk.max(80);
        reason = "DEADLOCK_RISK_CRITICAL";
    } else if quarantined_pids > 0 || arena_anomalies >= 3 {
        risk = risk.max(75);
        reason = "PID_ANOMALY_QUARANTINED";
    } else if denied_events >= 3 {
        risk = risk.max(65);
        reason = "REPEATED_CAP_DENIALS";
    } else {
        if denied_events > 0 {
            risk = risk.saturating_add((denied_events as u32) * 18);
            reason = "CAP_DENIALS_OBSERVED";
        }
        if net_active {
            risk = risk.saturating_add(25);
            if reason == "ALL_GUARDS_NOMINAL" {
                reason = "NET_BM_UNLOCKED_ACTIVE";
            }
        }
        if health.oom == OomRisk::Elevated {
            risk = risk.saturating_add(30);
            if reason == "ALL_GUARDS_NOMINAL" {
                reason = "RAM_PRESSURE_ELEVATED";
            }
        }
    }

    risk = risk.min(100);
    let state = if risk >= 61 {
        SentinelState::Alert
    } else if risk >= 20 {
        SentinelState::Watch
    } else {
        SentinelState::Normal
    };

    SentinelPosture {
        state,
        risk_score: risk,
        reason,
        net_active,
        audit_total,
        denied_events,
        quarantined_pids,
        remaining_kb: health.remaining_kb,
    }
}
