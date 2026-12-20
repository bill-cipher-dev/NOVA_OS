// NOVA_OS - core/src/frame_allocator.rs
//
// Bump Frame Allocator: يوزّع إطارات ذاكرة فيزيائية بحجم 4KB واحدًا تلو
// الآخر، بلا تحرير (free) في هذه المرحلة. هذا كافٍ تمامًا لبناء أول
// Heap Allocator فوقه في الخطوة التالية.
//
// القرار الحرج في هذا الملف: تجنّب أي إطار يتداخل مع النواة نفسها
// (__kernel_start..__kernel_end)، لأن هذه المنطقة تحوي فعليًا كود
// النواة العامل، مكدسها، وجداول صفحاتها (كلها معرّفة في boot/linker.ld
// و boot/entry.asm عبر قسم .bss).

use crate::multiboot::MemoryMap;

pub const FRAME_SIZE: u64 = 4096;

// رمزان يوفرهما boot/linker.ld مباشرة. ليس لهما "قيمة" فعلية كمتغيرات --
// العنوان الذي يشير إليه كل رمز هو المعلومة المطلوبة، وليس محتواه.
// لهذا هما `u8` وهميان: لا نقرأ منهما إطلاقًا، فقط نأخذ عنوانهما.
extern "C" {
    static __kernel_start: u8;
    static __kernel_end: u8;
}

/// إطار فيزيائي واحد بحجم 4KB. نوع خفيف (`Copy`) لأنه مجرد عنوان.
#[derive(Clone, Copy, Debug)]
pub struct PhysFrame {
    pub start_address: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct BumpFrameAllocator {
    /// نسخة من خريطة الذاكرة المُستخرجة سابقًا من Multiboot2.
    memory_map: MemoryMap,
    /// فهرس المنطقة الحالية داخل memory_map.entries التي نوزّع منها.
    current_region_index: usize,
    /// المؤشر التالي داخل المنطقة الحالية (bump pointer).
    next_free_addr: u64,
}

pub static mut FRAME_ALLOCATOR: Option<BumpFrameAllocator> = None;

pub unsafe fn init_frame_allocator(alloc: BumpFrameAllocator) {
    FRAME_ALLOCATOR = Some(alloc);
}

pub unsafe fn alloc_frame() -> Option<PhysFrame> {
    (&mut *(&raw mut FRAME_ALLOCATOR)).as_mut()?.allocate_frame()
}

pub unsafe fn get_frame_allocator() -> BumpFrameAllocator {
    (*(&raw const FRAME_ALLOCATOR)).expect("frame allocator not initialized")
}

#[allow(dead_code)]
pub unsafe fn global_allocator() -> &'static mut BumpFrameAllocator {
    (&mut *(&raw mut FRAME_ALLOCATOR)).as_mut().expect("frame allocator not initialized")
}

pub fn remaining_usable_bytes() -> Option<u64> {
    let alloc = unsafe { (&*(&raw const FRAME_ALLOCATOR)).as_ref()? };
    Some(alloc.remaining_bytes())
}

impl BumpFrameAllocator {
    /// ينشئ مخصصًا جديدًا مبنيًا على خريطة الذاكرة الممررة، ويضبط المؤشر
    /// الأولي على بداية أول منطقة قابلة للاستخدام.
    pub fn new(memory_map: MemoryMap) -> Self {
        let mut allocator = BumpFrameAllocator {
            memory_map,
            current_region_index: 0,
            next_free_addr: 0,
        };
        allocator.advance_to_first_usable_region();
        allocator
    }

    fn kernel_bounds() -> (u64, u64) {
        // أخذ العنوان فقط -- لا قراءة فعلية من هذه الرموز أبدًا.
        let start = unsafe { &__kernel_start as *const u8 as u64 };
        let end = unsafe { &__kernel_end as *const u8 as u64 };
        (start, end)
    }

    fn advance_to_first_usable_region(&mut self) {
        while self.current_region_index < self.memory_map.count {
            let entry = self.memory_map.entries[self.current_region_index];
            if entry.is_usable() && entry.length >= FRAME_SIZE {
                self.next_free_addr = align_up(entry.base_addr, FRAME_SIZE);
                return;
            }
            self.current_region_index += 1;
        }
        // لا مناطق قابلة للاستخدام إطلاقًا -- next_free_addr تبقى 0،
        // وallocate_frame ستُرجع None فورًا لأن current_region_index خارج الحدود.
    }

    /// يوزّع `count` إطارًا متجاورًا فعليًا كعنوان بداية واحد (مطلوب لـ Heap
    /// الذي يحتاج كتلة واحدة متصلة وليس إطارات مبعثرة). خلافًا لـ
    /// allocate_frame، هذه الدالة **تتخطى منطقة الذاكرة بأكملها فورًا** إن
    /// لم تكفِ لاستيعاب الطلب كاملًا، بدل توزيع جزء ثم الفشل عند حافة
    /// المنطقة -- وهذا بالضبط ما كان ناقصًا وسبّب فشل تهيئة الـ Heap عند
    /// طلب 256 إطارًا من منطقة صغيرة (638KB) لا تتسع لهذا الحجم.
    pub fn allocate_contiguous(&mut self, count: u64) -> Option<u64> {
        let (kernel_start, kernel_end) = Self::kernel_bounds();
        let needed_bytes = count.checked_mul(FRAME_SIZE)?;

        loop {
            if self.current_region_index >= self.memory_map.count {
                return None; // لا مناطق كافية متبقية في كامل الخريطة
            }

            let entry = self.memory_map.entries[self.current_region_index];
            let region_end = entry.base_addr + entry.length;

            let start_candidate = self.next_free_addr;
            let end_candidate = start_candidate + needed_bytes;

            if end_candidate > region_end {
                // هذه المنطقة لا تتسع للطلب كاملًا -- تخطَّها بأكملها،
                // لا فائدة من توزيع جزء منها لطلب يحتاج التتالي.
                self.current_region_index += 1;
                self.advance_to_first_usable_region();
                continue;
            }

            let overlaps_kernel = start_candidate < kernel_end && end_candidate > kernel_start;
            if overlaps_kernel {
                self.next_free_addr = align_up(kernel_end, FRAME_SIZE);
                continue; // أعد الفحص لنفس المنطقة بعد القفز فوق النواة
            }

            self.next_free_addr = end_candidate;
            return Some(start_candidate);
        }
    }

    /// يوزّع إطارًا واحدًا 4KB، متجاوزًا أي إطار يقع داخل حدود النواة،
    /// ومتنقلًا للمنطقة التالية في الخريطة عند استنفاد المنطقة الحالية.
    pub fn allocate_frame(&mut self) -> Option<PhysFrame> {
        let (kernel_start, kernel_end) = Self::kernel_bounds();

        loop {
            if self.current_region_index >= self.memory_map.count {
                return None; // نفدت كل الذاكرة القابلة للاستخدام
            }

            let entry = self.memory_map.entries[self.current_region_index];
            let region_end = entry.base_addr + entry.length;

            if self.next_free_addr + FRAME_SIZE > region_end {
                // استنفدنا هذه المنطقة، انتقل للتالية
                self.current_region_index += 1;
                self.advance_to_first_usable_region();
                continue;
            }

            let candidate = self.next_free_addr;
            let candidate_end = candidate + FRAME_SIZE;

            // تحقق التداخل مع النواة: لو الإطار المرشّح يتداخل مع
            // [kernel_start, kernel_end)، نقفز مباشرة لما بعد نهاية النواة
            // بدل رفض إطار واحد فقط -- أسرع وأبسط من فحص كل إطار على حدة.
            let overlaps_kernel = candidate < kernel_end && candidate_end > kernel_start;
            if overlaps_kernel {
                self.next_free_addr = align_up(kernel_end, FRAME_SIZE);
                continue;
            }

            self.next_free_addr += FRAME_SIZE;
            return Some(PhysFrame {
                start_address: candidate,
            });
        }
    }

    pub fn remaining_bytes(&self) -> u64 {
        let mut total: u64 = 0;
        for idx in self.current_region_index..self.memory_map.count {
            let entry = self.memory_map.entries[idx];
            if !entry.is_usable() {
                continue;
            }
            let region_end = entry.base_addr + entry.length;
            if idx == self.current_region_index {
                if region_end > self.next_free_addr {
                    total = total.saturating_add(region_end - self.next_free_addr);
                }
            } else {
                total = total.saturating_add(entry.length);
            }
        }
        total
    }
}

fn align_up(addr: u64, align: u64) -> u64 {
    (addr + align - 1) & !(align - 1)
}
