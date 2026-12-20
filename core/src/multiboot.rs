// NOVA_OS - core/src/multiboot.rs
//
// قارئ آمن (autant que possible) لبنية معلومات Multiboot2 التي يمررها GRUB.
// المسؤولية الوحيدة هنا: تفسير الوسوم (tags) واستخراج خريطة الذاكرة
// (Memory Map) لتغذية Frame Allocator في المرحلة التالية.
//
// لا نفترض شيئًا عن حجم الذاكرة الكلي — كل المعلومات تُقرأ من البنية
// التي بناها GRUB فعليًا وقت الإقلاع.

/// رأس بنية معلومات Multiboot2 الكاملة (أول 8 بايت فقط).
#[repr(C)]
struct MbootInfoHeader {
    total_size: u32,
    reserved: u32,
}

/// رأس مشترك لكل وسم (tag) داخل البنية.
#[repr(C)]
struct TagHeader {
    tag_type: u32,
    size: u32,
}

/// وصف واحد لمدخل في خريطة الذاكرة (Memory Map Entry).
/// يطابق تخطيط الذاكرة الذي يكتبه GRUB حرفيًا (لا حشو/padding يدوي).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MemoryMapEntry {
    pub base_addr: u64,
    pub length: u64,
    pub entry_type: u32,
    reserved: u32,
}

impl MemoryMapEntry {
    /// النوع 1 فقط يعني "ذاكرة عشوائية حرة قابلة للاستخدام العام".
    /// أي نوع آخر (محجوزة، ACPI reclaimable، معيبة...) يُعامل كغير متاح
    /// إلى أن تُبنى معالجة خاصة به لاحقًا.
    pub fn is_usable(&self) -> bool {
        self.entry_type == 1
    }
}

/// أقصى عدد مدخلات نحتفظ بها. القيمة ثابتة الآن لتفادي أي تخصيص ديناميكي
/// (لا يوجد Heap Allocator بعد في هذه المرحلة). 64 مدخل كافٍ جدًا لأي
/// جهاز حقيقي أو افتراضي عادي.
const MAX_ENTRIES: usize = 64;

/// نتيجة قراءة خريطة الذاكرة: مصفوفة ثابتة + العدد الفعلي المُعبأ.
#[derive(Clone, Copy, Debug)]
pub struct MemoryMap {
    pub entries: [MemoryMapEntry; MAX_ENTRIES],
    pub count: usize,
}

impl MemoryMap {
    pub fn usable_entries(&self) -> impl Iterator<Item = &MemoryMapEntry> {
        self.entries[..self.count].iter().filter(|e| e.is_usable())
    }
}

pub const TAG_TYPE_MODULE:     u32 = 3;
const TAG_TYPE_MEMORY_MAP:     u32 = 6;
pub const TAG_TYPE_FRAMEBUFFER: u32 = 8;
pub const TAG_TYPE_ACPI_OLD:   u32 = 14;
pub const TAG_TYPE_ACPI_NEW:   u32 = 15;
const TAG_TYPE_END:            u32 = 0;

/// معلومات الـ Linear Framebuffer الممررة من GRUB عبر Multiboot2 (tag type=8)
#[derive(Clone, Copy, Debug)]
pub struct FramebufferInfo {
    pub addr:   u64,  // العنوان الفيزيائي للـ LFB
    pub pitch:  u32,  // بايت لكل سطر (bytes per scanline)
    pub width:  u32,  // عرض الشاشة بالبكسل
    pub height: u32,  // ارتفاع الشاشة بالبكسل
    pub bpp:    u8,   // bits per pixel
    pub fb_type: u8,  // 1=indexed, 2=RGB, 0=EGA text
}

/// يقرأ Multiboot2 ويستخرج وسم Framebuffer (type=8) إن وُجد.
/// يُستدعى مبكراً في kernel_main قبل أي كتابة على ذاكرة Multiboot.
pub unsafe fn read_framebuffer_info(mboot_addr: u64) -> Option<FramebufferInfo> {
    let header = &*(mboot_addr as *const MbootInfoHeader);
    let total_size = header.total_size as u64;
    let mut cursor = mboot_addr + 8;
    let end = mboot_addr + total_size;

    while cursor < end {
        let tag = &*(cursor as *const TagHeader);
        if tag.tag_type == TAG_TYPE_END {
            break;
        }
        if tag.tag_type == TAG_TYPE_FRAMEBUFFER {
            // تخطيط وسم Framebuffer (Multiboot2 spec §3.6.11):
            // offset  0: u32 type (=8)
            // offset  4: u32 size
            // offset  8: u64 framebuffer_addr
            // offset 16: u32 framebuffer_pitch
            // offset 20: u32 framebuffer_width
            // offset 24: u32 framebuffer_height
            // offset 28: u8  framebuffer_bpp
            // offset 29: u8  framebuffer_type
            let addr   = *((cursor + 8)  as *const u64);
            let pitch  = *((cursor + 16) as *const u32);
            let width  = *((cursor + 20) as *const u32);
            let height = *((cursor + 24) as *const u32);
            let bpp    = *((cursor + 28) as *const u8);
            let fb_type = *((cursor + 29) as *const u8);
            return Some(FramebufferInfo { addr, pitch, width, height, bpp, fb_type });
        }
        let size = tag.size as u64;
        let aligned_size = (size + 7) & !7;
        cursor += aligned_size;
    }
    None
}

#[derive(Clone, Copy, Debug)]
pub struct MultibootModule {
    pub mod_start: u64,
    pub mod_end: u64,
    pub name: [u8; 32],
    pub name_len: usize,
}

impl MultibootModule {
    pub const fn empty() -> Self {
        Self {
            mod_start: 0,
            mod_end: 0,
            name: [0u8; 32],
            name_len: 0,
        }
    }
}

pub unsafe fn read_modules(mboot_addr: u64) -> (usize, [MultibootModule; 8]) {
    let header = &*(mboot_addr as *const MbootInfoHeader);
    let total_size = header.total_size as u64;

    let mut cursor = mboot_addr + 8;
    let end = mboot_addr + total_size;

    let mut modules = [MultibootModule::empty(); 8];
    let mut count = 0;

    while cursor < end {
        let tag = &*(cursor as *const TagHeader);

        if tag.tag_type == TAG_TYPE_END {
            break;
        }

        if tag.tag_type == TAG_TYPE_MODULE && count < 8 {
            let mod_start = *((cursor + 8) as *const u32) as u64;
            let mod_end = *((cursor + 12) as *const u32) as u64;
            let string_ptr = (cursor + 16) as *const u8;
            let tag_size = tag.size as usize;
            let max_str_len = if tag_size > 16 { tag_size - 16 } else { 0 };

            let mut mod_entry = MultibootModule::empty();
            mod_entry.mod_start = mod_start;
            mod_entry.mod_end = mod_end;

            let mut s_idx = 0;
            while s_idx < max_str_len && s_idx < 32 {
                let ch = *string_ptr.add(s_idx);
                if ch == 0 {
                    break;
                }
                mod_entry.name[s_idx] = ch;
                s_idx += 1;
            }
            mod_entry.name_len = s_idx;

            modules[count] = mod_entry;
            count += 1;
        }

        let size = tag.size as u64;
        let aligned_size = (size + 7) & !7;
        cursor += aligned_size;
    }

    (count, modules)
}

/// يقرأ بنية Multiboot2 بدءًا من العنوان الممرَّر من entry.asm ويستخرج
/// أول وسم من نوع Memory Map (type=6).
///
/// # Safety
/// المستدعي (kernel_main) مسؤول عن التأكد أن `mboot_addr` هو بالضبط
/// العنوان الذي مرره GRUB في ebx/rsi، دون تعديل، وأن هذه الذاكرة لم
/// تُكتب فوقها بعد (نقرأها في أول خطوة من kernel_main تحديدًا لهذا السبب).
pub unsafe fn read_memory_map(mboot_addr: u64) -> Option<MemoryMap> {
    let header = &*(mboot_addr as *const MbootInfoHeader);
    let total_size = header.total_size as u64;

    // نبدأ من أول وسم، مباشرة بعد الرأس (8 بايت)
    let mut cursor = mboot_addr + 8;
    let end = mboot_addr + total_size;

    while cursor < end {
        let tag = &*(cursor as *const TagHeader);

        if tag.tag_type == TAG_TYPE_END {
            break;
        }

        if tag.tag_type == TAG_TYPE_MEMORY_MAP {
            return Some(parse_memory_map_tag(cursor));
        }

        // كل وسم محاذى (aligned) على 8 بايت — يجب تقريب الحجم لأعلى
        // قبل الانتقال للوسم التالي، وإلا سنقرأ من عنوان خاطئ.
        let size = tag.size as u64;
        let aligned_size = (size + 7) & !7;
        cursor += aligned_size;
    }

    None
}

/// Searches Multiboot2 tags for ACPI RSDP (type 14 v1 or type 15 v2 XSDP) and returns its address.
pub unsafe fn read_acpi_rsdp(mboot_addr: u64) -> Option<u64> {
    if mboot_addr == 0 {
        return None;
    }
    let header = &*(mboot_addr as *const MbootInfoHeader);
    let total_size = header.total_size as u64;
    if total_size < 16 || total_size > 0x10_0000 {
        return None;
    }
    let mut cursor = mboot_addr + 8;
    let end = mboot_addr + total_size;
    let mut old_rsdp: Option<u64> = None;

    while cursor + 8 <= end {
        let tag = &*(cursor as *const TagHeader);
        if tag.tag_type == TAG_TYPE_END {
            break;
        }
        if tag.tag_type == TAG_TYPE_ACPI_NEW && tag.size >= 28 {
            return Some(cursor + 8);
        }
        if tag.tag_type == TAG_TYPE_ACPI_OLD && tag.size >= 28 {
            old_rsdp = Some(cursor + 8);
        }
        let size = (tag.size as u64).max(8);
        let aligned_size = (size + 7) & !7;
        cursor += aligned_size;
    }
    old_rsdp
}

/// يفسّر محتوى وسم Memory Map تحديدًا بعد إيجاده.
unsafe fn parse_memory_map_tag(tag_addr: u64) -> MemoryMap {
    // تخطيط وسم Memory Map: tag_type(4) + size(4) + entry_size(4) + entry_version(4)
    // ثم مصفوفة من المدخلات، كل واحد بحجم entry_size (عادة 24 بايت).
    let tag_size = *((tag_addr + 4) as *const u32) as u64;
    let entry_size = *((tag_addr + 8) as *const u32) as u64;

    let entries_start = tag_addr + 16;
    let entries_end = tag_addr + tag_size;

    let mut map = MemoryMap {
        entries: [MemoryMapEntry {
            base_addr: 0,
            length: 0,
            entry_type: 0,
            reserved: 0,
        }; MAX_ENTRIES],
        count: 0,
    };

    let mut ptr = entries_start;
    while ptr < entries_end && map.count < MAX_ENTRIES {
        let entry = &*(ptr as *const MemoryMapEntry);
        map.entries[map.count] = *entry;
        map.count += 1;
        ptr += entry_size;
    }

    map
}
