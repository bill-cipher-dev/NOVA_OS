use crate::process::ProcessState;
use crate::scheduler::Scheduler;

pub fn select_next_ready(sched: &Scheduler, from_idx: usize) -> Option<usize> {
    let count = sched.process_len();
    if count == 0 {
        return None;
    }

    let mut fallback: Option<usize> = None;
    for i in 1..=count {
        let candidate = (from_idx + i) % count;
        if let Some(proc) = sched.process_at(candidate) {
            if proc.state == ProcessState::Ready {
                if !super::anomaly_core::is_pid_quarantined(proc.pid) {
                    return Some(candidate);
                }
                if fallback.is_none() {
                    fallback = Some(candidate);
                }
            }
        }
    }

    fallback
}
