use crate::ai_hooks;

pub const MAX_WATCHED_SERVICES: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WatchState {
    Healthy,
    BlockedWarn,
    Unresponsive,
    Terminated,
}

#[derive(Clone, Copy)]
pub struct WatchedService {
    pub pid: u64,
    pub proc_handle: u64,
    pub cap_handle: u64,
    pub blocked_ticks: u32,
    pub state: WatchState,
}

impl WatchedService {
    pub const fn empty() -> Self {
        Self {
            pid: 0,
            proc_handle: 0,
            cap_handle: 0,
            blocked_ticks: 0,
            state: WatchState::Healthy,
        }
    }
}

pub struct Watchdog {
    services: [WatchedService; MAX_WATCHED_SERVICES],
    count: usize,
    max_blocked_ticks: u32,
}

impl Watchdog {
    pub const fn new(max_blocked_ticks: u32) -> Self {
        Self {
            services: [WatchedService::empty(); MAX_WATCHED_SERVICES],
            count: 0,
            max_blocked_ticks,
        }
    }

    pub fn register(&mut self, pid: u64, proc_handle: u64, cap_handle: u64) -> bool {
        if self.count >= MAX_WATCHED_SERVICES {
            return false;
        }
        self.services[self.count] = WatchedService {
            pid,
            proc_handle,
            cap_handle,
            blocked_ticks: 0,
            state: WatchState::Healthy,
        };
        self.count += 1;
        true
    }

    // Kernel sys_status returns: 0=Ready/Running, 1=Blocked, 2=Terminated, u64::MAX=denied/missing
    pub fn poll_all(&mut self) -> Option<(u64, u64, u64)> {
        let mut incident: Option<(u64, u64, u64)> = None;
        for i in 0..self.count {
            let svc = &mut self.services[i];
            let status = unsafe { ai_hooks::sys_status(svc.proc_handle) };
            match status {
                0 => {
                    svc.blocked_ticks = 0;
                    svc.state = WatchState::Healthy;
                }
                1 => {
                    svc.blocked_ticks = svc.blocked_ticks.saturating_add(1);
                    if svc.blocked_ticks >= self.max_blocked_ticks {
                        svc.state = WatchState::Unresponsive;
                        if incident.is_none() {
                            incident = Some((svc.pid, svc.proc_handle, svc.cap_handle));
                        }
                    } else {
                        svc.state = WatchState::BlockedWarn;
                    }
                }
                2 => {
                    svc.state = WatchState::Terminated;
                    if incident.is_none() {
                        incident = Some((svc.pid, svc.proc_handle, svc.cap_handle));
                    }
                }
                _ => {
                    // Capability not delegated yet or query denied; keep slot passive
                }
            }
        }
        incident
    }
}
