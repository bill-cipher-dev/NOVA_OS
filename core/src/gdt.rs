// NOVA_OS - core/src/gdt.rs
//
// المكوّن 7.1: GDT الموسّع + TSS -- أول خطوة نحو Ring 3/Syscalls حقيقية.
//
// نفس فلسفة idt.rs بالضبط: جدول ثابت يُبنى ويُحمَّل من Rust مباشرة، يستبدل
// GDT المؤقت الذي بناه entry.asm عند الإقلاع (Null + Kernel Code فقط) بجدول
// كامل يحوي أيضاً: Kernel Data، User Code، User Data، وTSS.
//
// لماذا الآن، قبل أي قفزة فعلية لـ Ring 3:
// x86_64 Long Mode لا تملك "تبديل مهام" عتادياً (خلافاً لـ 32-بت) -- TSS
// هنا مُستخدَمة فقط لغرض واحد حرِج: حمل RSP0 (عنوان مكدس نواة احتياطي).
// بلا TSS.RSP0 صالح، أي مقاطعة/استثناء يحدث أثناء تنفيذ كود بمستوى امتياز
// 3 (Ring 3) سينتج عطلاً فورياً (المعالج لا يجد مكدساً آمناً يُبدّل SS:RSP
// إليه تلقائياً عند رفع مستوى الامتياز من 3 إلى 0) -- هذا يجب أن يكون
// جاهزاً ومُختبَراً *قبل* أي محاولة قفزة فعلية لـ Ring 3، لا أثناءها أو بعدها.
//
// هذا المكوّن لا يقفز لـ Ring 3 بعد -- فقط يبني ويُحمِّل البنية التحتية
// اللازمة (GDT الموسّع + TSS)، ويتحقق من نجاح التحميل. القفزة الفعلية
// (المكوّن 7.2) ستُبنى فوق هذا الأساس بعد تأكيد نجاحه هنا أولاً.

use core::arch::asm;

/// محجوز لـ 7.2 (لم يُستخدَم بعد -- `gdt_reload_cs` يحمل نفس القيمة
/// مباشرة كرقم خام لأسباب موضَّحة عندها، لا عبر هذا الثابت).
#[allow(dead_code)]
pub const KERNEL_CODE_SEL: u16 = 0x08;
pub const KERNEL_DATA_SEL: u16 = 0x10;
/// بت RPL=3 (Requested Privilege Level) مُضمَّن في المُحدِّد (Selector)
/// نفسه، لا في الوصف (Descriptor) -- انظر Intel SDM Vol.3، القسم 3.4.2.
/// محجوز لـ 7.2: أول قفزة فعلية لـ Ring 3 ستحمّل CS بهذا المُحدِّد.
#[allow(dead_code)]
pub const USER_CODE_SEL: u16 = 0x18 | 3;
/// محجوز لـ 7.2 بنفس منطق USER_CODE_SEL أعلاه (لـ SS/DS/ES عند Ring 3).
#[allow(dead_code)]
pub const USER_DATA_SEL: u16 = 0x20 | 3;
/// محدد مقطع كود المستخدم 64-بت المطلوب معمارياً لتعليمة sysretq (المرحلة 15).
#[allow(dead_code)]
pub const USER_CODE64_SEL: u16 = 0x28 | 3;
pub const TSS_SEL: u16 = 0x30;

/// 8 مدخلات u64: Null, Kernel Code, Kernel Data, User Code, User Data, User Code 64-bit,
/// TSS (يحتل مدخلين كاملين في 64-بت لأن القاعدة/Base امتدت لـ 64 بت).
const GDT_ENTRY_COUNT: usize = 8;
static mut GDT: [u64; GDT_ENTRY_COUNT] = [0; GDT_ENTRY_COUNT];

#[repr(C, packed)]
struct GdtPointer {
    limit: u16,
    base: u64,
}

/// المكدس الذي يُشغَّل عليه أي معالج مقاطعة/استثناء يحدث أثناء تنفيذ كود
/// بمستوى امتياز أقل (Ring 3 لاحقاً) -- المعالج يُبدّل SS:RSP لهذا العنوان
/// تلقائياً عند دخول أي بوابة مقاطعة من CPL أعلى لـ CPL=0، *قبل* حتى
/// تنفيذ أول تعليمة من المعالج نفسه. 16KB ثابتة تكفي حالياً (لا استدعاءات
/// متداخلة عميقة متوقَّعة بعد) -- نفس حجم مكدس أي عملية عادية (STACK_SIZE).
const RSP0_STACK_SIZE: usize = 16 * 1024;
#[repr(align(16))]
struct Rsp0Stack([u8; RSP0_STACK_SIZE]);
static mut RSP0_STACK: Rsp0Stack = Rsp0Stack([0; RSP0_STACK_SIZE]);

/// بنية TSS الحقيقية في 64-بت (Intel SDM Vol.3، Figure 8-11) -- 104 بايت.
/// خلافاً لـ 32-بت، لا تبديل مهام عتادي هنا؛ الاستخدام الوحيد المتبقي هو
/// حمل RSPn/ISTn: عناوين مكدس بديلة يُحمِّلها المعالج تلقائياً عند تغيّر
/// مستوى الامتياز، أو (لاحقاً) عند دخول معالج IST مخصَّص (مثلاً #DF على
/// مكدس مضمون السلامة دائماً، بمعزل عن حالة مكدس النواة الحالي).
#[repr(C, packed)]
struct TaskStateSegment {
    reserved0: u32,
    rsp: [u64; 3],
    reserved1: u64,
    ist: [u64; 7],
    reserved2: u64,
    reserved3: u16,
    /// إزاحة خريطة IOPB -- نضعها تساوي حجم TSS نفسه (خارج الحدود عمداً)،
    /// أي "لا خريطة IOPB على الإطلاق" (كل منافذ I/O محظورة من CPL=3 --
    /// قرار أمني مقصود، متوافق مع فلسفة Capabilities: لا وصول مباشر
    /// للعتاد بلا وساطة صريحة).
    iomap_base: u16,
}

static mut TSS: TaskStateSegment = TaskStateSegment {
    reserved0: 0,
    rsp: [0; 3],
    reserved1: 0,
    ist: [0; 7],
    reserved2: 0,
    reserved3: 0,
    iomap_base: core::mem::size_of::<TaskStateSegment>() as u16,
};

/// يبني وصف قطاع كود 64-بت (Executable+S+Present+L) بمستوى امتياز معطى.
/// نفس ترميز البتات المستخدَم يدوياً في entry.asm الأصلي (gdt64.code)،
/// مُعمَّم هنا ليقبل DPL بدل قيمة ثابتة واحدة (0 فقط سابقاً).
fn code_descriptor(dpl: u64) -> u64 {
    (1 << 43) | (1 << 44) | (1 << 47) | (1 << 53) | (dpl << 45)
}

/// وصف قطاع بيانات (Writable+S+Present) -- بلا Executable وبلا L (بلا
/// معنى لقطاعات البيانات في 64-بت أصلاً؛ السجلات DS/ES/FS/GS/SS لا تُستخدم
/// فعلياً للعنونة، لكن تحميلها بوصف صالح لا يزال إلزامياً معمارياً).
fn data_descriptor(dpl: u64) -> u64 {
    (1 << 41) | (1 << 44) | (1 << 47) | (dpl << 45)
}

/// يبني وصف TSS (16 بايت / مدخلين) -- تنسيق مختلف تماماً عن أوصاف
/// الكود/البيانات (Type=0x9 "64-bit TSS (Available)"، S=0 "وصف نظام"،
/// والقاعدة كاملة 64-بت موزَّعة بين المدخلين، وليست 32-بت مقتطعة).
fn tss_descriptor(base: u64, limit: u32) -> (u64, u64) {
    let limit = limit as u64;
    let low = (limit & 0xFFFF)
        | ((base & 0xFFFFFF) << 16)
        | (0x9u64 << 40) // Type = Available 64-bit TSS
        | (1u64 << 47) // Present
        | (((limit >> 16) & 0xF) << 48)
        | (((base >> 24) & 0xFF) << 56);
    let high = (base >> 32) & 0xFFFF_FFFF;
    (low, high)
}

// روتين إعادة تحميل CS -- لا يمكن `mov cs, ax` مباشرة (العتاد يرفضها)،
// الطريقة الوحيدة في 64-بت هي عودة بعيدة (far return) تدفع المُحدِّد
// الجديد ثم عنوان العودة، فيُعيد `retfq` تحميل CS كجزء من العودة نفسها.
// مكتوبة بلغة Assembly صريحة (وليس inline asm!) بنفس منطق switch_context:
// أي كود يتلاعب بمسجلات القطاع الحرجة يستحق التحكم الكامل بلا وساطة المُصرِّف.
core::arch::global_asm!(
    ".global gdt_reload_cs",
    "gdt_reload_cs:",
    "pop rax",       // عنوان العودة الذي وضعه `call` من Rust
    "push 0x08",     // KERNEL_CODE_SEL -- ثابت هنا عمداً (لا قراءة من ثابت Rust
                      // داخل Assembly مباشرة)؛ يجب أن يطابق KERNEL_CODE_SEL أعلاه دائماً.
    "push rax",
    "retfq",
);

extern "C" {
    fn gdt_reload_cs();
}

/// # Safety
/// يجب استدعاؤها مرة واحدة فقط، مبكراً جداً في kernel_main (قبل أي كود
/// آخر يعتمد ضمنياً على GDT entry.asm المؤقت) -- تستبدل ذلك الجدول
/// بالكامل. المقاطعات معطَّلة افتراضياً في هذه اللحظة على أي حال (لا
/// idt::enable_interrupts() استُدعيت بعد)، فلا خطر من مقاطعة تصل أثناء
/// إعادة البناء نفسها.
pub unsafe fn init() {
    let rsp0_top = (&raw const RSP0_STACK.0 as u64) + RSP0_STACK_SIZE as u64;
    TSS.rsp[0] = rsp0_top;

    let tss_base = &raw const TSS as u64;
    let tss_limit = (core::mem::size_of::<TaskStateSegment>() - 1) as u32;
    let (tss_low, tss_high) = tss_descriptor(tss_base, tss_limit);

    GDT[0] = 0; // Null descriptor -- إلزامي
    GDT[1] = code_descriptor(0); // Kernel Code (DPL=0) -- مطابق تماماً لوصف entry.asm الأصلي
    GDT[2] = data_descriptor(0); // Kernel Data (DPL=0) -- جديد، لم يوجد سابقاً
    GDT[3] = code_descriptor(3); // User Code (DPL=3) -- جديد، للمكوّن 7.2
    GDT[4] = data_descriptor(3); // User Data (DPL=3) -- جديد، للمكوّن 7.2
    GDT[5] = code_descriptor(3); // User Code 64-bit (DPL=3) -- للمرحلة 15 (sysretq)
    GDT[6] = tss_low;
    GDT[7] = tss_high;

    let pointer = GdtPointer {
        limit: (core::mem::size_of::<[u64; GDT_ENTRY_COUNT]>() - 1) as u16,
        base: &raw const GDT as u64,
    };
    asm!("lgdt [{}]", in(reg) &pointer, options(readonly, nostack));

    gdt_reload_cs(); // CS تحديداً يتطلب العودة البعيدة أعلاه

    // بقية مسجلات القطاع تُحمَّل مباشرة عبر mov عادية (خلافاً لـ CS).
    asm!(
        "mov ds, ax",
        "mov es, ax",
        "mov fs, ax",
        "mov gs, ax",
        "mov ss, ax",
        in("ax") KERNEL_DATA_SEL,
    );

    asm!("ltr ax", in("ax") TSS_SEL);
}

/// تحميل جدول واصفات المقاطع GDT للنواة على المعالجات الثانوية (AP) وتحديث CS إلى 0x08
pub unsafe fn load_kernel_gdt() {
    let pointer = GdtPointer {
        limit: (core::mem::size_of::<[u64; GDT_ENTRY_COUNT]>() - 1) as u16,
        base: &raw const GDT as u64,
    };
    asm!("lgdt [{}]", in(reg) &pointer, options(readonly, nostack));

    gdt_reload_cs();

    asm!(
        "mov ds, ax",
        "mov es, ax",
        "mov fs, ax",
        "mov gs, ax",
        "mov ss, ax",
        in("ax") KERNEL_DATA_SEL,
    );
}

/// يقرأ مسجل المهمة الحالي (Task Register) عبر `str` -- أداة تحقق/اختبار
/// بحتة، تُستخدَم من main.rs للتأكد أن `ltr` نجحت فعلياً، لا فقط أن
/// التنفيذ استمر بلا عطل (استمرار التنفيذ وحده لا يثبت أن TSS_SEL بالذات
/// هو ما حُمِّل فعلياً).
pub fn read_task_register() -> u16 {
    let tr: u16;
    unsafe {
        asm!("str {0:x}", out(reg) tr);
    }
    tr
}

/// يقرأ القيمة الفعلية المخزَّنة حالياً في TSS.rsp[0] -- أداة تشخيص بحتة
/// (وليست جزءاً من أي مسار تنفيذ حرِج)، لإثبات أن `init()` ضبطته فعلاً
/// لعنوان منطقي داخل RSP0_STACK وليس صفراً أو قيمة عشوائية.
#[allow(dead_code)]
pub unsafe fn debug_rsp0() -> u64 {
    TSS.rsp[0]
}

/// يبدّل `TSS.rsp[0]` ديناميكياً -- المكوّن 7.3. يُستدعى من `scheduler.rs`
/// (مرة واحدة كافية عند `start()`، انظر شرحها هناك) قبل تفعيل أي عملية
/// عبر Scheduler، ومن `return_to_kernel()` للاستعادة الآمنة عند العودة.
///
/// # Safety
/// `rsp0` يجب أن يشير لعنوان صالح **قابل للترجمة تحت جدول P4 الذي سيكون
/// نشطاً فعلياً** لحظة أي مقاطعة قادمة تستهلك RSP0 -- ليس بالضرورة تحت
/// الجدول النشط الآن، بل تحت أي جدول سيصبح نشطاً لاحقاً قبل أي مقاطعة.
pub unsafe fn set_rsp0(rsp0: u64) {
    TSS.rsp[0] = rsp0;
}

/// عنوان RSP0 "الآمن الافتراضي" (نفس ما يضبطه `init()`) -- عنوان يبقى
/// صالحاً دائماً تحت *أي* جدول P4 (بما فيه جدول النواة نفسه، لأن
/// RSP0_STACK جزء من صورة النواة المُعيَّنة بالهوية دائماً)، خلافاً لعنوان
/// مكدس أي عملية (صالح فقط تحت جدولها الخاص). `return_to_kernel()` تستعيد
/// هذه القيمة صراحة، تماماً كما تستعيد `kernel_p4_phys()` لـ CR3.
pub unsafe fn kernel_rsp0() -> u64 {
    (&raw const RSP0_STACK.0 as u64) + RSP0_STACK_SIZE as u64
}
