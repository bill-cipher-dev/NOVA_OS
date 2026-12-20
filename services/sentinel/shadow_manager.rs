#![allow(dead_code)]

pub const MAX_SHADOW_SLOTS: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ShadowRole {
    Unused,
    ActivePrimary,
    WarmStandby,
    Promoted,
    Quarantined,
}

#[derive(Clone, Copy)]
pub struct ShadowPair {
    pub primary_pid: u64,
    pub standby_pid: u64,
    pub primary_cap_handle: u64,
    pub standby_cap_handle: u64,
    pub state: ShadowRole,
    pub failover_count: u32,
}

impl ShadowPair {
    pub const fn empty() -> Self {
        Self {
            primary_pid: 0,
            standby_pid: 0,
            primary_cap_handle: 0,
            standby_cap_handle: 0,
            state: ShadowRole::Unused,
            failover_count: 0,
        }
    }
}

pub struct ShadowManager {
    pairs: [ShadowPair; MAX_SHADOW_SLOTS],
    count: usize,
}

impl ShadowManager {
    pub const fn new() -> Self {
        Self {
            pairs: [ShadowPair::empty(); MAX_SHADOW_SLOTS],
            count: 0,
        }
    }

    pub fn register_pair(
        &mut self,
        primary_pid: u64,
        standby_pid: u64,
        primary_cap_handle: u64,
        standby_cap_handle: u64,
    ) -> bool {
        if self.count >= MAX_SHADOW_SLOTS {
            return false;
        }
        self.pairs[self.count] = ShadowPair {
            primary_pid,
            standby_pid,
            primary_cap_handle,
            standby_cap_handle,
            state: ShadowRole::ActivePrimary,
            failover_count: 0,
        };
        self.count += 1;
        true
    }

    pub fn promote_shadow(&mut self, failed_pid: u64) -> Option<u64> {
        for i in 0..self.count {
            if self.pairs[i].primary_pid == failed_pid && self.pairs[i].state == ShadowRole::ActivePrimary {
                self.pairs[i].state = ShadowRole::Promoted;
                self.pairs[i].failover_count = self.pairs[i].failover_count.saturating_add(1);
                return Some(self.pairs[i].standby_pid);
            }
        }
        None
    }

    pub fn mark_quarantined(&mut self, pid: u64) {
        for i in 0..self.count {
            if self.pairs[i].primary_pid == pid {
                self.pairs[i].state = ShadowRole::Quarantined;
            }
        }
    }
}
