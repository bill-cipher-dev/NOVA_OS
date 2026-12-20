// NOVA_OS - core/src/ipc/transfer.rs
// High-Speed Register Transfer & Shared Memory Message Channels

pub use super::message::Message;

#[derive(Copy, Clone, Debug)]
pub struct FastRegisterMessage {
    pub tag: u64,
    pub word0: u64,
    pub word1: u64,
    pub badge: u64,
}

impl FastRegisterMessage {
    pub const fn new(tag: u64, word0: u64, word1: u64, badge: u64) -> Self {
        Self { tag, word0, word1, badge }
    }
}
