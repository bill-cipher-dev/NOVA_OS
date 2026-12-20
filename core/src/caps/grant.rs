#![allow(dead_code)]

// NOVA_OS - core/src/caps/grant.rs
// Capability Delegation, Badging & Transfer Mechanisms

pub use super::capability::{Capability, Rights};
pub use super::space::{CapTable, Handle};

pub fn check_grant_permission(cap: &Capability) -> bool {
    cap.rights().contains(Rights::GRANT)
}
