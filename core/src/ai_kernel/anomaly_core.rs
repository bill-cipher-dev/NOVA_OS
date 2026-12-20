use crate::ai_core::{GLOBAL_AUDIT_PIPELINE, TensorEngine, FEATURE_DIM};
use super::predictor;

pub fn record_syscall(pid: u64, syscall_num: u64, status_err: bool) -> u32 {
    let mut snapshot_count: u64 = 1;
    let mut snapshot_denied: u32 = if status_err { 1 } else { 0 };

    let (oom_risk, _) = predictor::predict_oom();
    let (deadlock_risk, _, _) = predictor::predict_deadlock();

    let updated = super::with_arena(|arena| {
        arena.total_syscalls = arena.total_syscalls.saturating_add(1);
        arena.oom_risk = oom_risk as u8;
        arena.deadlock_risk = deadlock_risk as u8;

        let mut slot_idx = None;
        for i in 0..super::MAX_TRACKED_PIDS {
            if arena.per_pid[i].pid == pid {
                slot_idx = Some(i);
                break;
            }
            if arena.per_pid[i].pid == 0 && slot_idx.is_none() {
                slot_idx = Some(i);
            }
        }

        let idx = slot_idx.unwrap_or((pid as usize) % super::MAX_TRACKED_PIDS);
        let entry = &mut arena.per_pid[idx];
        if entry.pid != pid {
            entry.pid = pid;
            entry.syscall_count = 0;
            entry.denied_count = 0;
            entry.risk_score = 0;
            entry.quarantined = 0;
        }
        entry.syscall_count = entry.syscall_count.saturating_add(1);
        if status_err {
            entry.denied_count = entry.denied_count.saturating_add(1);
        }
        entry.last_syscall = syscall_num as u16;
        snapshot_count = entry.syscall_count;
        snapshot_denied = entry.denied_count;
        idx
    });

    let rate_feat = core::cmp::min(snapshot_count / 32, 12) as i8;
    let mem_feat = (oom_risk as i8) * 5;
    let ipc_feat = if syscall_num == 3 || syscall_num == 4 || syscall_num == 18 || syscall_num == 19 {
        core::cmp::min(snapshot_count / 64, 8) as i8
    } else {
        0
    };
    let priv_feat = core::cmp::min(snapshot_denied * 4, 15) as i8;
    let dead_feat = (deadlock_risk as i8) * 5;

    let features: [i8; FEATURE_DIM] = [
        rate_feat,
        0,
        mem_feat,
        ipc_feat,
        dead_feat,
        priv_feat,
        if status_err { 4 } else { 0 },
        0,
    ];

    let risk = TensorEngine::infer_risk_score(&features);

    if let Some(idx) = updated {
        super::with_arena(|arena| {
            arena.per_pid[idx].risk_score = core::cmp::min(risk, 100) as u8;
            if risk >= 61 {
                arena.total_anomalies = arena.total_anomalies.saturating_add(1);
            }
            if risk >= 86 {
                arena.per_pid[idx].quarantined = 1;
            }
        });
    }

    if risk >= 61 {
        GLOBAL_AUDIT_PIPELINE.lock().log_decision(
            pid,
            risk,
            if risk >= 86 { 2 } else { 1 },
            "AI_KERNEL_SYSCALL_ANOMALY",
        );
    }

    risk
}

pub fn is_pid_quarantined(pid: u64) -> bool {
    super::with_arena(|arena| {
        for entry in arena.per_pid.iter() {
            if entry.pid == pid {
                return entry.quarantined != 0;
            }
        }
        false
    })
    .unwrap_or(false)
}
