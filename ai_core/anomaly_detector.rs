use super::tensor_engine::FEATURE_DIM;
use crate::spinlock::Spinlock;

pub const MAX_TRACKED_PROCS: usize = 8;

#[derive(Clone, Copy, Debug)]
pub struct ProcessMetrics {
    pub pid: u64,
    pub syscall_count: u32,
    pub ipc_sent_count: u32,
    pub memory_allocs: u32,
    pub permission_faults: u32,
}

impl ProcessMetrics {
    pub const fn new(pid: u64) -> Self {
        Self {
            pid,
            syscall_count: 0,
            ipc_sent_count: 0,
            memory_allocs: 0,
            permission_faults: 0,
        }
    }
}

pub struct AnomalyDetector {
    metrics: [Option<ProcessMetrics>; MAX_TRACKED_PROCS],
    count: usize,
}

impl AnomalyDetector {
    pub const fn new() -> Self {
        Self {
            metrics: [const { None }; MAX_TRACKED_PROCS],
            count: 0,
        }
    }

    pub fn get_or_create(&mut self, pid: u64) -> &mut ProcessMetrics {
        let mut found_idx = None;
        for (i, slot) in self.metrics.iter().enumerate() {
            if let Some(m) = slot {
                if m.pid == pid {
                    found_idx = Some(i);
                    break;
                }
            }
        }
        if let Some(idx) = found_idx {
            return self.metrics[idx].as_mut().unwrap();
        }

        let mut empty_idx = None;
        for (i, slot) in self.metrics.iter().enumerate() {
            if slot.is_none() {
                empty_idx = Some(i);
                break;
            }
        }
        if let Some(idx) = empty_idx {
            self.metrics[idx] = Some(ProcessMetrics::new(pid));
            self.count += 1;
            return self.metrics[idx].as_mut().unwrap();
        }

        self.metrics[0] = Some(ProcessMetrics::new(pid));
        self.metrics[0].as_mut().unwrap()
    }

    pub fn record_syscall(&mut self, pid: u64) {
        let m = self.get_or_create(pid);
        m.syscall_count = m.syscall_count.saturating_add(1);
    }

    pub fn record_ipc(&mut self, pid: u64) {
        let m = self.get_or_create(pid);
        m.ipc_sent_count = m.ipc_sent_count.saturating_add(1);
    }

    pub fn record_fault(&mut self, pid: u64) {
        let m = self.get_or_create(pid);
        m.permission_faults = m.permission_faults.saturating_add(1);
    }

    pub fn extract_features(&mut self, pid: u64) -> [i8; FEATURE_DIM] {
        let m = self.get_or_create(pid);
        let mut feats = [0i8; FEATURE_DIM];

        feats[0] = core::cmp::min(127, (m.syscall_count / 10) as i8);
        feats[1] = core::cmp::min(127, (m.ipc_sent_count / 5) as i8);
        feats[2] = if m.syscall_count > 0 {
            core::cmp::min(127, ((m.ipc_sent_count * 50) / m.syscall_count) as i8)
        } else {
            0
        };
        feats[3] = core::cmp::min(127, (m.memory_allocs / 2) as i8);
        feats[4] = core::cmp::min(127, (m.permission_faults * 40) as i8);
        feats[5] = if m.permission_faults > 0 { 60 } else { 0 };
        feats[6] = if m.syscall_count > 500 { 80 } else { 0 };
        feats[7] = if m.ipc_sent_count > 1000 { 90 } else { 0 };

        feats
    }
}

pub static GLOBAL_ANOMALY_DETECTOR: Spinlock<AnomalyDetector> = Spinlock::new(AnomalyDetector::new());
