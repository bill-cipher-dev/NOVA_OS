// NOVA_OS - core/src/caps.rs
//
// نظام الأمن القائم على القدرات (Capability-Based Security).
// واجهة إعادة التصدير للوحدات الفرعية: capability و space.

pub mod capability;
pub mod space;
pub mod cdt;
pub mod grant;
pub mod revoke;

pub use capability::*;
pub use space::*;
pub use grant::*;
