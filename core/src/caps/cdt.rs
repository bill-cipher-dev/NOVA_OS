#![allow(dead_code)]

// NOVA_OS - core/src/caps/cdt.rs
// Capability Derivation Tree (CDT) Node & Derivation Tracking

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CdtNode {
    pub cap_id: u64,
    pub parent_id: Option<u64>,
    pub depth: usize,
}

impl CdtNode {
    pub const fn new(cap_id: u64, parent_id: Option<u64>, depth: usize) -> Self {
        Self { cap_id, parent_id, depth }
    }
}
