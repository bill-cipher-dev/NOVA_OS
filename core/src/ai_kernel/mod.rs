pub mod ai_scheduler;
pub mod anomaly_core;
pub mod predictor;

use crate::spinlock::Spinlock;
use core::sync::atomic::{AtomicBool, Ordering};

extern "C" {
    static __ai_reserved_start: u8;
    static __ai_reserved_end: u8;
}

pub const AI_ARENA_MAGIC: u64 = 0x4E4F_5641_4149_4B31; // "NOVAAIK1"
pub const MAX_TRACKED_PIDS: usize = 16;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct PidTelemetry {
    pub pid: u64,
    pub syscall_count: u64,
    pub denied_count: u32,
    pub last_syscall: u16,
    pub risk_score: u8,
    pub quarantined: u8,
}

impl PidTelemetry {
    pub const fn empty() -> Self {
        Self {
            pid: 0,
            syscall_count: 0,
            denied_count: 0,
            last_syscall: 0,
            risk_score: 0,
            quarantined: 0,
        }
    }
}

#[repr(C)]
pub struct AiKernelArena {
    pub magic: u64,
    pub capacity_bytes: u64,
    pub oom_risk: u8,
    pub deadlock_risk: u8,
    pub reserved_pad: [u8; 6],
    pub total_syscalls: u64,
    pub total_anomalies: u64,
    pub per_pid: [PidTelemetry; MAX_TRACKED_PIDS],
}

static AI_ARENA_LOCK: Spinlock<()> = Spinlock::new(());
static AI_ARENA_READY: AtomicBool = AtomicBool::new(false);

pub fn arena_bounds() -> (u64, u64) {
    let start = unsafe { &__ai_reserved_start as *const u8 as u64 };
    let end = unsafe { &__ai_reserved_end as *const u8 as u64 };
    (start, end)
}

pub fn init() -> bool {
    let (start, end) = arena_bounds();
    let size = end.saturating_sub(start);
    if size < core::mem::size_of::<AiKernelArena>() as u64 || start == 0 {
        return false;
    }

    let _guard = AI_ARENA_LOCK.lock();
    let arena = unsafe { &mut *(start as *mut AiKernelArena) };
    arena.magic = AI_ARENA_MAGIC;
    arena.capacity_bytes = size;
    arena.oom_risk = 0;
    arena.deadlock_risk = 0;
    arena.reserved_pad = [0u8; 6];
    arena.total_syscalls = 0;
    arena.total_anomalies = 0;
    arena.per_pid = [PidTelemetry::empty(); MAX_TRACKED_PIDS];

    AI_ARENA_READY.store(true, Ordering::Release);
    true
}

pub fn with_arena<R>(f: impl FnOnce(&mut AiKernelArena) -> R) -> Option<R> {
    if !AI_ARENA_READY.load(Ordering::Acquire) {
        return None;
    }
    let (start, _) = arena_bounds();
    let _guard = AI_ARENA_LOCK.lock();
    let arena = unsafe { &mut *(start as *mut AiKernelArena) };
    if arena.magic != AI_ARENA_MAGIC {
        return None;
    }
    Some(f(arena))
}
