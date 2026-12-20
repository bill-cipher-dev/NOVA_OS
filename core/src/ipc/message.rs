// NOVA_OS - core/src/ipc/message.rs
//
// بنية رسائل الـ IPC عبر الذاكرة والسجلات.

use alloc::vec::Vec;
use crate::caps::Capability;

/// رسالة IPC -- حمولة بايتات + سجلات موسعة + خيار نقل Capability مُفوَّض + ختم القدرة
pub struct Message {
    pub data: Vec<u8>,
    pub cap: Option<Capability>,
    pub tag: u64,
    pub data0: u64,
    pub data1: u64,
    pub badge: u64,
}

impl Message {
    pub fn new(data: Vec<u8>) -> Self {
        Message {
            data,
            cap: None,
            tag: 0,
            data0: 0,
            data1: 0,
            badge: 0,
        }
    }

    pub fn with_cap(data: Vec<u8>, cap: Capability) -> Self {
        Message {
            data,
            cap: Some(cap),
            tag: 0,
            data0: 0,
            data1: 0,
            badge: 0,
        }
    }

    pub fn new_register(tag: u64, data0: u64, data1: u64, cap: Option<Capability>) -> Self {
        Message {
            data: Vec::new(),
            cap,
            tag,
            data0,
            data1,
            badge: 0,
        }
    }
}

/// تاجات رسائل الخدمات المعرّفة في النظام
pub mod tags {
    pub const VFS_LS:         u64 = 0x0101;
    pub const VFS_CAT:        u64 = 0x0103;
    pub const VFS_MKDIR:      u64 = 0x0105;
    pub const VFS_WRITE:      u64 = 0x0107;
    pub const AUTH_VERIFY:    u64 = 0x0201;
    pub const AUTH_MINT:      u64 = 0x0203;
    pub const SENTINEL_ALERT: u64 = 0x0301;
    pub const SHUTDOWN:       u64 = 0x0999;
}
