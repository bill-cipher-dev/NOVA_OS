#![allow(dead_code)]

// NOVA_OS - core/src/caps/revoke.rs
// Hierarchical Revocation Engine (Cascading Tree Revocation)

pub fn is_descendant_depth(depth: usize) -> bool {
    depth > 0
}
