// NOVA_OS - core/src/process.rs
//
// بنية العملية (Process) والسياق التنفيذي (Context) الذي سيُستخدم لاحقًا
// من دالة تبديل السياق (switch_context، بلغة Assembly، في مكوّن قادم).
//
// قرار تصميم متعمّد: Context لا يخزّن كل سجلات المعالج -- فقط `rsp`. هذا
// لأن تبديل السياق مصمَّم ليكون استدعاء دالة عادي (extern "C" fn) يعتمد
// على أن المترجم نفسه يحفظ السجلات المؤقتة (Caller-Saved) تلقائيًا قبل
// الاستدعاء؛ السجلات الدائمة (Callee-Saved: rbx, rbp, r12-r15) ستُحفظ عبر
// push/pop عادية *على المكدس نفسه* داخل دالة التبديل -- وهذا بالضبط سبب
// كفاية تخزين rsp وحده هنا: هو المؤشر لكل شيء آخر محفوظ فعليًا.

use crate::caps::{CapTable, ObjectId};
use crate::frame_allocator::BumpFrameAllocator;
use crate::heap_allocator;
use crate::paging;
use crate::usermode;

/// حجم مكدس كل عملية. 16KB كافٍ جدًا لعملية بسيطة الآن؛ سيُعاد النظر فيه
/// عند وجود عمليات تستخدم استدعاءات عميقة أو recursion حقيقي. عام (pub)
/// منذ 7.3: gdt.rs يحتاجه لحساب TSS.RSP0 كعنوان افتراضي ثابت (انظر شرح
/// gdt::init الجديد لسبب كون هذا آمناً ومناسباً لكل عملية دفعة واحدة).
pub const STACK_SIZE: usize = 16 * 1024;

/// حجم كومة كل عملية (المكوّن 6.5). 16KB أيضاً -- كافٍ لاختبار مبدئي
/// (تخصيص Vec/Box صغيرة)؛ ليس تصميماً نهائياً لحجم كومة حقيقي. عام
/// (pub) لأن main.rs يحتاجه عند تهيئة الكومة فعلياً بعد تفعيل جدول
/// العملية (انظر الشرح الحرج في Process::new أدناه).
pub const HEAP_SIZE: u64 = 16 * 1024;

/// السياق التنفيذي المحفوظ لعملية متوقفة مؤقتًا. حقل واحد فقط الآن عمدًا
/// (انظر الشرح أعلى الملف) -- سيبقى بهذا الشكل حتى في التصميم النهائي؛
/// هذا ليس تبسيطًا مؤقتًا سيُستبدل، بل هو التصميم الصحيح لهذه التقنية.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Context {
    pub rsp: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessState {
    Ready,
    Running,
    /// محجوزة لحالة "بانتظار رسالة IPC لم تصل بعد" على Endpoint محدد (المرحلة 8.2).
    Blocked(ObjectId),
    /// عملية أنهت تنفيذها عبر sys_exit وتنتظر تحرير مواردها أو انتهاء بقية العمليات (المرحلة 8.1).
    Terminated,
}

pub struct Process {
    /// معرّف فريد للعملية -- غير مقروء بعد لأن Scheduler الحالي يستخدم
    /// فهرس الموضع في Vec مباشرة (current/old_idx/new_idx)، وليس pid.
    /// سيصبح ضرورياً فور إضافة أوامر مثل "أنهِ العملية رقم X" من الخارج.
    #[allow(dead_code)]
    pub pid: u64,
    pub state: ProcessState,
    pub context: Context,
    /// جدول قدرات خاص بهذه العملية تحديداً -- غير مقروء بعد لأن كل
    /// اختبارات caps/ipc الحالية تستخدم CapTable مستقل مؤقت داخل
    /// kernel_main نفسها، وليس هذا الحقل. سيُستخدم فعلياً حين تصبح كل
    /// عملية مسؤولة عن قدراتها الخاصة (Syscalls حقيقية بدل اختبار مباشر).
    #[allow(dead_code)]
    pub caps: CapTable,
    /// العنوان الفيزيائي لجدول P4 الخاص بهذه العملية تحديداً (المكوّن 6.2)
    /// -- يُنشأ عبر `paging::new_address_space` عند بناء العملية، ويُقرأ
    /// من scheduler.rs عند كل تبديل سياق نحوها لكتابته في CR3. مدخله رقم 0
    /// فقط مشترك مع النواة حالياً (انظر شرح new_address_space في paging.rs)؛
    /// هذا الحقل هو ما يجعل كل عملية "تملك" هوية عنونة مستقلة أصلاً حتى لو
    /// كان محتوى معظمها مشتركاً بعد.
    pub page_table_phys: u64,
    /// العنوان الفيزيائي الخام لبداية إطارات مكدس هذه العملية -- **موجود
    /// فقط لأغراض التحقق/الاختبار من main.rs** (إثبات أن `translate()` عبر
    /// جدول النواة يعيد None بعد `unmap_from_shared_identity`، أي أن العزل
    /// نجح فعلياً وليس وهمياً). ليس جزءاً من التصميم النهائي -- سيُحذف أو
    /// يُغلَّف حين يصبح لدينا آلية تشخيص/Syscall حقيقية بدل الطباعة المباشرة.
    #[allow(dead_code)]
    pub debug_stack_phys_base: u64,
    /// الكومة الخاصة المعزولة لهذه العملية تحديداً (المكوّن 6.5) -- تُقرأ
    /// من scheduler.rs عبر `&process.heap as *const LockedHeap` طازجة قبل
    /// كل تبديل نحوها، بنفس نمط قراءة page_table_phys تماماً (وليس عبر
    /// Box::leak لمرجع 'static -- Vec<Process> قد يُعيد التخصيص عند
    /// النمو، فأي عنوان 'static مأخوذ مبكراً سيصبح غير صالح).
    pub heap: heap_allocator::LockedHeap,
    /// نفس فلسفة debug_stack_phys_base بالضبط، لكن لكومة هذه العملية.
    #[allow(dead_code)]
    pub debug_heap_phys_base: u64,
    /// نقطة اتصال استقبال أعطال الذاكرة والاستثناءات (المرحلة 13: Userland Pager).
    pub fault_endpoint: Option<crate::caps::ObjectId>,
    pub fault_addr: u64,
    pub fault_code: u64,
    pub fault_rip: u64,
}

impl Process {
    /// ينشئ عملية جديدة لم تُنفَّذ بعد إطلاقاً، بمكدس جاهز لأول تبديل
    /// سياق نحوها: يحتوي على "عنوان عودة" مزروع يدويًا يشير لـ entry_point،
    /// تمامًا كما لو كان call عادي وضعه هناك.
    ///
    /// # Safety
    /// `entry_point` يجب أن يكون عنوان دالة صالحة بتوقيع `extern "C" fn() -> !`
    /// (لا تُرجع أبدًا -- عملية تنتهي تستدعي halt/exit صراحة، لا تعود لمستدعيها
    /// لأنه لا يوجد "مستدعٍ" حقيقي أصلًا في هذا السياق).
    ///
    /// ## المكوّن 6.3: عزل حقيقي للمكدس
    /// خلافاً للنسخة السابقة (Vec<u8> عادي عبر الكومة المشتركة، مرئي لأي
    /// عملية أخرى عبر Identity Map)، هنا نخصّص إطارات فيزيائية خامة مباشرة
    /// من `BumpFrameAllocator`، نزرع الـ Trampoline فيها *بينما لا تزال
    /// مُعيَّنة بالهوية* (الترتيب حرج -- انظر التعليقات أدناه)، ثم نعيّنها
    /// إلى نافذة افتراضية خاصة داخل P4 هذه العملية تحديداً، ثم **ننزعها**
    /// نهائياً من جدول الهوية المشترك. بعد هذه اللحظة، لا طريقة للوصول لهذا
    /// المكدس إلا عبر جدول P4 هذه العملية بالذات.
    pub fn new(pid: u64, entry_point: extern "C" fn() -> !, allocator: &mut BumpFrameAllocator) -> Self {
        let saved_regs = [0u64; 6];
        Self::build(pid, entry_point as *const () as u64, saved_regs, None, None, allocator)
    }

    /// ينشئ عملية تنفّذ فعلياً بمستوى امتياز Ring 3 (CPL=3) حقيقي، مُجدوَلة
    /// عبر Scheduler الحقيقي (لا اختبار مستقل كما في عرض 7.2 التجريبي)،
    /// وقابلة **للمقاطعة الفعلية بالمؤقت** من أول لحظة (المكوّن 7.3 الكامل).
    ///
    /// ## الفكرة المحورية: توحيد نمطي الاستئناف (ret وiretq) بلا تعديل Context
    /// `Context`/`switch_context` لم يتغيّرا إطلاقاً -- لا يزالان يخزّنان
    /// `rsp` فقط ويستأنفان عبر `ret`. الحيلة: بدل زرع `entry_point` مباشرة
    /// كـ"عنوان عودة" (كما في `new` العادية)، نزرع عنوان دالة وسيطة صغيرة
    /// (`usermode::ring3_entry_trampoline`) هي التي تُنفَّذ فعلياً عبر `ret`
    /// الأولى -- وهذه بدورها تبني إطار `iretq` وتقفز فعلياً لـ Ring 3.
    /// بعدها، **أي** عودة لاحقة لهذه العملية (عبر `int 0x80` أو مقاطعة
    /// المؤقت) تحدث تلقائياً عبر `iretq` (وليس `ret`) لأن العتاد نفسه هو
    /// من يبني إطار العودة تلك المرة، لا نحن -- ومتى استُؤنفت العملية مرة
    /// أخرى لاحقاً عبر Scheduler، الاستئناف يمرّ حتماً عبر سلسلة `ret`
    /// المتداخلة الكاملة (خلال `on_timer_tick`/`syscall_handler_rust`) التي
    /// تنتهي بـ`iretq` الحقيقية داخل `timer_interrupt_stub`/`syscall_stub`
    /// -- تماماً بنفس الآلية المُثبَتة أصلاً لمقاطعة العمليات العادية،
    /// بلا أي تمييز خاص. الشرط الوحيد اللازم لهذا كله: `TSS.RSP0` يجب أن
    /// يشير *لمكدس هذه العملية نفسه* (انظر `gdt::init` المُحدَّث) -- وإلا
    /// فإطار المقاطعة سيُكتب على مكدس عملية أخرى بالخطأ (نفس فئة العلة
    /// 6.3.1 تماماً، لكن على مستوى TSS بدل CR3 هذه المرة).
    ///
    /// # Safety
    /// `user_program` يجب أن يكون كوداً آلياً صالحاً بمستوى امتياز 3 (لا
    /// تعليمات محظورة مثل `hlt`/`cli`/`in`/`out` -- ستُطلق #GP فوري)، أقل
    /// من 4096 بايت (صفحة واحدة فقط حالياً).
    pub fn new_ring3(pid: u64, user_program: &[u8], allocator: &mut BumpFrameAllocator) -> Self {
        debug_assert!(user_program.len() <= paging::PAGE_SIZE as usize);
        // r15 وr14 (أول قيمتين تُستَرجعان عبر pop عند أول تشغيل، انظر
        // build()) تحملان لـ ring3_entry_trampoline عنواني الكود/المكدس
        // الافتراضيين لـ Ring 3 -- الوسيلة الوحيدة لتمرير معلومات لدالة
        // تُستدعى عبر `ret` بدل `call` عادي (لا وسائط ABI حقيقية ممكنة).
        let saved_regs = [
            usermode::RING3_CODE_VIRT,                                  // -> r15
            usermode::RING3_STACK_VIRT_BASE + paging::PAGE_SIZE,        // -> r14
            0, 0, 0, 0,
        ];
        Self::build(
            pid,
            usermode::ring3_entry_trampoline as *const () as u64,
            saved_regs,
            Some(user_program),
            None,
            allocator,
        )
    }

    /// ينشئ عملية Ring 3 باستخدام إطار كود فيزيائي مخصص مسبقاً (المرحلة 11: sys_spawn).
    pub fn new_ring3_from_frame(pid: u64, code_frame_phys: u64, allocator: &mut BumpFrameAllocator) -> Self {
        let saved_regs = [
            usermode::RING3_CODE_VIRT,                                  // -> r15
            usermode::RING3_STACK_VIRT_BASE + paging::PAGE_SIZE,        // -> r14
            0, 0, 0, 0,
        ];
        Self::build(
            pid,
            usermode::ring3_entry_trampoline as *const () as u64,
            saved_regs,
            None,
            Some(code_frame_phys),
            allocator,
        )
    }

    /// المنطق المشترك الفعلي بين `new` و`new_ring3` -- كل شيء ما عدا
    /// "ماذا نزرع كعنوان عودة أولي" و"هل نضيف صفحتي Ring 3" متطابق تماماً.
    fn build(
        pid: u64,
        trampoline_entry: u64,
        saved_regs: [u64; 6],
        ring3_program: Option<&[u8]>,
        code_frame_override: Option<u64>,
        allocator: &mut BumpFrameAllocator,
    ) -> Self {
        const FRAME_COUNT: u64 = STACK_SIZE as u64 / paging::PAGE_SIZE; // 16KB / 4KB = 4

        // 1) تخصيص الإطارات الخام مباشرة -- تجاوز الكومة العامة كلياً.
        let base_phys = allocator
            .allocate_contiguous(FRAME_COUNT)
            .expect("process: نفدت الذاكرة الفيزيائية أثناء تخصيص مكدس عملية جديدة");

        // 2) زرع الـ Trampoline (عنوان العودة + السجلات الستة المحفوظة)
        //    *بينما لا تزال هذه الإطارات مُعيَّنة بالهوية*.
        let raw_top = base_phys + STACK_SIZE as u64;
        let entry_slot = (raw_top - 8) & !0xF;
        unsafe {
            (entry_slot as *mut u64).write(trampoline_entry);
        }
        const SAVED_REGS_COUNT: u64 = 6;
        let regs_bottom = entry_slot - SAVED_REGS_COUNT * 8;
        for (i, value) in saved_regs.iter().enumerate() {
            unsafe {
                ((regs_bottom + i as u64 * 8) as *mut u64).write(*value);
            }
        }

        // 3) إنشاء جدول P4 خاص بهذه العملية (6.2)، تعيين إطارات المكدس
        //    لنافذته الخاصة (6.3)، ونزعها من الهوية المشتركة.
        let page_table_phys = paging::new_address_space(allocator);
        let p4 = unsafe { paging::table_at(page_table_phys) };
        for i in 0..FRAME_COUNT {
            let phys = base_phys + i * paging::PAGE_SIZE;
            let virt = paging::STACK_VIRT_BASE + i * paging::PAGE_SIZE;
            paging::map_to(p4, virt, phys, paging::PageFlags::WRITABLE, allocator);
            paging::unmap_from_shared_identity(phys, allocator);
        }
        let virt_regs_bottom = paging::STACK_VIRT_BASE + (regs_bottom - base_phys);

        // 3.5) (المكوّن 7.3) صفحتا Ring 3 -- كود للقراءة فقط + مكدس مستخدم
        //      منفصل تماماً عن مكدس النواة أعلاه (العزل الأمني الأساسي:
        //      لا يجب أن يرى كود المستخدم أبداً المكدس الذي يحمل سجلاته
        //      المحفوظة أثناء المقاطعات). نفس تقنية العزل بالضبط (نزع من
        //      الهوية المشتركة)، لكن بأعلام USER_ACCESSIBLE هذه المرة.
        let code_frame_phys = if let Some(phys) = code_frame_override {
            Some(phys)
        } else if let Some(program) = ring3_program {
            let code_frame = allocator
                .allocate_frame()
                .expect("process: نفدت الذاكرة الفيزيائية أثناء تخصيص صفحة كود Ring 3");
            unsafe {
                let ptr = code_frame.start_address as *mut u8;
                for (i, byte) in program.iter().enumerate() {
                    ptr.add(i).write(*byte);
                }
            }
            paging::unmap_from_shared_identity(code_frame.start_address, allocator);
            Some(code_frame.start_address)
        } else {
            None
        };

        if let Some(phys) = code_frame_phys {
            paging::map_to(p4, usermode::RING3_CODE_VIRT, phys, paging::PageFlags::USER_ACCESSIBLE, allocator);

            let stack_frame = allocator
                .allocate_frame()
                .expect("process: نفدت الذاكرة الفيزيائية أثناء تخصيص مكدس Ring 3");
            let user_stack_flags = paging::PageFlags::WRITABLE
                .union(paging::PageFlags::USER_ACCESSIBLE)
                .union(paging::PageFlags::NO_EXECUTE); // W^X: مكدس المستخدم قابل للكتابة أبداً غير قابل للتنفيذ
            paging::map_to(p4, usermode::RING3_STACK_VIRT_BASE, stack_frame.start_address, user_stack_flags, allocator);
            paging::unmap_from_shared_identity(stack_frame.start_address, allocator);
        }

        // 4) (المكوّن 6.5) عزل الكومة بنفس التقنية: تهيئة العقدة الأولى
        // في الذاكرة الفيزيائية بينما لا تزال معنونة بالهوية لتفادي تبديل CR3 نهائياً.
        const HEAP_FRAME_COUNT: u64 = HEAP_SIZE as u64 / paging::PAGE_SIZE;
        let heap_base_phys = allocator
            .allocate_contiguous(HEAP_FRAME_COUNT)
            .expect("process: نفدت الذاكرة الفيزيائية أثناء تخصيص كومة عملية جديدة");
        let heap = heap_allocator::LockedHeap::uninitialized();
        unsafe {
            heap.init_at_virtual_phys(paging::HEAP_VIRT_BASE, HEAP_SIZE, heap_base_phys);
        }
        for i in 0..HEAP_FRAME_COUNT {
            let phys = heap_base_phys + i * paging::PAGE_SIZE;
            let virt = paging::HEAP_VIRT_BASE + i * paging::PAGE_SIZE;
            paging::map_to(p4, virt, phys, paging::PageFlags::WRITABLE, allocator);
            paging::unmap_from_shared_identity(phys, allocator);
        }

        // 5) (المكوّن 6.4) جدول القدرات -- Vec::new() لا تُخصّص شيئاً فعلياً
        //    حتى أول mint()، فتُعزَل تلقائياً عبر ProcessHeapProxy لاحقاً.
        let caps = CapTable::new();

        Process {
            pid,
            state: ProcessState::Ready,
            context: Context {
                rsp: virt_regs_bottom,
            },
            caps,
            page_table_phys,
            debug_stack_phys_base: base_phys,
            heap,
            debug_heap_phys_base: heap_base_phys,
            fault_endpoint: None,
            fault_addr: 0,
            fault_code: 0,
            fault_rip: 0,
        }
    }
}

// أول Assembly حقيقي منذ boot/entry.asm: تبديل سياق كامل بين تنفيذين.
// Rust's asm!/global_asm! يستخدمان صيغة Intel افتراضيًا (وليس AT&T) --
// لا حاجة لأي خيار إضافي هنا.
//
// rdi = old (*mut Context), rsi = new (*const Context), rdx = new_cr3 (u64)
// -- تُمرَّر تلقائيًا عبر اتفاقية System V AMD64 لأن هذا استدعاء دالة عادي
// من منظور Rust؛ لا كود يدوي لنقل الوسائط مطلوب هنا.
//
// ## إصلاح حرج (6.3.1): لماذا mov cr3 هنا بالذات، لا في Rust قبل/بعد الاستدعاء
// جُرِّب أولاً تبديل CR3 من داخل yield_now() في Rust *قبل* استدعاء
// switch_context -- بدا منطقياً، لكنه كسر كل شيء بصمت (تجمّد بلا Panic).
// السبب: بما أن كل عملية تستخدم *نفس* النافذة الافتراضية (STACK_VIRT_BASE)
// لمكدسها الخاص، فإن "push rbx" وأخواتها (حفظ سجلات العملية *القديمة*)
// تُنفَّذ فعلياً *بعد* أن يتغيّر CR3 -- فتكتب فوق ذاكرة العملية *الجديدة*
// عند نفس الإزاحة الافتراضية، بدل حفظ العملية القديمة في مكانها الصحيح.
// الحل الوحيد الصحيح: تبديل CR3 بين خطوة "احفظ القديم" وخطوة "حمّل
// الجديد" تحديداً -- وهذا لا يمكن التعبير عنه بشكل حرج بدون كود Rust
// وسيط قد يُدخل تعليمات إضافية بترتيب غير مضمون؛ Assembly مباشر هنا هو
// الضمان الوحيد لحرفية الترتيب.
core::arch::global_asm!(
    ".global switch_context",
    "switch_context:",
    "push rbx",
    "push rbp",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "mov [rdi], rsp",   // old.rsp = rsp الحالي (بعد كل الـ push أعلاه) -- لا يزال تحت عنونة القديم، آمن
    "mov cr3, rdx",     // التبديل الفعلي لجدول الصفحات -- هنا بالضبط، لا قبل ولا بعد
    "mov rsp, [rsi]",   // من هنا فصاعدًا ننفّذ على مكدس آخر، تحت عنونة صحيحة له الآن
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop rbp",
    "pop rbx",
    "ret",              // يقفز لعنوان العودة أعلى المكدس الجديد
);

extern "C" {
    /// # Safety
    /// `old` يجب أن يشير لـ Context صالح قابل للكتابة (سيُملأ بالحالة
    /// الحالية). `new` يجب أن يشير لـ Context مُهيَّأ فعلًا (إما عبر
    /// Process::new لأول مرة، أو عبر تبديل سابق حفظه). المكدس الذي يشير
    /// إليه new.rsp يجب أن يبقى صالحًا (غير مُحرَّر) طوال مدة استخدامه.
    /// `new_cr3` يجب أن يكون العنوان الفيزيائي لجدول P4 الذي يجعل new.rsp
    /// عنواناً صالحاً فعلاً (منذ 6.3: كل عملية تملك جدولها الخاص، ولم يعد
    /// كافياً أن يبقى CR3 كما هو من قبل).
    pub fn switch_context(old: *mut Context, new: *const Context, new_cr3: u64);
}

/// عنوان Context المُستهدف عند أول استدعاء لـ switch_context من داخل
/// عملية اختبار لا تملك وسيلة أخرى لمعرفة "إلى أين تعود". هذا حل مؤقت
/// موثّق صراحة كدَين تقني: بمجرد وجود Scheduler حقيقي (يحمل قائمة عمليات
/// ومؤشر "العملية الحالية")، لن تحتاج أي عملية لمعرفة "من استدعاها" عبر
/// متغير عام -- ستطلب فقط "التالي في الجدول" من الـ Scheduler نفسه.
///
/// # Safety
/// `unsafe impl Sync` غير مطلوب هنا لأنه `static mut` (وليس `static`
/// عادي) -- الوصول يتطلب `unsafe` صراحة في كل مكان، وهذا مقصود: يذكّرنا
/// أن هذا افتراض "لا تزامن بعد" مؤقت، تمامًا كالتحذير في heap الأصلي قبل
/// إضافة Spinlock.
pub static mut RETURN_TARGET: Context = Context { rsp: 0 };
