#![allow(dead_code)]

// NOVA_OS - core/src/ipc.rs
//
// واجهة إعادة التصدير لـ IPC (message و endpoint).

pub mod endpoint;
pub mod endpoints;
pub mod message;
pub mod transfer;

pub use endpoint::*;
pub use endpoints::*;
pub use transfer::*;
