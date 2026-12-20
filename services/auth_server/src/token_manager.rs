#![allow(dead_code)]

// NOVA_OS - services/auth_server/src/token_manager.rs
//
// إدارة رموز الاعتماد وأختام القدرات (Capability Badges)

pub const MAX_TOKENS: usize = 16;
pub const ROOT_BADGE: u64 = 0xCAFE_BABE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthError {
    TableFull,
    TokenNotFound,
    Unauthorized,
    Expired,
}

#[derive(Clone, Copy, Debug)]
pub struct AuthToken {
    pub user_id: u64,
    pub badge:   u64,
    pub rights:  u32,
    pub valid:   bool,
}

pub struct TokenManager {
    tokens: [Option<AuthToken>; MAX_TOKENS],
    count:  usize,
}

impl TokenManager {
    pub const fn new() -> Self {
        Self {
            tokens: [const { None }; MAX_TOKENS],
            count: 0,
        }
    }

    /// صك ختم قدرة أمني جديد (Minting Badge)
    pub fn mint(&mut self, user_id: u64, badge: u64, rights: u32) -> Result<u64, AuthError> {
        if self.count >= MAX_TOKENS {
            return Err(AuthError::TableFull);
        }

        let token = AuthToken {
            user_id,
            badge,
            rights,
            valid: true,
        };

        for slot in self.tokens.iter_mut() {
            if slot.is_none() {
                *slot = Some(token);
                self.count += 1;
                return Ok(badge);
            }
        }
        Err(AuthError::TableFull)
    }

    /// التحقق من صلاحية ختم القدرة
    pub fn verify(&self, badge: u64) -> bool {
        for slot in self.tokens.iter() {
            if let Some(token) = slot {
                if token.badge == badge && token.valid {
                    return true;
                }
            }
        }
        false
    }

    /// إلغاء صلاحية ختم قدرة فوراً
    pub fn revoke(&mut self, badge: u64) -> bool {
        for slot in self.tokens.iter_mut() {
            if let Some(token) = slot {
                if token.badge == badge {
                    token.valid = false;
                    return true;
                }
            }
        }
        false
    }
}
