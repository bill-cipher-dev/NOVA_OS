// NOVA_OS - core/src/caps/space.rs
//
// جدول القدرات (CapTable) الخاص بكل عملية، وعمليات التفويض والإلغاء الهرمي.

use alloc::vec::Vec;
use super::capability::{Capability, ObjectId, Rights, next_cap_id};

/// خطأ فحص الصلاحيات
#[derive(Debug, PartialEq, Eq)]
pub enum CapError {
    InvalidHandle,
    InsufficientRights,
}

/// مقبض محلي داخل CapTable خاصة بعملية واحدة
pub type Handle = usize;

/// جدول القدرات الخاص بعملية واحدة
pub struct CapTable {
    entries: Vec<Option<Capability>>,
}

impl CapTable {
    pub fn new() -> Self {
        CapTable {
            entries: Vec::new(),
        }
    }

    /// يُنشئ Capability غير مختوم (badge = 0) ويضيفه للجدول كجذر (parent_id = None).
    pub fn mint(&mut self, object: ObjectId, rights: Rights) -> Handle {
        self.mint_badged(object, rights, 0)
    }

    /// يُنشئ Capability مختوماً بقيمة عتادية محددة (المرحلة 17 و 18).
    pub fn mint_badged(&mut self, object: ObjectId, rights: Rights, badge: u64) -> Handle {
        let cap = Capability::new(
            object,
            rights,
            badge,
            next_cap_id(),
            None,
        );
        for (i, slot) in self.entries.iter_mut().enumerate() {
            if slot.is_none() {
                *slot = Some(cap);
                return i;
            }
        }
        self.entries.push(Some(cap));
        self.entries.len() - 1
    }

    /// يشتق Capability مختوماً جديداً كابن مباشر لمقبض أصلي (المرحلة 17 و 18: CDT).
    pub fn mint_badge(&mut self, src_handle: Handle, badge: u64) -> Result<Handle, CapError> {
        let cap = match self.entries.get(src_handle) {
            Some(Some(c)) => {
                if c.rights().contains(Rights::GRANT) || c.rights().contains(Rights::SEND) {
                    *c
                } else {
                    return Err(CapError::InsufficientRights);
                }
            }
            _ => return Err(CapError::InvalidHandle),
        };
        let derived = Capability::new(
            cap.object(),
            cap.rights(),
            badge,
            next_cap_id(),
            Some(cap.cap_id()),
        );
        for (i, slot) in self.entries.iter_mut().enumerate() {
            if slot.is_none() {
                *slot = Some(derived);
                return Ok(i);
            }
        }
        self.entries.push(Some(derived));
        Ok(self.entries.len() - 1)
    }

    /// يُفرغ الجدول من كل القدرات
    pub fn clear_entries(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
    }

    /// يتحقق أن المقبض المعطى يشير لـ Capability موجود يحمل الصلاحيات المطلوبة
    pub fn check(&self, handle: Handle, required: Rights) -> Result<ObjectId, CapError> {
        self.check_with_cap(handle, required).map(|c| c.object())
    }

    /// يتحقق من الصلاحيات ويُرجع نسخة من الـ Capability نفسها
    pub fn check_with_cap(&self, handle: Handle, required: Rights) -> Result<Capability, CapError> {
        match self.entries.get(handle) {
            Some(Some(cap)) => {
                if cap.rights().contains(required) {
                    Ok(*cap)
                } else {
                    Err(CapError::InsufficientRights)
                }
            }
            _ => Err(CapError::InvalidHandle),
        }
    }

    /// يستعلم عن مدخل القدرة في مقبض محدد إن وُجد (المرحلة 18).
    pub fn get_cap(&self, handle: Handle) -> Option<Capability> {
        match self.entries.get(handle) {
            Some(Some(c)) => Some(*c),
            _ => None,
        }
    }

    /// إمكانية الوصول التكراري لمدخلات الجدول لتنفيذ الإلغاء الهرمي (المرحلة 18).
    pub fn entries_mut(&mut self) -> &mut [Option<Capability>] {
        &mut self.entries
    }

    /// عنوان بداية الذاكرة التي يستخدمها الجدول حالياً
    #[allow(dead_code)]
    pub fn debug_backing_addr(&self) -> Option<u64> {
        if self.entries.is_empty() {
            None
        } else {
            Some(self.entries.as_ptr() as u64)
        }
    }

    /// يُبطل Capability نهائيًا
    pub fn revoke(&mut self, handle: Handle) {
        if let Some(slot) = self.entries.get_mut(handle) {
            *slot = None;
        }
    }

    /// يستخرج نسخة مشتقة من Capability لنقلها/تفويضها لعملية أخرى عبر IPC
    pub fn delegate(&self, handle: Handle) -> Result<Capability, CapError> {
        match self.entries.get(handle) {
            Some(Some(cap)) if cap.rights().contains(Rights::GRANT) => {
                let derived = Capability::new(
                    cap.object(),
                    cap.rights(),
                    cap.badge(),
                    next_cap_id(),
                    Some(cap.cap_id()),
                );
                Ok(derived)
            }
            Some(Some(_)) => Err(CapError::InsufficientRights),
            _ => Err(CapError::InvalidHandle),
        }
    }

    /// يُدخل Capability مُفوَّضاً ومُنقولاً من عملية أخرى عبر IPC في الجدول.
    pub fn insert_delegated(&mut self, cap: Capability) -> Handle {
        for (i, slot) in self.entries.iter_mut().enumerate() {
            if slot.is_none() {
                *slot = Some(cap);
                return i;
            }
        }
        self.entries.push(Some(cap));
        self.entries.len() - 1
    }
}

impl Drop for CapTable {
    fn drop(&mut self) {
        // حماية أمنية ونظامية: منع محاولة تحرير ذاكرة الـ Vec عند إسقاط CapTable
        // في سياق النواة (P4 النواة)، لأن مدخلات CapTable قد تكون مخصصة في كومة
        // العملية المعزولة (0x7100_0000_0000). إسقاط الـ Vec تحت P4 النواة يسبب #PF.
        let entries = core::mem::take(&mut self.entries);
        core::mem::forget(entries);
    }
}

