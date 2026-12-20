// NOVA_OS - core/src/caps/capability.rs
//
// تعريف القدرة (Capability)، معرفات الكائنات (ObjectId)، الصلاحيات (Rights)،
// وشجرة الأنساب CDT (Capability Derivation Tree).

use core::sync::atomic::{AtomicU64, Ordering};

/// معرّف فريد وعالمي لأي كائن في النظام (Endpoint، جهاز، ملف مستقبلًا).
/// لا علاقة له بعنوان ذاكرة -- مجرد رقم تسلسلي لا يُعاد استخدامه أبدًا.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectId(pub u64);

impl ObjectId {
    const IO_PORT_TAG: u64 = 0x1000_0000_0000_0000;
    const IRQ_TAG: u64     = 0x2000_0000_0000_0000;
    const FRAME_TAG: u64   = 0x3000_0000_0000_0000;
    const PROCESS_TAG: u64 = 0x4000_0000_0000_0000;
    const NET_IF_TAG: u64  = 0x5000_0000_0000_0000;
    const AUDIO_TAG: u64   = 0x6000_0000_0000_0000;
    const WIFI_TAG: u64    = 0x7000_0000_0000_0000;
    const BT_TAG: u64      = 0x8000_0000_0000_0000;
    const STORAGE_TAG: u64 = 0x9000_0000_0000_0000;

    /// كائن يمثل منفذ I/O عتادي محدد (مثل 0x3F8 للمنفذ التسلسلي أو 0x60 للوحة المفاتيح).
    pub const fn io_port(port: u16) -> Self {
        ObjectId(Self::IO_PORT_TAG | (port as u64))
    }

    pub const fn network_if(if_id: u16) -> Self {
        ObjectId(Self::NET_IF_TAG | (if_id as u64))
    }

    pub const fn audio_dev(dev_id: u16) -> Self {
        ObjectId(Self::AUDIO_TAG | (dev_id as u64))
    }

    pub const fn wireless_if(if_id: u16) -> Self {
        ObjectId(Self::WIFI_TAG | (if_id as u64))
    }

    pub const fn bluetooth_if(if_id: u16) -> Self {
        ObjectId(Self::BT_TAG | (if_id as u64))
    }

    pub const fn storage_dev(dev_id: u16) -> Self {
        ObjectId(Self::STORAGE_TAG | (dev_id as u64))
    }

    /// كائن يمثل خط مقاطعة عتادي محدد (مثل IRQ 1 للوحة المفاتيح أو IRQ 4 لـ COM1).
    pub const fn irq(irq: u8) -> Self {
        ObjectId(Self::IRQ_TAG | (irq as u64))
    }

    /// كائن يمثل إطار ذاكرة فيزيائي (Physical Frame) -- المرحلة 10.
    pub const fn frame(phys: u64) -> Self {
        ObjectId(Self::FRAME_TAG | (phys & 0x0000_FFFF_FFFF_F000))
    }

    /// كائن يمثل عملية تابعة في النظام (Process Object) -- المرحلة 11.
    pub const fn process(pid: u64) -> Self {
        ObjectId(Self::PROCESS_TAG | (pid & 0x0000_FFFF_FFFF_FFFF))
    }

    /// يفحص هل الكائن يمثل منفذ I/O ويُرجع رقم المنفذ إن صح ذلك.
    pub const fn as_io_port(&self) -> Option<u16> {
        if (self.0 & 0xF000_0000_0000_0000) == Self::IO_PORT_TAG {
            Some((self.0 & 0xFFFF) as u16)
        } else {
            None
        }
    }

    /// يفحص هل الكائن يمثل خط مقاطعة ويُرجع رقمه إن صح ذلك.
    pub const fn as_irq(&self) -> Option<u8> {
        if (self.0 & 0xF000_0000_0000_0000) == Self::IRQ_TAG {
            Some((self.0 & 0xFF) as u8)
        } else {
            None
        }
    }

    /// يفحص هل الكائن يمثل إطار ذاكرة فيزيائي ويُرجع عنوانه الفيزيائي إن صح ذلك.
    pub const fn as_frame(&self) -> Option<u64> {
        if (self.0 & 0xF000_0000_0000_0000) == Self::FRAME_TAG {
            Some(self.0 & 0x0000_FFFF_FFFF_F000)
        } else {
            None
        }
    }

    /// يفحص هل الكائن يمثل عملية تابعة ويُرجع PID الخاص بها.
    pub const fn as_process(&self) -> Option<u64> {
        if (self.0 & 0xF000_0000_0000_0000) == Self::PROCESS_TAG {
            Some(self.0 & 0x0000_FFFF_FFFF_FFFF)
        } else {
            None
        }
    }

    /// يفحص هل الكائن يمثل Endpoint لـ IPC.
    pub const fn is_endpoint(&self) -> bool {
        (self.0 & 0xF000_0000_0000_0000) == 0
    }

    pub const fn as_network_if(&self) -> Option<u16> {
        if (self.0 & 0xF000_0000_0000_0000) == Self::NET_IF_TAG {
            Some((self.0 & 0xFFFF) as u16)
        } else {
            None
        }
    }

    pub const fn as_audio_dev(&self) -> Option<u16> {
        if (self.0 & 0xF000_0000_0000_0000) == Self::AUDIO_TAG {
            Some((self.0 & 0xFFFF) as u16)
        } else {
            None
        }
    }

    pub const fn as_wireless_if(&self) -> Option<u16> {
        if (self.0 & 0xF000_0000_0000_0000) == Self::WIFI_TAG {
            Some((self.0 & 0xFFFF) as u16)
        } else {
            None
        }
    }

    pub const fn as_bluetooth_if(&self) -> Option<u16> {
        if (self.0 & 0xF000_0000_0000_0000) == Self::BT_TAG {
            Some((self.0 & 0xFFFF) as u16)
        } else {
            None
        }
    }

    pub const fn as_storage_dev(&self) -> Option<u16> {
        if (self.0 & 0xF000_0000_0000_0000) == Self::STORAGE_TAG {
            Some((self.0 & 0xFFFF) as u16)
        } else {
            None
        }
    }
}

/// قناع بتّي للصلاحيات. كل بت مستقل يمكن دمجه مع غيره عبر OR.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rights(pub u32);

impl Rights {
    pub const NONE: Rights = Rights(0);
    pub const SEND: Rights = Rights(1 << 0);
    pub const RECEIVE: Rights = Rights(1 << 1);
    pub const READ: Rights = Rights(1 << 2);
    pub const WRITE: Rights = Rights(1 << 3);
    pub const GRANT: Rights = Rights(1 << 4);

    pub const fn union(self, other: Rights) -> Rights {
        Rights(self.0 | other.0)
    }

    pub const fn contains(self, required: Rights) -> bool {
        (self.0 & required.0) == required.0
    }
}

static NEXT_CAP_ID: AtomicU64 = AtomicU64::new(1);

/// توليد معرّف فريد لكل Capability لربطها في شجرة الاشتقاق (CDT - المرحلة 18)
pub fn next_cap_id() -> u64 {
    NEXT_CAP_ID.fetch_add(1, Ordering::Relaxed)
}

/// Capability فعلي: زوج غير قابل للتزوير من (كائن، صلاحيات عليه، ختم، معرّف، وأصل الاشتقاق).
#[derive(Debug, Clone, Copy)]
pub struct Capability {
    pub(crate) object: ObjectId,
    pub(crate) rights: Rights,
    pub(crate) badge: u64,
    pub(crate) cap_id: u64,
    pub(crate) parent_id: Option<u64>,
}

impl Capability {
    pub fn new(object: ObjectId, rights: Rights, badge: u64, cap_id: u64, parent_id: Option<u64>) -> Self {
        Self { object, rights, badge, cap_id, parent_id }
    }

    pub fn object(&self) -> ObjectId {
        self.object
    }

    pub fn rights(&self) -> Rights {
        self.rights
    }

    pub fn badge(&self) -> u64 {
        self.badge
    }

    pub fn cap_id(&self) -> u64 {
        self.cap_id
    }

    pub fn parent_id(&self) -> Option<u64> {
        self.parent_id
    }
}
