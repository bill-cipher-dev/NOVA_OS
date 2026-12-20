// NOVA_OS - core/src/heap_allocator.rs
//
// Linked-List Heap Allocator (First-Fit) محمي بـ Spinlock حقيقي.
// يستبدل Bump Allocator السابق: الآن dealloc() يُعيد الذاكرة فعليًا لتُعاد
// استخدامها، بدل تجاهلها للأبد.
//
// القيد الموثّق: لا يوجد دمج للكتل الحرة المتجاورة (Coalescing) بعد --
// كل كتلة مُحرَّرة تُضاف كعقدة جديدة مستقلة في مقدمة القائمة، حتى لو كانت
// فعليًا ملاصقة لكتلة حرة أخرى موجودة. هذا يعني تفتتًا تدريجيًا للذاكرة
// مع الاستخدام المكثف متفاوت الأحجام. الحل الكامل (قائمة مرتّبة بالعنوان
// + دمج الجيران) مؤجل لمرحلة لاحقة بعد رصد تأثيره الفعلي.

use crate::frame_allocator::{BumpFrameAllocator, FRAME_SIZE};
use crate::spinlock::Spinlock;
use core::alloc::{GlobalAlloc, Layout};
use core::mem;

/// عقدة قائمة تُخزَّن *داخل* الكتلة الحرة نفسها -- لا تخصيص خارجي لإدارة
/// القائمة، لأن هذا سيكون تناقضًا (نحتاج ذاكرة لإدارة الذاكرة).
struct ListNode {
    size: usize,
    next: Option<&'static mut ListNode>,
}

impl ListNode {
    const fn new(size: usize) -> Self {
        ListNode { size, next: None }
    }

    fn start_addr(&self) -> usize {
        self as *const Self as usize
    }

    fn end_addr(&self) -> usize {
        self.start_addr() + self.size
    }
}

pub struct LinkedListAllocator {
    head: ListNode,
}

impl LinkedListAllocator {
    pub const fn new() -> Self {
        LinkedListAllocator {
            head: ListNode::new(0),
        }
    }

    /// يهيّئ الهيب بمنطقة أولى واحدة كبيرة بالكامل حرة.
    ///
    /// # Safety
    /// يجب أن يكون [heap_start, heap_start+heap_size) ذاكرة حقيقية،
    /// مُطابقة (identity-mapped)، وغير مستخدمة من أي طرف آخر.
    pub unsafe fn init(&mut self, heap_start: usize, heap_size: usize) {
        self.add_free_region(heap_start, heap_size);
    }

    /// يضيف منطقة ذاكرة حرة بترتيب العناوين مع دمج الكتل المتجاورة (Coalescing).
    /// يحل مشكلة التفتت (Fragmentation) الناتجة عن تحرير/تخصيص متكرر.
    ///
    /// # Safety
    /// [addr, addr+size) يجب أن تكون ذاكرة حقيقية غير مستخدمة.
    unsafe fn add_free_region(&mut self, addr: usize, size: usize) {
        assert_eq!(align_up(addr, mem::align_of::<ListNode>()), addr);
        assert!(size >= mem::size_of::<ListNode>());

        // 1) إيجاد الموضع الصحيح: prev يسبق addr, prev.next يليه (أو None)
        let mut prev: *mut ListNode = &mut self.head;
        loop {
            let next = (*prev).next.as_deref_mut().map(|n| n as *mut ListNode);
            match next {
                Some(nptr) if (*nptr).start_addr() < addr => {
                    prev = nptr;
                }
                _ => break,
            }
        }

        // 2) كتابة العقدة الجديدة ووصلها في القائمة
        let new_ptr = addr as *mut ListNode;
        new_ptr.write(ListNode::new(size));
        (*new_ptr).next = (*prev).next.take();
        (*prev).next = Some(&mut *new_ptr);

        // 3) دمج new مع الكتلة التالية إن كانت متجاورة
        if let Some(ref next_node) = (*new_ptr).next {
            let next_ptr = *next_node as *const ListNode;
            if addr + size == (*next_ptr).start_addr() {
                let extra = (*next_ptr).size;
                let merged_next = (*(next_ptr as *mut ListNode)).next.take();
                (*new_ptr).size += extra;
                (*new_ptr).next = merged_next;
            }
        }

        // 4) دمج الكتلة السابقة مع new إن كانت متجاورة (prev ≠ sentinel head)
        if (*prev).size > 0 {
            let prev_end = (*prev).start_addr() + (*prev).size;
            if prev_end == addr {
                let extra = (*new_ptr).size;
                let merged_next = (*new_ptr).next.take();
                (*prev).size += extra;
                (*prev).next = merged_next;
            }
        }
    }


    /// يبحث عن أول كتلة حرة تتسع لحجم/محاذاة الطلب (First-Fit)، ويزيلها
    /// من القائمة، ويُرجعها مع عنوان بداية التخصيص الفعلي داخلها.
    fn find_region(&mut self, size: usize, align: usize) -> Option<(&'static mut ListNode, usize)> {
        let mut current = &mut self.head;

        while let Some(ref mut region) = current.next {
            if let Ok(alloc_start) = Self::alloc_from_region(region, size, align) {
                let next = region.next.take();
                let ret = Some((current.next.take().unwrap(), alloc_start));
                current.next = next;
                return ret;
            } else {
                current = current.next.as_mut().unwrap();
            }
        }
        None
    }

    /// يتحقق هل تتسع كتلة معيّنة (بعد محاذاة عنوان البداية) للحجم المطلوب،
    /// مع ضمان أن الباقي (إن وُجد) كبير بما يكفي ليصبح ListNode جديدًا
    /// بحد ذاته -- وإلا سنُتلف الذاكرة لاحقًا بمحاولة كتابة عقدة في مساحة
    /// أصغر منها.
    fn alloc_from_region(region: &ListNode, size: usize, align: usize) -> Result<usize, ()> {
        let alloc_start = align_up(region.start_addr(), align);
        let alloc_end = alloc_start.checked_add(size).ok_or(())?;

        if alloc_end > region.end_addr() {
            return Err(());
        }

        let excess_size = region.end_addr() - alloc_end;
        if excess_size > 0 && excess_size < mem::size_of::<ListNode>() {
            return Err(());
        }

        Ok(alloc_start)
    }

    /// يحوّل Layout الأصلي إلى (حجم، محاذاة) يضمنان أن أي كتلة مُحرَّرة
    /// لاحقًا تتسع دائمًا لتخزين ListNode بحد ذاتها.
    fn size_align(layout: Layout) -> (usize, usize) {
        let layout = layout
            .align_to(mem::align_of::<ListNode>())
            .expect("adjusting alignment failed")
            .pad_to_align();
        let size = layout.size().max(mem::size_of::<ListNode>());
        (size, layout.align())
    }
}

fn align_up(addr: usize, align: usize) -> usize {
    (addr + align - 1) & !(align - 1)
}

/// الغلاف العام المُسجَّل كـ #[global_allocator] -- يحمي LinkedListAllocator
/// بقفل دوّار حقيقي بدل الاعتماد على افتراض "لا تزامن بعد".
pub struct LockedHeap {
    inner: Spinlock<LinkedListAllocator>,
}

impl LockedHeap {
    pub const fn uninitialized() -> Self {
        LockedHeap {
            inner: Spinlock::new(LinkedListAllocator::new()),
        }
    }

    /// يطلب كتلة متجاورة من BumpFrameAllocator (نفس الفريم أليوكيتور من
    /// المرحلة السابقة -- الهيب يُبنى فوق الذاكرة الفيزيائية الخام التي
    /// يوفرها) ويُهيئ بها LinkedListAllocator.
    ///
    /// # Safety
    /// استدعاء واحد فقط، قبل أي استخدام لـ Vec/Box/alloc.
    pub unsafe fn init(&self, frame_allocator: &mut BumpFrameAllocator, frame_count: u64) -> bool {
        let start = match frame_allocator.allocate_contiguous(frame_count) {
            Some(addr) => addr,
            None => return false,
        };
        let size = (frame_count * FRAME_SIZE) as usize;
        self.inner.lock().init(start as usize, size);
        true
    }

    /// يهيّئ الهيب ليتتبّع نطاقاً افتراضياً مُعطى مباشرة (بدل تخصيص
    /// إطارات جديدة بنفسه كما تفعل init()) -- تُستخدم لبناء كومة خاصة
    /// معزولة لكل عملية (المكوّن 6.5)، حيث تكون الإطارات الفيزيائية قد
    /// خُصِّصت وعُيِّنت ونُزِعت من الهوية المشتركة بالفعل من قِبل process.rs؛
    /// كل ما يبقى هو إخبار هذه البنية بالعنوان الافتراضي الخاص الذي يجب
    /// أن تتّبعه (بدل استدعاء BumpFrameAllocator بنفسها).
    ///
    /// # Safety
    /// [virt_start, virt_start+size) يجب أن يكون مُعيَّناً (Mapped) فعلياً
    /// وصالحاً بالكامل ضمن جدول الصفحات الذي سيكون نشطاً وقت استخدام هذه
    /// الكومة فعلياً (أي: فقط عندما تكون هذه العملية تحديداً هي المُنفَّذة
    /// حالياً، CR3 يشير لجدولها الخاص).
    pub unsafe fn init_at_virtual(&self, virt_start: u64, size: u64) {
        self.inner.lock().init(virt_start as usize, size as usize);
    }

    /// يهيّئ الكومة عن طريق كتابة العقدة الأولى مباشرة في العنوان الفيزيائي
    /// (بينما لا يزال معنوناً بالهوية) مع ضبط رأس القائمة على العنوان الافتراضي.
    /// يلغي الحاجة كلياً لتبديل CR3 أثناء إنشاء عملية جديدة.
    pub unsafe fn init_at_virtual_phys(&self, virt_start: u64, size: u64, phys_start: u64) {
        let node = ListNode::new(size as usize);
        (phys_start as *mut ListNode).write(node);
        let mut guard = self.inner.lock();
        guard.head.next = Some(&mut *(virt_start as *mut ListNode));
    }

    /// أداة تشخيص بحتة (7.4): تمشي القائمة المرتبطة للكتل الحرة فعلياً
    /// وتُرجع (عدد الكتل، مجموع أحجامها بالبايت، أكبر كتلة منفردة).
    /// لا تُعدِّل أي شيء -- قراءة فقط، مصمَّمة خصيصاً للتفريق بين "نفاد
    /// مساحة فعلي" و"تلف/خلل منطقي" عند فشل تخصيص غامض.
    #[allow(dead_code)]
    pub fn debug_free_stats(&self) -> (usize, usize, usize) {
        let mut guard = self.inner.lock();
        let allocator = &mut *guard;
        let mut count = 0usize;
        let mut total = 0usize;
        let mut largest = 0usize;
        let mut current = &mut allocator.head;
        while let Some(ref mut region) = current.next {
            count += 1;
            total += region.size;
            if region.size > largest {
                largest = region.size;
            }
            current = current.next.as_mut().unwrap();
        }
        (count, total, largest)
    }
}

unsafe impl GlobalAlloc for LockedHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let (size, align) = LinkedListAllocator::size_align(layout);
        let mut allocator = self.inner.lock();

        match allocator.find_region(size, align) {
            Some((region, alloc_start)) => {
                let alloc_end = alloc_start.checked_add(size).expect("overflow");
                let excess_size = region.end_addr() - alloc_end;
                if excess_size > 0 {
                    allocator.add_free_region(alloc_end, excess_size);
                }
                alloc_start as *mut u8
            }
            None => core::ptr::null_mut(),
        }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let (size, _) = LinkedListAllocator::size_align(layout);
        self.inner.lock().add_free_region(ptr as usize, size);
    }
}

/// كومة النواة العامة الوحيدة -- تُستخدَم من kernel_main نفسها (خارج أي
/// عملية معزولة)، ومن أي عملية لم تُعزَل كومتها بعد. مُهيَّأة عبر
/// LockedHeap::init() التقليدية (تخصيص من BumpFrameAllocator مباشرة).
pub static KERNEL_HEAP: LockedHeap = LockedHeap::uninitialized();

pub fn kernel_heap() -> &'static LockedHeap {
    &KERNEL_HEAP
}

/// مخصص عام (Global Allocator) يُوجّه كل عملية alloc/dealloc إلى الكومة
/// *الخاصة* بالعملية الجارية حالياً، بدل كومة واحدة مشتركة للجميع. هذا
/// يعني أن Vec/Box/String تُخصَّص تلقائياً ضمن العزل الحقيقي (6.5) دون
/// أي تغيير في كود المستخدم -- الفرق بالكامل هنا فقط.
///
/// آلية العمل: `current` مؤشر خام (AtomicPtr) يُحدَّث من Rust مباشرة
/// *قبل* كل استدعاء لـ switch_context (في scheduler.rs)، بنفس فلسفة
/// تبديل CR3 -- لكن هنا يُسمح بتحديثه من Rust قبل الاستدعاء (وليس داخل
/// Assembly نفسها كما CR3 في 6.3.1) لأن heap allocation لا يحدث أبدًا
/// *أثناء* تنفيذ switch_context نفسها (لا استدعاءات Rust داخلها إطلاقاً)
/// -- الشرط الذي كسر تبديل CR3 المبكر غير قائم هنا إطلاقاً.
pub struct ProcessHeapProxy {
    current: core::sync::atomic::AtomicPtr<LockedHeap>,
}

impl ProcessHeapProxy {
    pub const fn new() -> Self {
        ProcessHeapProxy {
            current: core::sync::atomic::AtomicPtr::new(core::ptr::null_mut()),
        }
    }

    /// يُستدعى من scheduler.rs قبل كل تبديل نحو عملية معيّنة -- يُعيّن
    /// أي مخصص سيخدم أي طلب alloc/dealloc تالٍ.
    ///
    /// # Safety
    /// `heap` يجب أن يشير لـ LockedHeap مُهيَّأ فعلياً (عبر init_at_virtual
    /// أو init()) وصالح طوال مدة تنفيذ العملية المستهدفة (حتى تُستأنف مرة
    /// أخرى أو تُنهي نفسها).
    pub unsafe fn set_current_heap(&self, heap: *const LockedHeap) {
        self.current
            .store(heap as *mut LockedHeap, core::sync::atomic::Ordering::Release);
    }

    /// يُعيد التوجيه لكومة النواة العامة -- يُستدعى قبل العودة لـ
    /// kernel_main (start()/return_to_kernel())، حتى لا تُخصَّص أي عملية
    /// لاحقة في kernel_main نفسها من كومة عملية مُنهاة أصبحت غير صالحة.
    pub unsafe fn use_kernel_heap(&self) {
        self.set_current_heap(kernel_heap() as *const LockedHeap);
    }
}

unsafe impl GlobalAlloc for ProcessHeapProxy {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = self.current.load(core::sync::atomic::Ordering::Acquire);
        debug_assert!(!ptr.is_null(), "ProcessHeapProxy: لا كومة حالية مُعيَّنة");
        (*ptr).alloc(layout)
    }

    unsafe fn dealloc(&self, ptr_to_free: *mut u8, layout: Layout) {
        let ptr = self.current.load(core::sync::atomic::Ordering::Acquire);
        debug_assert!(!ptr.is_null(), "ProcessHeapProxy: لا كومة حالية مُعيَّنة");
        (*ptr).dealloc(ptr_to_free, layout);
    }
}
