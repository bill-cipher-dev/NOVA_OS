use crate::bsot::signature_verifier::Sha256;
use crate::spinlock::Spinlock;

static BOOT_LOG_SEED: &[u8] = include_bytes!("boot_log.bin");

pub const MAX_AUDIT_RECORDS: usize = 32;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AuditRecord {
    pub seq: u32,
    pub stage: u32,
    pub risk_score: u32,
    pub decision: i32,
    pub event_digest: [u8; 32],
    pub chain_hash: [u8; 32],
}

impl AuditRecord {
    pub const fn empty() -> Self {
        Self {
            seq: 0,
            stage: 0,
            risk_score: 0,
            decision: 0,
            event_digest: [0u8; 32],
            chain_hash: [0u8; 32],
        }
    }
}

pub struct SecureBootAudit {
    initialized: bool,
    chain_hash: [u8; 32],
    records: [AuditRecord; MAX_AUDIT_RECORDS],
    count: usize,
}

impl SecureBootAudit {
    pub const fn new() -> Self {
        Self {
            initialized: false,
            chain_hash: [0u8; 32],
            records: [AuditRecord::empty(); MAX_AUDIT_RECORDS],
            count: 0,
        }
    }

    fn ensure_init(&mut self) {
        if self.initialized {
            return;
        }
        if BOOT_LOG_SEED.len() >= 56 && &BOOT_LOG_SEED[0..8] == b"NOVALOG1" {
            self.chain_hash.copy_from_slice(&BOOT_LOG_SEED[24..56]);
        }
        self.initialized = true;
    }

    pub fn append(&mut self, stage: u32, risk_score: u32, decision: i32, event_digest: &[u8; 32]) -> usize {
        self.ensure_init();
        if self.count >= MAX_AUDIT_RECORDS {
            return self.count;
        }

        let seq = (self.count as u32) + 1;
        let mut h = Sha256::new();
        h.update(&self.chain_hash);
        h.update(&seq.to_le_bytes());
        h.update(&stage.to_le_bytes());
        h.update(&risk_score.to_le_bytes());
        h.update(&decision.to_le_bytes());
        h.update(event_digest);
        let next_chain = h.finalize();

        self.chain_hash = next_chain;
        self.records[self.count] = AuditRecord {
            seq,
            stage,
            risk_score,
            decision,
            event_digest: *event_digest,
            chain_hash: next_chain,
        };
        self.count += 1;
        self.count
    }

    pub fn record_count(&self) -> usize {
        self.count
    }

    pub fn current_chain_hash(&self) -> [u8; 32] {
        self.chain_hash
    }
}

pub static GLOBAL_BOOT_AUDIT: Spinlock<SecureBootAudit> = Spinlock::new(SecureBootAudit::new());

#[no_mangle]
pub extern "C" fn bsot_audit_append(
    stage: u32,
    risk_score: u32,
    decision: i32,
    digest_ptr: *const u8,
) -> u32 {
    let mut digest = [0u8; 32];
    if !digest_ptr.is_null() {
        let slice = unsafe { core::slice::from_raw_parts(digest_ptr, 32) };
        digest.copy_from_slice(slice);
    }
    GLOBAL_BOOT_AUDIT.lock().append(stage, risk_score, decision, &digest) as u32
}

#[no_mangle]
pub extern "C" fn bsot_audit_count() -> u32 {
    GLOBAL_BOOT_AUDIT.lock().record_count() as u32
}
