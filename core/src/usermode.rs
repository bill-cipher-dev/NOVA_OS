// NOVA_OS - core/src/usermode.rs
//
// المكوّن 7.2: القفزة الفعلية الأولى لمستوى امتياز 3 (Ring 3/CPL=3).
//
// هذا اختبار مستقل قائم بذاته (لا يستخدم Process/Scheduler بعد) لإثبات
// أن كل ما بنيناه في 7.1 (GDT الموسّع + TSS.RSP0) يعمل فعلياً: ننفّذ
// تعليمتين فقط بمستوى امتياز 3 حقيقي (`int 0x80` ثم حلقة لا نهائية آمنة)،
// نلتقط المقاطعة الناتجة في Ring 0، ونعود لـ kernel_main بأمان تام --
// وكأن القفزة لم تحدث إطلاقاً من منظور Rust.
//
// آلية العودة: بدل الاعتماد على `iretq` للعودة من المعالج (وهو ما كان
// سيُعيد التنفيذ *داخل* Ring 3 من جديد -- غير مفيد هنا، لأننا نريد العودة
// لـ kernel_main نفسها، لا استئناف الحلقة اللانهائية)، نستخدم بالضبط نفس
// أسلوب `switch_context` من process.rs: نحفظ سجلات kernel_main المُحفَظة
// (Callee-Saved) وrsp *قبل* القفزة، ومعالج `int 0x80` يستعيدها مباشرة
// عبر `pop`+`ret` بدل `iretq` -- عودة لدالة عادية، وليس استئناف مقاطعة.

use crate::process::Context;

/// عنوان افتراضي خاص لصفحة كود Ring 3 التجريبية -- نفس فهرس P4 224
/// (مثل STACK_VIRT_BASE)، لكن إزاحة كبيرة كافية لعدم التصادم مع أي
/// نافذة أخرى موجودة حالياً (المكدس/الكومة الخاصين بأي عملية).
pub const RING3_CODE_VIRT: u64 = 0x0000_7200_0000_0000;
/// عنوان قاعدة صفحة مكدس Ring 3 التجريبية (صفحة واحدة، 4KB) -- القمة
/// الفعلية المُمرَّرة لـ RSP هي `RING3_STACK_VIRT_BASE + PAGE_SIZE`
/// (المكدس ينمو للأسفل، فنبدأ من أعلى الصفحة المُخصَّصة).
pub const RING3_STACK_VIRT_BASE: u64 = 0x0000_7300_0000_0000;

/// البرنامج الكامل الذي سينفَّذه Ring 3: `int 0x80` (استدعاء نظام)، ثم
/// `jmp $` (قفزة لا نهائية لنفس العنوان -- التعليمة الوحيدة الآمنة تماماً
/// لتنفيذها بمستوى امتياز 3 بلا أي اعتماد إضافي؛ لن نصل إليها فعلياً لأن
/// معالج `int 0x80` لن يُعيد التنفيذ لهذه النقطة أصلاً -- انظر الشرح أعلاه).
pub const RING3_PROGRAM: [u8; 4] = [0xCD, 0x80, 0xEB, 0xFE];

/// عنوان العودة الآمن لـ kernel_main -- يُملأ بواسطة `enter_ring3` نفسها
/// *قبل* القفزة، ويُقرأ من `syscall_handler_rust` عند العودة. `static mut`
/// بلا قفل حقيقي، بنفس تحفظ `process::RETURN_TARGET` تماماً (لا تزامن
/// بعد، هذا اختبار تسلسلي بحت).
pub static mut RING3_DEMO_RETURN: Context = Context { rsp: 0 };

// روتين القفزة الفعلية -- يحفظ سجلات kernel_main المُحفَظة (نفس الستة
// المستخدَمة في switch_context: rbx, rbp, r12-r15) ثم rsp الحالي داخل
// [rdx] (عنوان RING3_DEMO_RETURN)، يبني إطار iretq يدوياً (SS, RSP,
// RFLAGS (موروثة من kernel_main بلا تعديل، IF=0)، CS، RIP -- بالترتيب
// المعكوس لأن iretq يسحبها بترتيب
// معاكس للدفع)، ثم `iretq` -- التعليمة الوحيدة القادرة فعلياً على خفض
// مستوى الامتياز من 0 إلى 3 في x86_64 (لا `mov cs`/`jmp` عادية تكفي).
core::arch::global_asm!(
    ".global enter_ring3",
    "enter_ring3:",
    // rdi = عنوان كود Ring 3، rsi = قمة مكدس Ring 3، rdx = &mut Context
    "push rbx",
    "push rbp",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "mov [rdx], rsp",   // حفظ نقطة عودة kernel_main -- بالضبط كما في switch_context
    "mov ax, 0x23",     // USER_DATA_SEL|RPL3 (gdt::USER_DATA_SEL) -- ثابت هنا عمداً
    "mov ds, ax",
    "mov es, ax",
    "mov fs, ax",
    "mov gs, ax",
    "push 0x23",        // SS
    "push rsi",         // RSP
    "pushfq",
    "pop rax",
    // ملاحظة حرجة: **لا** نُفعِّل IF هنا عمداً (خلافاً لمحاولة سابقة).
    // pic::remap_and_mask() لم يُستدعَ بعد في main.rs عند هذه النقطة --
    // الـPIC لا يزال بإعدادات BIOS الافتراضية حيث IRQ0 يُعيَّن للمتّجه
    // 0x08 (نفس متّجه #DF في IDT الخاص بنا!). أي دقة مؤقّت تصل بـIF=1
    // هنا ستُفسَّر خطأً كـ#DF فوراً. `int 0x80` البرمجية أدناه لا تحتاج
    // IF=1 إطلاقاً (لا تتأثر به) -- فلا خسارة من إبقائها معطَّلة هنا.
    "push rax",         // RFLAGS (بلا تعديل -- كما وُرِثت من kernel_main)
    "push 0x1B",        // CS = USER_CODE_SEL|RPL3 (gdt::USER_CODE_SEL)
    "push rdi",         // RIP
    "iretq",
);

extern "C" {
    /// من منظور المُستدعي (Rust) تبدو دالة عادية **تُرجع فعلاً** بعد
    /// اكتمال الرحلة كاملة (Ring 0 → Ring 3 → `int 0x80` → Ring 0) --
    /// السحر يحدث عبر `syscall_handler_rust` في idt.rs، وليس هنا.
    fn enter_ring3(code_virt: u64, stack_top: u64, save_ctx: *mut Context);
}

// النصف المقابل لـ `enter_ring3` أعلاه -- تُستدعى من `syscall_handler_rust`
// (idt.rs) بعد التقاط `int 0x80`، **بدل** `iretq` العادية (التي كانت
// ستُعيد التنفيذ داخل Ring 3 من جديد، غير مفيد هنا). تستعيد rsp من
// [rdi] (عنوان RING3_DEMO_RETURN)، تُفرغ الستة سجلات المحفوظة، ثم `ret`
// عادية -- تستأنف التنفيذ *فعلياً* عند التعليمة التالية مباشرة بعد
// `enter_ring3(...)` داخل main.rs، وكأن شيئاً غير عادي لم يحدث إطلاقاً.
core::arch::global_asm!(
    ".global resume_after_ring3",
    "resume_after_ring3:",
    "mov ax, 0x10",     // KERNEL_DATA_SEL (gdt::KERNEL_DATA_SEL)
    "mov ds, ax",
    "mov es, ax",
    "mov fs, ax",
    "mov gs, ax",
    "mov ss, ax",
    "mov rsp, [rdi]",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop rbp",
    "pop rbx",
    "ret",
);

extern "C" {
    pub fn resume_after_ring3(saved_ctx: *const Context) -> !;
}

/// # Safety
/// يجب أن يكون `RING3_CODE_VIRT`/`RING3_STACK_VIRT_BASE` مُعيَّنين فعلاً
/// (عبر `paging::map_to` بأعلام `USER_ACCESSIBLE` مناسبة) في جدول P4
/// النشط حالياً *قبل* هذا الاستدعاء، وإلا فأول تعليمة تُنفَّذ في Ring 3
/// ستُطلق #PF فوري (لا يوجد معالج #PF قابل للاستمرار حالياً -- قاتل).
pub unsafe fn run_ring3_demo() {
    enter_ring3(RING3_CODE_VIRT, RING3_STACK_VIRT_BASE + crate::paging::PAGE_SIZE, &raw mut RING3_DEMO_RETURN);
}

// ============================================================
// المكوّن 7.3: عملية Ring 3 حقيقية مُدارة عبر Process/Scheduler
// ============================================================
//
// خلافاً لـ `enter_ring3` أعلاه (تُستدعى كدالة Rust عادية عبر `call`،
// تتلقى وسائطها عبر rdi/rsi/rdx حسب System V ABI)، هذه الدالة **لا
// تُستدعى من Rust إطلاقاً**. عنوانها هو ما يُزرَع كـ"عنوان عودة" مباشرة
// على مكدس عملية جديدة (`Process::new_ring3` في process.rs)، فتُستدعى
// حصراً عبر تعليمة `ret` داخل `switch_context` عند أول تبديل نحو هذه
// العملية -- تماماً كما يُستدعى `entry_point` لأي عملية Ring 0 عادية،
// لكن هذه المرة الدالة المزروعة وسيطة (Trampoline) وليست عملاً فعلياً.
//
// بما أنها تُستدعى عبر `ret` لا `call`، **لا وسائط ABI حقيقية ممكنة**.
// بدلاً من ذلك، `Process::new_ring3` زرعت مسبقاً القيمتين المطلوبتين في
// r15 (عنوان كود Ring 3) وr14 (قمة مكدس Ring 3) ضمن "السجلات الستة
// المحفوظة" التي يُفرغها `switch_context` (pop) *قبل* الوصول هنا مباشرة
// -- فتصلان جاهزتين في هذين السجلين تحديداً بمجرد بدء تنفيذ هذه الدالة.
core::arch::global_asm!(
    ".global ring3_entry_trampoline",
    "ring3_entry_trampoline:",
    // r15 = عنوان كود Ring 3 (RIP المستهدف)، r14 = قمة مكدس Ring 3 (RSP)
    "mov ax, 0x23",     // USER_DATA_SEL|RPL3
    "mov ds, ax",
    "mov es, ax",
    "mov fs, ax",
    "mov gs, ax",
    "push 0x23",        // SS
    "push r14",         // RSP = قمة مكدس Ring 3
    "pushfq",
    "pop rax",
    // خلافاً لـ enter_ring3 (عرض 7.2 المعزول)، هنا **نُفعِّل IF=1 عمداً**:
    // هذه عملية حقيقية عبر Scheduler، تُستدعى فقط بعد أن يكون PIC مُعاد
    // توجيهه فعلاً (main.rs يضمن هذا الترتيب) -- المؤقت يجب أن يقاطعها
    // بأمان تام لإثبات "قابلية المقاطعة الفعلية" المطلوبة من 7.3 الكامل.
    "or rax, 0x200",
    "push rax",         // RFLAGS مع IF=1
    "push 0x1B",        // CS = USER_CODE_SEL|RPL3
    "push r15",         // RIP = عنوان كود Ring 3
    "iretq",
);

extern "C" {
    pub fn ring3_entry_trampoline();
}
