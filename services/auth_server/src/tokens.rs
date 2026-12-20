// NOVA_OS - services/auth_server/src/tokens.rs
// Security Capability Tokens & Badges (e.g. 0xCAFE_BABE)

#![no_std]
#![allow(dead_code)]

pub const ROOT_BADGE: u64 = 0xCAFE_BABE;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AuthToken {
    pub user_id: u64,
    pub badge: u64,
    pub rights: u32,
    pub valid: bool,
}

impl AuthToken {
    pub const fn new_root() -> Self {
        Self {
            user_id: 0,
            badge: ROOT_BADGE,
            rights: 0xFFFFFFFF,
            valid: true,
        }
    }

    pub fn is_root(&self) -> bool {
        self.valid && self.badge == ROOT_BADGE
    }
}
