#![allow(dead_code)]

// NOVA_OS - services/auth_server/src/policy_engine.rs
//
// محرك سياسات الأمان وحراسة القائمة البيضاء وفق دستور .config/kernel_security.policy

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessRole {
    InitSupervisor,
    VfsDaemon,
    AuthDaemon,
    UserShell,
    SentinelWatchdog,
    Untrusted,
}

pub struct PolicyEngine;

impl PolicyEngine {
    /// فحص القائمة البيضاء للعمليات المسموح بها في مساحة المستخدم
    pub fn check_whitelist(pid: u64) -> (bool, ProcessRole) {
        match pid {
            1   => (true, ProcessRole::InitSupervisor),
            201 => (true, ProcessRole::VfsDaemon),
            202 => (true, ProcessRole::AuthDaemon),
            203 => (true, ProcessRole::UserShell),
            300 => (true, ProcessRole::SentinelWatchdog),
            _   => (false, ProcessRole::Untrusted),
        }
    }

    /// فحص هل يُسمح للعملية بطلب ختم المشرف (Root Badge)
    pub fn allow_root_badge(pid: u64) -> bool {
        match pid {
            1 | 202 | 203 => true,
            _ => false,
        }
    }
}
