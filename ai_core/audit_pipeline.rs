use crate::bsot::Sha256;
use crate::spinlock::Spinlock;

pub const MAX_AUDIT_RECORDS: usize = 32;

#[derive(Clone, Copy, Debug)]
pub struct AuditRecord {
    pub tick: u64,
    pub pid: u64,
    pub risk_score: u32,
    pub action_code: u8,
    pub message: &'static str,
}

pub struct AuditPipeline {
    records: [Option<AuditRecord>; MAX_AUDIT_RECORDS],
    count: usize,
    total_logged: u64,
    ticks: u64,
    chain_hash: [u8; 32],
}

impl AuditPipeline {
    pub const fn new() -> Self {
        Self {
            records: [const { None }; MAX_AUDIT_RECORDS],
            count: 0,
            total_logged: 0,
            ticks: 1,
            chain_hash: [
                0x4E, 0x4F, 0x56, 0x41, 0x5F, 0x41, 0x55, 0x44,
                0x49, 0x54, 0x5F, 0x53, 0x48, 0x41, 0x32, 0x35,
                0x36, 0x5F, 0x43, 0x48, 0x41, 0x49, 0x4E, 0x5F,
                0x56, 0x31, 0x5F, 0x32, 0x30, 0x32, 0x36, 0x01,
            ],
        }
    }

    pub fn log_decision(
        &mut self,
        pid: u64,
        risk_score: u32,
        action_code: u8,
        message: &'static str,
    ) {
        let tick = self.ticks;
        self.ticks += 1;

        let mut h = Sha256::new();
        h.update(&self.chain_hash);
        h.update(&tick.to_le_bytes());
        h.update(&pid.to_le_bytes());
        h.update(&risk_score.to_le_bytes());
        h.update(&[action_code]);
        h.update(message.as_bytes());
        self.chain_hash = h.finalize();

        let rec = AuditRecord {
            tick,
            pid,
            risk_score,
            action_code,
            message,
        };

        let idx = (self.total_logged as usize) % MAX_AUDIT_RECORDS;
        self.records[idx] = Some(rec);
        self.total_logged = self.total_logged.saturating_add(1);
        if self.count < MAX_AUDIT_RECORDS {
            self.count += 1;
        }
    }

    pub fn count(&self) -> usize {
        self.total_logged as usize
    }

    pub fn buffered_count(&self) -> usize {
        self.count
    }

    pub fn chain_hash(&self) -> [u8; 32] {
        self.chain_hash
    }

    pub fn recent_records(&self, out: &mut [Option<AuditRecord>; 8]) -> usize {
        for slot in out.iter_mut() {
            *slot = None;
        }
        let avail = self.count.min(8);
        for i in 0..avail {
            let offset = self.total_logged.saturating_sub((avail - i) as u64);
            let idx = (offset as usize) % MAX_AUDIT_RECORDS;
            out[i] = self.records[idx];
        }
        avail
    }
}

pub static GLOBAL_AUDIT_PIPELINE: Spinlock<AuditPipeline> = Spinlock::new(AuditPipeline::new());
