// NOVA_OS - core/src/idt.rs
//
// جدول وصف المقاطعات (IDT) ومعالجات الاستثناءات الأساسية. بدون هذا
// الملف، أي استثناء (حتى #BP اختباري بسيط) يُسبب Triple Fault فوري --
// إعادة تشغيل صامتة للمعالج بلا أي رسالة خطأ.
//
// ✅ الدَين التقني المذكور سابقاً أُغلق بالكامل الآن: `breakpoint_handler`،
// `double_fault_handler`، و`general_protection_fault_handler` حُوِّلت
// جميعها من extern "x86-interrupt" (ميزة nightly غير مستقرة) إلى stubs
// يدوية بلغة Assembly، بنفس نمط timer_interrupt_stub وpage_fault_stub
// بالضبط (اللذان كسرا فعلياً على هذه السلسلة الأدواتية قبل هذا التحويل).
// لم يعد أي معالج في هذا الملف يعتمد على تلك الميزة غير المستقرة إطلاقاً.

use crate::serial::Serial;

/// الإطار الذي يضعه المعالج تلقائياً على المكدس عند أي مقاطعة/استثناء
/// (بدون رمز خطأ). هذا التخطيط مُملى من العتاد نفسه (Intel SDM)، وليس
/// اختياراً منا. لم يعد أي معالج في هذا الملف يستخدم هذا النوع مباشرة
/// بعد تحويل الجميع لـ stubs يدوية تقرأ الإطار عبر إزاحات ثابتة من
/// المكدس مباشرة -- محتفَظ به فقط كتوثيق دقيق للتخطيط الذي تفترضه كل
/// تلك الإزاحات اليدوية ضمنياً.
#[allow(dead_code)]
#[repr(C)]
pub struct InterruptStackFrame {
    pub instruction_pointer: u64,
    pub code_segment: u64,
    pub cpu_flags: u64,
    pub stack_pointer: u64,
    pub stack_segment: u64,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct IdtEntry {
    offset_low: u16,
    selector: u16,
    ist: u8,
    type_attr: u8,
    offset_mid: u16,
    offset_high: u32,
    reserved: u32,
}

impl IdtEntry {
    const fn missing() -> Self {
        IdtEntry {
            offset_low: 0,
            selector: 0,
            ist: 0,
            type_attr: 0, // Present=0 -- أي مقاطعة غير معرَّفة صراحة تُسبب #DF بدل Triple Fault صامت
            offset_mid: 0,
            offset_high: 0,
            reserved: 0,
        }
    }

    fn set_handler(&mut self, handler_addr: u64) {
        self.offset_low = handler_addr as u16;
        self.offset_mid = (handler_addr >> 16) as u16;
        self.offset_high = (handler_addr >> 32) as u32;
        // CODE_SEG من boot/entry.asm (gdt64.code) = 0x08 -- أول واصف بعد
        // الواصف الفارغ الإلزامي، بحجم 8 بايت لكل واصف.
        self.selector = 0x08;
        self.ist = 0; // لا IST بعد (قيد موثّق -- انظر الشرح النظري أعلاه)
        // Present=1, DPL=00 (Ring 0 فقط), Type=1110 (Interrupt Gate 64-bit)
        self.type_attr = 0x8E;
    }

    /// نفس set_handler تماماً، لكن DPL=11 (Ring 3) بدل 00 -- **إلزامية**
    /// لأي بوابة يُراد استدعاؤها عبر `int n` من كود بمستوى امتياز 3
    /// (المكوّن 7.2). خلافاً للمقاطعات/الاستثناءات العتادية (التي تتجاوز
    /// فحص DPL دائماً بصرف النظر عن قيمته)، `int n` البرمجية تفحص أن
    /// DPL البوابة >= CPL المستدعي صراحة -- تركها 00 هنا يُنتج #GP فوري
    /// عند أي محاولة استدعاء من Ring 3، حتى لو كان المعالج نفسه صحيحاً
    /// تماماً بخلاف ذلك.
    fn set_handler_user(&mut self, handler_addr: u64) {
        self.set_handler(handler_addr);
        self.type_attr = 0xEE; // Present=1, DPL=11, Type=1110
    }
}

#[repr(C, packed)]
struct IdtDescriptor {
    limit: u16,
    base: u64,
}

static mut IDT: [IdtEntry; 256] = [IdtEntry::missing(); 256];

/// عدّاد الدقات -- AtomicU64 وليس u64 عادي، لأن هذا المتغير يُكتب من
/// داخل معالج مقاطعة (سياق قد "يقتحم" أي لحظة تنفيذ أخرى) ويُقرأ من
/// kernel_main العادي في آنٍ آخر. عملية ذرية واحدة تكفي هنا (بلا Mutex)
/// لأن العملية الوحيدة هي "زيادة بواحد" -- لا حالة مركّبة تحتاج حماية أكبر.
pub static TICKS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

pub fn ticks() -> u64 {
    TICKS.load(core::sync::atomic::Ordering::Relaxed)
}

// نقطة دخول IRQ0 مكتوبة يدوياً بلغة Assembly -- بدل الاعتماد على ميزة
// nightly غير مستقرة (extern "x86-interrupt") التي أثبتت تجريبياً أنها
// تُولّد كوداً معطوباً على هذه السلسلة الأدواتية (يُسبب #UD فوراً عند
// أول استدعاء فعلي). هذا النهج مطابق تماماً لفلسفة switch_context: نتحكم
// بكل تعليمة يدوياً بدل الوثوق بكود مُولَّد آلياً غير مُختبَر بما يكفي.
//
// نحفظ يدوياً كل السجلات العامة (وليس فقط Callee-Saved كما في
// switch_context) لأن هذا كود مقاطعة عتاد حقيقي -- لا نعرف ماذا كان
// الكود المقاطَع يستخدم من سجلات مؤقتة (Caller-Saved) في تلك اللحظة
// بالضبط، بعكس تبديل السياق التعاوني حيث اتفاقية الاستدعاء تضمن ذلك.
core::arch::global_asm!(
    ".global timer_interrupt_stub",
    "timer_interrupt_stub:",
    "push rax",
    "push rbx",
    "push rcx",
    "push rdx",
    "push rsi",
    "push rdi",
    "push rbp",
    "push r8",
    "push r9",
    "push r10",
    "push r11",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "mov ax, 0x10",
    "mov ds, ax",
    "mov es, ax",
    "call timer_handler_rust",
    "test byte ptr [rsp + 128], 3",
    "jz 1f",
    "mov ax, 0x23",
    "mov ds, ax",
    "mov es, ax",
    "jmp 2f",
    "1:",
    "mov ax, 0x10",
    "mov ds, ax",
    "mov es, ax",
    "mov ss, ax",
    "2:",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop r11",
    "pop r10",
    "pop r9",
    "pop r8",
    "pop rbp",
    "pop rdi",
    "pop rsi",
    "pop rdx",
    "pop rcx",
    "pop rbx",
    "pop rax",
    "iretq",
);

extern "C" {
    fn timer_interrupt_stub();
}

/// الجزء المنطقي الفعلي بلغة Rust عادية (extern "C" قياسي، وليس ABI
/// المقاطعات غير المستقر) -- يُستدعى عبر `call` عادي من الـ stub أعلاه،
/// تماماً كأي دالة عادية أخرى في المشروع.
#[no_mangle]
extern "C" fn timer_handler_rust() {
    TICKS.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    unsafe {
        crate::pic::send_eoi(0);
        // يجب أن يحدث EOI *قبل* أي تبديل سياق محتمل -- وإلا فإن الـ PIC
        // سيعتقد أن IRQ0 "ما زال قيد المعالجة" للأبد، حتى لو انتقلنا
        // فعلياً لعملية أخرى تماماً بعد هذا السطر مباشرة.
        crate::scheduler::on_timer_tick();
    }
}

// نقطة دخول #BP مكتوبة يدوياً -- بلا رمز خطأ (مطابق تماماً لتخطيط
// timer_interrupt_stub)، لكن خلافاً لـ IRQ0، هذا استثناء *مزامن* حقيقي
// (ينتج عن تعليمة `int3` التي نفّذها الكود المقاطَع نفسه، وليس عتاداً
// خارجياً) -- المعالج يجب أن يستأنف التنفيذ *بعد* نقطة التوقف مباشرة عبر
// iretq تماماً كأي IRQ عادي، فلا فرق فعلي في شكل الـ stub نفسه.
core::arch::global_asm!(
    ".global breakpoint_stub",
    "breakpoint_stub:",
    "push rax",
    "push rbx",
    "push rcx",
    "push rdx",
    "push rsi",
    "push rdi",
    "push rbp",
    "push r8",
    "push r9",
    "push r10",
    "push r11",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "call breakpoint_handler_rust",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop r11",
    "pop r10",
    "pop r9",
    "pop r8",
    "pop rbp",
    "pop rdi",
    "pop rsi",
    "pop rdx",
    "pop rcx",
    "pop rbx",
    "pop rax",
    "iretq",
);

extern "C" {
    fn breakpoint_stub();
}

// نقطة دخول IRQ1 (لوحة المفاتيح) -- المرحلة 9: Hardware IRQs to IPC
core::arch::global_asm!(
    ".global keyboard_interrupt_stub",
    "keyboard_interrupt_stub:",
    "push rax",
    "push rbx",
    "push rcx",
    "push rdx",
    "push rsi",
    "push rdi",
    "push rbp",
    "push r8",
    "push r9",
    "push r10",
    "push r11",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "mov ax, 0x10",
    "mov ds, ax",
    "mov es, ax",
    "call keyboard_handler_rust",
    "test byte ptr [rsp + 128], 3",
    "jz 1f",
    "mov ax, 0x23",
    "mov ds, ax",
    "mov es, ax",
    "jmp 2f",
    "1:",
    "mov ax, 0x10",
    "mov ds, ax",
    "mov es, ax",
    "mov ss, ax",
    "2:",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop r11",
    "pop r10",
    "pop r9",
    "pop r8",
    "pop rbp",
    "pop rdi",
    "pop rsi",
    "pop rdx",
    "pop rcx",
    "pop rbx",
    "pop rax",
    "iretq",
);

extern "C" {
    fn keyboard_interrupt_stub();
}

/// جدول ربط مقاطعات العتاد بـ Endpoints (المرحلة 9.2).
pub static mut IRQ_BINDINGS: [Option<crate::caps::ObjectId>; 16] = [None; 16];

/// يربط مقاطعة عتادية بـ Endpoint محدد.
pub unsafe fn bind_irq_endpoint(irq: u8, endpoint: crate::caps::ObjectId) {
    if (irq as usize) < 16 {
        IRQ_BINDINGS[irq as usize] = Some(endpoint);
    }
}

pub unsafe fn clear_irq_bindings() {
    let bindings = &mut *(&raw mut IRQ_BINDINGS);
    for slot in bindings.iter_mut() {
        *slot = None;
    }
}

/// يوزِّع حدث المقاطعة العتادية كرسالة IPC موجهة للـ Endpoint المربوط (المرحلة 9.2).
pub unsafe fn dispatch_irq_event(irq: u8, data_byte: u8) {
    if (irq as usize) < 16 {
        if let Some(endpoint_obj) = IRQ_BINDINGS[irq as usize] {
            if let Some(registry) = (&mut *(&raw mut crate::ipc::ENDPOINT_REGISTRY)).as_mut() {
                crate::ALLOCATOR.use_kernel_heap();
                let msg = crate::ipc::Message::new(alloc::vec![irq, data_byte]);
                let _ = registry.send_raw(endpoint_obj, msg);
                crate::scheduler::unblock_first_waiting(endpoint_obj);
            }
        }
    }
}

#[no_mangle]
extern "C" fn keyboard_handler_rust() {
    unsafe {
        let scancode = crate::pic::read_port_u8(0x60);
        crate::keyboard::push_scancode_irq(scancode);
        dispatch_irq_event(1, scancode);
        crate::pic::send_eoi(1);
    }
}

// نقطة دخول IRQ12 (الفأرة PS/2) -- المرحلة 30: Hardware Mouse Driver & Live Cursor
core::arch::global_asm!(
    ".global mouse_interrupt_stub",
    "mouse_interrupt_stub:",
    "push rax",
    "push rbx",
    "push rcx",
    "push rdx",
    "push rsi",
    "push rdi",
    "push rbp",
    "push r8",
    "push r9",
    "push r10",
    "push r11",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "mov ax, 0x10",
    "mov ds, ax",
    "mov es, ax",
    "call mouse_handler_rust",
    "test byte ptr [rsp + 128], 3",
    "jz 1f",
    "mov ax, 0x23",
    "mov ds, ax",
    "mov es, ax",
    "jmp 2f",
    "1:",
    "mov ax, 0x10",
    "mov ds, ax",
    "mov es, ax",
    "mov ss, ax",
    "2:",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop r11",
    "pop r10",
    "pop r9",
    "pop r8",
    "pop rbp",
    "pop rdi",
    "pop rsi",
    "pop rdx",
    "pop rcx",
    "pop rbx",
    "pop rax",
    "iretq",
);

extern "C" {
    fn mouse_interrupt_stub();
}

#[no_mangle]
extern "C" fn mouse_handler_rust() {
    unsafe {
        let byte = crate::pic::read_port_u8(0x60);
        crate::mouse::push_mouse_byte_irq(byte);
        dispatch_irq_event(12, byte);
        crate::pic::send_eoi(12);
    }
}

// نقطتا دخول #DF و#GP مكتوبتان يدوياً -- كلاهما يدفع رمز خطأ (Error Code)
// حقيقياً على المكدس (مطابق تماماً لتخطيط page_fault_stub)، وكلاهما
// **قاتل دائماً** في هذه المرحلة (لا آلية استرداد بعد) -- معالج Rust
// لكل منهما بتوقيع `-> !`، فلا حاجة فعلياً لتنظيف/iretq بعد الاستدعاء
// (غير قابل للوصول بضمان الترجمة)، لكن نُبقي `hlt` احترازية صريحة في
// نهاية كل stub تحسّباً فقط، بلا اعتماد فعلي عليها.
core::arch::global_asm!(
    ".global double_fault_stub",
    "double_fault_stub:",
    "push rax",
    "push rbx",
    "push rcx",
    "push rdx",
    "push rsi",
    "push rdi",
    "push rbp",
    "push r8",
    "push r9",
    "push r10",
    "push r11",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    // بعد 15 push (120 بايت)، رمز الخطأ عند [rsp+120] -- #DF يدفع دائماً 0
    // حسب Intel SDM، لكن نقرأه فعلياً بدل افتراض القيمة لثبات النمط.
    "mov rdi, [rsp + 120]",
    "call double_fault_handler_rust",
    "2:",
    "hlt",
    "jmp 2b",
);

extern "C" {
    fn double_fault_stub();
}

core::arch::global_asm!(
    ".global general_protection_fault_stub",
    "general_protection_fault_stub:",
    "push rax",
    "push rbx",
    "push rcx",
    "push rdx",
    "push rsi",
    "push rdi",
    "push rbp",
    "push r8",
    "push r9",
    "push r10",
    "push r11",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "mov rdi, [rsp + 120]",
    "call general_protection_fault_handler_rust",
    "2:",
    "hlt",
    "jmp 2b",
);

extern "C" {
    fn general_protection_fault_stub();
}

// نقطة دخول int 0x80 -- بلا رمز خطأ (استثناء برمجي مقصود من الكود نفسه،
// لا خطأ عتادي). منذ 7.3: أصبحت **قابلة للاستئناف حقاً** -- تحفظ كل
// السجلات (مثل page_fault_stub تماماً)، تستدعي المعالج المنطقي، ثم تُفرغ
// السجلات وتُنفّذ `iretq` (لا `hlt` احترازية بعد الآن؛ الافتراضي الجديد
// هو "استأنف Ring 3"، وليس "لا تعود أبداً" كما كان في عرض 7.2 المعزول).
core::arch::global_asm!(
    ".global syscall_stub",
    "syscall_stub:",
    "push rax",
    "push rbx",
    "push rcx",
    "push rdx",
    "push rsi",
    "push rdi",
    "push rbp",
    "push r8",
    "push r9",
    "push r10",
    "push r11",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "mov ax, 0x10",
    "mov ds, ax",
    "mov es, ax",
    "mov rdi, rsp", // مؤشر لكامل إطار السجلات المحفوظة -- يقرأه/يعدّله المعالج المنطقي
    "call syscall_handler_rust",
    "test byte ptr [rsp + 128], 3",
    "jz 1f",
    "mov ax, 0x23",
    "mov ds, ax",
    "mov es, ax",
    "jmp 2f",
    "1:",
    "mov ax, 0x10",
    "mov ds, ax",
    "mov es, ax",
    "mov ss, ax",
    "2:",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop r11",
    "pop r10",
    "pop r9",
    "pop r8",
    "pop rbp",
    "pop rdi",
    "pop rsi",
    "pop rdx",
    "pop rcx",
    "pop rbx",
    "pop rax",
    "iretq",
);

core::arch::global_asm!(
    ".global delegate_cap_on_kernel_stack",
    "delegate_cap_on_kernel_stack:",
    // System V AMD64:
    // rdi = child_p4
    // rsi = parent_p4
    // rdx = child_heap
    // rcx = child_caps
    // r8  = init_obj_raw
    // r9  = rights_raw
    // [rsp + 8] = kernel_stack_top
    "push rbp",
    "push rbx",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "mov r12, rsp",           // save parent stack pointer in callee-saved r12
    "mov rsp, [r12 + 56]",    // 6 pushes (48) + return address (8) = 56 bytes. Load kernel_stack_top
    "call do_cap_delegation_rust",
    "mov rsp, r12",           // restore parent stack pointer
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop rbx",
    "pop rbp",
    "ret",
);

extern "C" {
    fn syscall_stub();
    #[allow(improper_ctypes)]
    fn delegate_cap_on_kernel_stack(
        child_p4: u64,
        parent_p4: u64,
        child_heap: *const crate::heap_allocator::LockedHeap,
        child_caps: *mut crate::caps::CapTable,
        init_obj_raw: u64,
        rights_raw: u32,
        kernel_stack_top: u64,
    );
}

#[no_mangle]
extern "C" fn do_cap_delegation_rust(
    child_p4: u64,
    parent_p4: u64,
    child_heap: *const crate::heap_allocator::LockedHeap,
    child_caps: *mut crate::caps::CapTable,
    init_obj_raw: u64,
    rights_raw: u32,
) {
    unsafe {
        crate::paging::switch_to(child_p4);
        crate::ALLOCATOR.set_current_heap(child_heap);
        let obj = crate::caps::ObjectId(init_obj_raw);
        let rights = crate::caps::Rights(rights_raw);
        (*child_caps).mint(obj, rights);
        crate::ALLOCATOR.use_kernel_heap();
        crate::paging::switch_to(parent_p4);
    }
}

/// تخطيط إطار السجلات المحفوظة تماماً كما دفعتها syscall_stub أعلاه --
/// الحقل الأول (r15) هو آخر ما دُفع، فيقع عند أدنى عنوان ([rsp+0])، وهكذا.
#[repr(C)]
struct SyscallRegs {
    r15: u64,
    r14: u64,
    r13: u64,
    r12: u64,
    r11: u64,
    r10: u64,
    r9: u64,
    r8: u64,
    rbp: u64,
    rdi: u64,
    rsi: u64,
    rdx: u64,
    rcx: u64,
    rbx: u64,
    rax: u64,
}

/// موزِّع Syscalls حقيقي (المكوّن 7.3) -- رقم الاستدعاء في `rax`، الوسائط
/// في `rbx`/`rcx`/... حسب الاصطلاح الذي سنثبّته لاحقاً مع أول Syscall
/// حقيقي متعلق بـ Capabilities/IPC. حالياً 3 أرقام فقط للتحقق من الآلية:
/// 0 = sys_yield، 1 = sys_exit, 2 = sys_print_char (rbx = الحرف).
///
/// **يبقى عرض 7.2 المعزول يعمل بلا أي تغيير** -- يُكتشَف عبر
/// `RING3_DEMO_RETURN.rsp != 0` (لا تُضبَط لغير صفر إلا أثناء ذلك العرض
/// تحديداً)، ويُعاد ضبطها لصفر فور استخدامها لتفادي أي تعارض لاحق مع
/// عمليات Ring 3 حقيقية.
#[no_mangle]
extern "C" fn syscall_handler_rust(regs: *mut SyscallRegs) {
    unsafe {
        if crate::usermode::RING3_DEMO_RETURN.rsp != 0 {
            let mut com1 = Serial::new();
            com1.write_str("  [Ring3->Ring0] int 0x80 trapped! Syscall from user mode CONFIRMED.\n");
            // إصلاح حرج: يجب أخذ نسخة من القيمة *قبل* التصفير، لا بعده --
            // Context تُطبِّق Copy، فهذا نسخ فعلي بالقيمة على المكدس
            // المحلي، مستقل تماماً عن RING3_DEMO_RETURN بعدها. تصفير
            // الأصل ضروري (منع تعارض لاحق مع عمليات Ring 3 حقيقية عبر
            // نفس المتغيّر)، لكن يجب أن يحدث على النسخة المحفوظة بأمان،
            // لا على القيمة التي نحن على وشك استخدامها فعلياً لاستعادة rsp.
            let saved = crate::usermode::RING3_DEMO_RETURN;
            crate::usermode::RING3_DEMO_RETURN.rsp = 0;
            crate::usermode::resume_after_ring3(&saved);
            // لا نصل هنا أبداً -- resume_after_ring3 توقيعها `-> !`.
        }
    }

    let syscall_num = unsafe { (*regs).rax };
    let mut com1 = Serial::new();
    match syscall_num {
        0 => {
            // sys_yield -- نعود هنا لاحقاً بعد دورة جدولة كاملة محتملة،
            // ثم نستأنف Ring 3 عادياً عبر iretq في syscall_stub كالمعتاد.
            unsafe {
                crate::scheduler::yield_now();
            }
        }
        1 => {
            if let Some(pid) = crate::scheduler::current_pid() {
                crate::ai_kernel::anomaly_core::record_syscall(pid, syscall_num, false);
            }
            unsafe {
                crate::scheduler::exit_current_process();
            }
        }
        2 => {
            let ch = unsafe { ((*regs).rbx & 0xFF) as u8 };
            com1.write_byte(ch);
            crate::vga::print_char(ch);
        }
        3 => {
            // sys_send(handle=rbx, payload_byte=أدنى بايت من rcx, cap_handle=rdx) --
            // المرحلة 8: فحص CapTable، تفويض الـ Capability إن طُلب (المرحلة 8.3)،
            // وإيقاظ أي عملية محظورة تنتظر على هذا الـ Endpoint تلقائياً (المرحلة 8.2).
            let handle = unsafe { (*regs).rbx as usize };
            let byte = unsafe { ((*regs).rcx & 0xFF) as u8 };
            let cap_handle = unsafe { (*regs).rdx as usize };
            unsafe {
                let proc = crate::scheduler::current_process();
                let registry_opt: &mut Option<crate::ipc::EndpointRegistry> = &mut *(&raw mut crate::ipc::ENDPOINT_REGISTRY);
                let registry = registry_opt
                    .as_mut()
                    .expect("ipc: EndpointRegistry غير مُهيَّأ -- استدعِ ipc::init_registry أولاً");

                // فحص تفويض الـ Capability إن وُجد مقبض في rdx (المرحلة 8.3)
                let cap_to_send = if cap_handle != 0 {
                    match proc.caps.delegate(cap_handle - 1) {
                        Ok(cap) => Some(cap),
                        Err(_) => {
                            com1.write_str("  [sys_send] DENIED (no GRANT rights on cap to delegate)\n");
                            return;
                        }
                    }
                } else {
                    None
                };

                crate::ALLOCATOR.use_kernel_heap();
                let msg = crate::ipc::Message {
                    data: alloc::vec![byte],
                    cap: cap_to_send,
                    tag: byte as u64,
                    data0: 0,
                    data1: 0,
                    badge: 0,
                };
                let result = crate::ipc::sys_send(&proc.caps, registry, handle, msg);
                crate::ALLOCATOR.set_current_heap(&proc.heap as *const _);

                match result {
                    Ok(endpoint_obj) => {
                        com1.write_str("  [sys_send] OK\n");
                        // المرحلة 8.2: إيقاظ أول عملية محظورة تنتظر على هذا الـ Endpoint
                        if crate::scheduler::unblock_first_waiting(endpoint_obj) {
                            com1.write_str("  [sys_send] Woke up waiting receiver process!\n");
                        }
                    }
                    Err(crate::ipc::IpcError::PermissionDenied) => com1.write_str("  [sys_send] DENIED (insufficient rights)\n"),
                    Err(crate::ipc::IpcError::NoSuchEndpoint) => com1.write_str("  [sys_send] ERROR: no such endpoint\n"),
                    Err(crate::ipc::IpcError::Empty) => unreachable!("sys_send لا يُرجع Empty إطلاقاً"),
                }
            }
        }
        4 => {
            // sys_receive(handle=rbx, non_blocking_flag=rcx) --
            // المرحلة 8: استقبال الرسالة، تفويض الـ Capability (8.3)،
            // وحظر العملية تلقائياً عند فراغ الطابور حتى تصل رسالة (8.2).
            let handle = unsafe { (*regs).rbx as usize };
            let non_blocking = unsafe { (*regs).rcx as usize == 1 };
            unsafe {
                let proc = crate::scheduler::current_process();
                let registry_opt: &mut Option<crate::ipc::EndpointRegistry> = &mut *(&raw mut crate::ipc::ENDPOINT_REGISTRY);
                let registry = registry_opt
                    .as_mut()
                    .expect("ipc: EndpointRegistry غير مُهيَّأ -- استدعِ ipc::init_registry أولاً");

                crate::ALLOCATOR.use_kernel_heap();
                let result = crate::ipc::sys_receive(&proc.caps, registry, handle);
                match result {
                    Ok(msg) => {
                        com1.write_str("  [sys_receive] OK, byte=");
                        let b = *msg.data.first().unwrap_or(&b'?');
                        com1.write_byte(b);
                        (*regs).rax = b as u64;
                        if let Some(cap) = msg.cap {
                            let new_handle = proc.caps.insert_delegated(cap);
                            com1.write_str(" (delegated cap received -> handle ");
                            com1.write_hex64(new_handle as u64);
                            com1.write_str(")");
                        }
                        com1.write_str("\n");
                    }
                    Err(crate::ipc::IpcError::PermissionDenied) => com1.write_str("  [sys_receive] DENIED (insufficient rights)\n"),
                    Err(crate::ipc::IpcError::NoSuchEndpoint) => com1.write_str("  [sys_receive] ERROR: no such endpoint\n"),
                    Err(crate::ipc::IpcError::Empty) => {
                        if non_blocking {
                            com1.write_str("  [sys_receive] Empty (non-blocking)\n");
                        } else {
                            com1.write_str("  [sys_receive] Empty -> Blocking process until message arrives...\n");
                            if let Ok(endpoint_obj) = crate::ipc::check_receive_handle(&proc.caps, handle) {
                                crate::ALLOCATOR.set_current_heap(&proc.heap as *const _);
                                crate::scheduler::block_current_process(endpoint_obj);
                                // بعد استيقاظ العملية، نكون تحت كومة العملية ونعيد استخدام كومة النواة للقراءة
                                crate::ALLOCATOR.use_kernel_heap();
                                let retry = crate::ipc::sys_receive(&proc.caps, registry, handle);
                                if let Ok(msg) = retry {
                                    com1.write_str("  [sys_receive] Woken up! Received byte=");
                                    let b = *msg.data.first().unwrap_or(&b'?');
                                    com1.write_byte(b);
                                    (*regs).rax = b as u64;
                                    if let Some(cap) = msg.cap {
                                        let new_handle = proc.caps.insert_delegated(cap);
                                        com1.write_str(" (delegated cap received -> handle ");
                                        com1.write_hex64(new_handle as u64);
                                        com1.write_str(")");
                                    }
                                    com1.write_str("\n");
                                }
                            }
                        }
                    }
                }
                crate::ALLOCATOR.set_current_heap(&proc.heap as *const _);
            }
        }
        5 => {
            // sys_inb(handle=rbx) -> rax = byte (أو u64::MAX عند الفشل)
            let handle = unsafe { (*regs).rbx as usize };
            unsafe {
                let proc = crate::scheduler::current_process();
                match proc.caps.check(handle, crate::caps::Rights::READ) {
                    Ok(obj) => {
                        if let Some(port) = obj.as_io_port() {
                            let byte = crate::pic::read_port_u8(port);
                            (*regs).rax = byte as u64;
                            com1.write_str("  [sys_inb] OK, port=0x");
                            com1.write_hex64(port as u64);
                            com1.write_str(" byte=0x");
                            com1.write_hex64(byte as u64);
                            com1.write_str("\n");
                        } else {
                            (*regs).rax = u64::MAX;
                            com1.write_str("  [sys_inb] DENIED (not an I/O port object)\n");
                        }
                    }
                    Err(_) => {
                        (*regs).rax = u64::MAX;
                        com1.write_str("  [sys_inb] DENIED (insufficient rights or invalid handle)\n");
                    }
                }
            }
        }
        6 => {
            // sys_outb(handle=rbx, val=rcx) -> rax = 0 (أو u64::MAX عند الفشل)
            let handle = unsafe { (*regs).rbx as usize };
            let val = unsafe { ((*regs).rcx & 0xFF) as u8 };
            unsafe {
                let proc = crate::scheduler::current_process();
                match proc.caps.check(handle, crate::caps::Rights::WRITE) {
                    Ok(obj) => {
                        if let Some(port) = obj.as_io_port() {
                            crate::pic::write_port_u8(port, val);
                            (*regs).rax = 0;
                            com1.write_str("  [sys_outb] OK, port=0x");
                            com1.write_hex64(port as u64);
                            com1.write_str(" val=");
                            com1.write_byte(val);
                            com1.write_str("\n");
                        } else {
                            (*regs).rax = u64::MAX;
                            com1.write_str("  [sys_outb] DENIED (not an I/O port object)\n");
                        }
                    }
                    Err(_) => {
                        (*regs).rax = u64::MAX;
                        com1.write_str("  [sys_outb] DENIED (insufficient rights or invalid handle)\n");
                    }
                }
            }
        }
        7 => {
            // sys_bind_irq(irq_handle=rbx, endpoint_handle=rcx) -> rax = 0 (أو u64::MAX عند الفشل)
            let irq_handle = unsafe { (*regs).rbx as usize };
            let ep_handle = unsafe { (*regs).rcx as usize };
            unsafe {
                let proc = crate::scheduler::current_process();
                let irq_check = proc.caps.check(irq_handle, crate::caps::Rights::READ);
                let ep_check = proc.caps.check(ep_handle, crate::caps::Rights::SEND);

                match (irq_check, ep_check) {
                    (Ok(irq_obj), Ok(ep_obj)) => {
                        if let Some(irq_num) = irq_obj.as_irq() {
                            if ep_obj.is_endpoint() {
                                bind_irq_endpoint(irq_num, ep_obj);
                                crate::pic::unmask_irq(irq_num);
                                (*regs).rax = 0;
                                com1.write_str("  [sys_bind_irq] OK, IRQ ");
                                com1.write_byte_digit(irq_num as u32);
                                com1.write_str(" bound to Endpoint\n");
                            } else {
                                (*regs).rax = u64::MAX;
                                com1.write_str("  [sys_bind_irq] DENIED (target object is not an Endpoint)\n");
                            }
                        } else {
                            (*regs).rax = u64::MAX;
                            com1.write_str("  [sys_bind_irq] DENIED (handle is not an IRQ object)\n");
                        }
                    }
                    _ => {
                        (*regs).rax = u64::MAX;
                        com1.write_str("  [sys_bind_irq] DENIED (insufficient rights)\n");
                    }
                }
            }
        }
        8 => {
            // sys_alloc_frame() -> rax = frame_handle (أو u64::MAX عند الفشل)
            unsafe {
                let proc = crate::scheduler::current_process();
                if let Some(frame) = crate::frame_allocator::alloc_frame() {
                    let obj = crate::caps::ObjectId::frame(frame.start_address);
                    // نمنح حقوق القراءة والكتابة والتفويض (GRANT)
                    let rights = crate::caps::Rights::READ
                        .union(crate::caps::Rights::WRITE)
                        .union(crate::caps::Rights::GRANT);
                    let handle = proc.caps.mint(obj, rights);
                    (*regs).rax = handle as u64;
                    com1.write_str("  [sys_alloc_frame] OK, frame_phys=0x");
                    com1.write_hex64(frame.start_address);
                    com1.write_str(" -> handle ");
                    com1.write_hex64(handle as u64);
                    com1.write_str("\n");
                } else {
                    (*regs).rax = u64::MAX;
                    com1.write_str("  [sys_alloc_frame] FAILED (out of physical frames)\n");
                }
            }
        }
        9 => {
            // sys_map_frame(handle=rbx, virt_addr=rcx, is_writable=rdx) -> rax = 0 (أو u64::MAX)
            let handle = unsafe { (*regs).rbx as usize };
            let virt_addr = unsafe { (*regs).rcx };
            let is_writable = unsafe { (*regs).rdx != 0 };

            // فحص صحة العنوان الافتراضي (محاذاة 4KB وضمن فضاء المستخدم)
            if virt_addr % 4096 != 0 || virt_addr < 0x0000_0000_1000_0000 || virt_addr >= 0x0000_7000_0000_0000 {
                unsafe {
                    (*regs).rax = u64::MAX;
                    com1.write_str("  [sys_map_frame] DENIED (invalid virtual address)\n");
                }
            } else {
                unsafe {
                    let proc = crate::scheduler::current_process();
                    let req_rights = if is_writable {
                        crate::caps::Rights::WRITE
                    } else {
                        crate::caps::Rights::READ
                    };

                    match proc.caps.check(handle, req_rights) {
                        Ok(obj) => {
                            if let Some(phys) = obj.as_frame() {
                                let p4 = crate::paging::table_at(proc.page_table_phys);
                                let mut flags = crate::paging::PageFlags::PRESENT.union(crate::paging::PageFlags::USER_ACCESSIBLE);
                                if is_writable {
                                    flags = flags.union(crate::paging::PageFlags::WRITABLE);
                                }
                                if let Some(allocator) = (&mut *(&raw mut crate::frame_allocator::FRAME_ALLOCATOR)).as_mut() {
                                    crate::paging::map_to(p4, virt_addr, phys, flags, allocator);
                                    crate::paging::flush_tlb_entry(virt_addr);
                                    (*regs).rax = 0;
                                    com1.write_str("  [sys_map_frame] OK, virt=0x");
                                    com1.write_hex64(virt_addr);
                                    com1.write_str(" -> phys=0x");
                                    com1.write_hex64(phys);
                                    com1.write_str("\n");
                                } else {
                                    (*regs).rax = u64::MAX;
                                    com1.write_str("  [sys_map_frame] FAILED (no frame allocator)\n");
                                }
                            } else {
                                (*regs).rax = u64::MAX;
                                com1.write_str("  [sys_map_frame] DENIED (handle is not a Frame object)\n");
                            }
                        }
                        Err(_) => {
                            (*regs).rax = u64::MAX;
                            com1.write_str("  [sys_map_frame] DENIED (insufficient rights)\n");
                        }
                    }
                }
            }
        }
        10 => {
            // sys_unmap_frame(virt_addr=rbx) -> rax = 0
            let virt_addr = unsafe { (*regs).rbx };
            if virt_addr % 4096 != 0 || virt_addr < 0x0000_0000_1000_0000 || virt_addr >= 0x0000_7000_0000_0000 {
                unsafe {
                    (*regs).rax = u64::MAX;
                    com1.write_str("  [sys_unmap_frame] DENIED (invalid virtual address)\n");
                }
            } else {
                unsafe {
                    let proc = crate::scheduler::current_process();
                    let p4 = crate::paging::table_at(proc.page_table_phys);
                    crate::paging::unmap(p4, virt_addr);
                    crate::paging::flush_tlb_entry(virt_addr);
                    (*regs).rax = 0;
                    com1.write_str("  [sys_unmap_frame] OK, virt=0x");
                    com1.write_hex64(virt_addr);
                    com1.write_str("\n");
                }
            }
        }
        11 => {
            // sys_spawn(code_frame_handle=rbx, initial_cap_handle=rcx) -> rax = process_handle (أو u64::MAX)
            let frame_handle = unsafe { (*regs).rbx as usize };
            let initial_cap_handle = unsafe { (*regs).rcx };
            unsafe {
                let proc = crate::scheduler::current_process();
                match proc.caps.check(frame_handle, crate::caps::Rights::READ) {
                    Ok(obj) => {
                        if let Some(code_phys) = obj.as_frame() {
                            static NEXT_CHILD_PID: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(200);
                            let child_pid = NEXT_CHILD_PID.fetch_add(1, core::sync::atomic::Ordering::Relaxed);

                            crate::ALLOCATOR.use_kernel_heap();
                            if let Some(allocator) = (&mut *(&raw mut crate::frame_allocator::FRAME_ALLOCATOR)).as_mut() {
                                let mut child = alloc::boxed::Box::new(crate::process::Process::new_ring3_from_frame(child_pid, code_phys, allocator));

                                // تفويض قدرة أولية للعملية التابعة في الخانة 0 إن طُلبت
                                if initial_cap_handle > 0 {
                                    let parent_h = (initial_cap_handle - 1) as usize;
                                    if let Ok(init_obj) = proc.caps.check(parent_h, crate::caps::Rights::GRANT) {
                                        let child_heap_ptr = &child.heap as *const crate::heap_allocator::LockedHeap;
                                        let child_caps_ptr = &mut child.caps as *mut crate::caps::CapTable;
                                        let delegated_rights = crate::caps::Rights::SEND
                                            .union(crate::caps::Rights::RECEIVE)
                                            .union(crate::caps::Rights::GRANT);
                                        let k_rsp0 = crate::gdt::kernel_rsp0();
                                        delegate_cap_on_kernel_stack(
                                            child.page_table_phys,
                                            proc.page_table_phys,
                                            child_heap_ptr,
                                            child_caps_ptr,
                                            init_obj.0,
                                            delegated_rights.0,
                                            k_rsp0,
                                        );
                                        crate::ALLOCATOR.set_current_heap(&proc.heap as *const _);
                                    }
                                }

                                crate::scheduler::spawn_process(*child);

                                // استعادة مؤشر الأب بعد احتمال إعادة تخصيص مصفوفة العمليات
                                let proc = crate::scheduler::current_process();
                                crate::paging::switch_to(proc.page_table_phys);
                                crate::ALLOCATOR.set_current_heap(&proc.heap as *const _);

                                let proc_obj = crate::caps::ObjectId::process(child_pid);
                                let rights = crate::caps::Rights::READ
                                    .union(crate::caps::Rights::WRITE)
                                    .union(crate::caps::Rights::GRANT);
                                let handle = proc.caps.mint(proc_obj, rights);
                                (*regs).rax = handle as u64;
                                com1.write_str("  [sys_spawn] OK, spawned PID 0x");
                                com1.write_hex64(child_pid);
                                com1.write_str(" -> handle ");
                                com1.write_hex64(handle as u64);
                                com1.write_str("\n");
                            } else {
                                crate::paging::switch_to(proc.page_table_phys);
                                crate::ALLOCATOR.set_current_heap(&proc.heap as *const _);
                                (*regs).rax = u64::MAX;
                                com1.write_str("  [sys_spawn] FAILED (no frame allocator)\n");
                            }
                        } else {
                            (*regs).rax = u64::MAX;
                            com1.write_str("  [sys_spawn] DENIED (handle is not a Frame object)\n");
                        }
                    }
                    Err(_) => {
                        (*regs).rax = u64::MAX;
                        com1.write_str("  [sys_spawn] DENIED (insufficient rights)\n");
                    }
                }
            }
        }
        12 => {
            // sys_process_status(process_handle=rbx) -> rax = status (0: Ready/Running, 1: Blocked, 2: Terminated)
            let handle = unsafe { (*regs).rbx as usize };
            unsafe {
                let proc = crate::scheduler::current_process();
                match proc.caps.check(handle, crate::caps::Rights::READ) {
                    Ok(obj) => {
                        if let Some(pid) = obj.as_process() {
                            if let Some(state) = crate::scheduler::get_process_state(pid) {
                                let code = match state {
                                    crate::process::ProcessState::Ready | crate::process::ProcessState::Running => 0u64,
                                    crate::process::ProcessState::Blocked(_) => 1u64,
                                    crate::process::ProcessState::Terminated => 2u64,
                                };
                                (*regs).rax = code;
                                com1.write_str("  [sys_process_status] OK, PID 0x");
                                com1.write_hex64(pid);
                                com1.write_str(" state=");
                                com1.write_byte_digit(code as u32);
                                com1.write_str("\n");
                            } else {
                                (*regs).rax = u64::MAX;
                                com1.write_str("  [sys_process_status] FAILED (no such PID)\n");
                            }
                        } else {
                            (*regs).rax = u64::MAX;
                            com1.write_str("  [sys_process_status] DENIED (handle is not a Process object)\n");
                        }
                    }
                    Err(_) => {
                        (*regs).rax = u64::MAX;
                        com1.write_str("  [sys_process_status] DENIED (insufficient rights)\n");
                    }
                }
            }
        }
        13 => {
            // sys_kill(process_handle=rbx) -> rax = 0 (أو u64::MAX)
            let handle = unsafe { (*regs).rbx as usize };
            unsafe {
                let proc = crate::scheduler::current_process();
                match proc.caps.check(handle, crate::caps::Rights::WRITE) {
                    Ok(obj) => {
                        if let Some(pid) = obj.as_process() {
                            if crate::scheduler::kill_process(pid) {
                                (*regs).rax = 0;
                                com1.write_str("  [sys_kill] OK, killed PID 0x");
                                com1.write_hex64(pid);
                                com1.write_str("\n");
                            } else {
                                (*regs).rax = u64::MAX;
                                com1.write_str("  [sys_kill] FAILED (no such PID)\n");
                            }
                        } else {
                            (*regs).rax = u64::MAX;
                            com1.write_str("  [sys_kill] DENIED (handle is not a Process object)\n");
                        }
                    }
                    Err(_) => {
                        (*regs).rax = u64::MAX;
                        com1.write_str("  [sys_kill] DENIED (insufficient rights)\n");
                    }
                }
            }
        }
        14 => {
            // sys_register_fault_handler(target_proc_handle=rbx, endpoint_handle=rcx) -> rax = 0 (أو u64::MAX)
            let target_handle = unsafe { (*regs).rbx as usize };
            let ep_handle = unsafe { (*regs).rcx as usize };
            unsafe {
                let proc = crate::scheduler::current_process();
                let ep_obj = match proc.caps.check(ep_handle, crate::caps::Rights::RECEIVE.union(crate::caps::Rights::SEND)) {
                    Ok(obj) => obj,
                    Err(_) => match proc.caps.check(ep_handle, crate::caps::Rights::RECEIVE) {
                        Ok(obj) => obj,
                        Err(_) => match proc.caps.check(ep_handle, crate::caps::Rights::SEND) {
                            Ok(obj) => obj,
                            Err(_) => {
                                (*regs).rax = u64::MAX;
                                com1.write_str("  [sys_register_fault_handler] DENIED (invalid endpoint handle)\n");
                                return;
                            }
                        }
                    }
                };

                let target_pid = if target_handle > 0 {
                    let parent_h = target_handle - 1;
                    match proc.caps.check(parent_h, crate::caps::Rights::WRITE) {
                        Ok(obj) => match obj.as_process() {
                            Some(pid) => pid,
                            None => {
                                (*regs).rax = u64::MAX;
                                com1.write_str("  [sys_register_fault_handler] DENIED (not a Process object)\n");
                                return;
                            }
                        },
                        Err(_) => {
                            (*regs).rax = u64::MAX;
                            com1.write_str("  [sys_register_fault_handler] DENIED (insufficient rights on target process)\n");
                            return;
                        }
                    }
                } else {
                    proc.pid
                };

                if crate::scheduler::set_fault_endpoint(target_pid, ep_obj) {
                    (*regs).rax = 0;
                    com1.write_str("  [sys_register_fault_handler] OK, registered fault endpoint for PID 0x");
                    com1.write_hex64(target_pid);
                    com1.write_str("\n");
                } else {
                    (*regs).rax = u64::MAX;
                    com1.write_str("  [sys_register_fault_handler] FAILED (process not found)\n");
                }
            }
        }
        15 => {
            // sys_get_fault_info(target_proc_handle=rbx) -> rax = fault_addr, rbx = fault_code
            let target_handle = unsafe { (*regs).rbx as usize };
            unsafe {
                let proc = crate::scheduler::current_process();
                let target_pid = if target_handle > 0 {
                    let parent_h = target_handle - 1;
                    match proc.caps.check(parent_h, crate::caps::Rights::READ) {
                        Ok(obj) => match obj.as_process() {
                            Some(pid) => pid,
                            None => {
                                (*regs).rax = u64::MAX;
                                return;
                            }
                        },
                        Err(_) => {
                            (*regs).rax = u64::MAX;
                            return;
                        }
                    }
                } else {
                    proc.pid
                };

                if let Some((addr, code)) = crate::scheduler::get_fault_info(target_pid) {
                    (*regs).rax = addr;
                    (*regs).rbx = code;
                    com1.write_str("  [sys_get_fault_info] OK, PID 0x");
                    com1.write_hex64(target_pid);
                    com1.write_str(" fault_addr=0x");
                    com1.write_hex64(addr);
                    com1.write_str(" code=0x");
                    com1.write_hex64(code);
                    com1.write_str("\n");
                } else {
                    (*regs).rax = u64::MAX;
                }
            }
        }
        16 => {
            // sys_resume_process(target_proc_handle=rbx) -> rax = 0 (أو u64::MAX)
            let target_handle = unsafe { (*regs).rbx as usize };
            unsafe {
                let proc = crate::scheduler::current_process();
                let target_pid = if target_handle > 0 {
                    let parent_h = target_handle - 1;
                    match proc.caps.check(parent_h, crate::caps::Rights::WRITE) {
                        Ok(obj) => match obj.as_process() {
                            Some(pid) => pid,
                            None => {
                                (*regs).rax = u64::MAX;
                                return;
                            }
                        },
                        Err(_) => {
                            (*regs).rax = u64::MAX;
                            return;
                        }
                    }
                } else {
                    (*regs).rax = u64::MAX;
                    return;
                };

                if crate::scheduler::resume_process(target_pid) {
                    (*regs).rax = 0;
                    com1.write_str("  [sys_resume_process] OK, resumed PID 0x");
                    com1.write_hex64(target_pid);
                    com1.write_str("\n");
                } else {
                    (*regs).rax = u64::MAX;
                }
            }
        }
        17 => {
            // sys_map_remote_frame(target_proc_handle=rbx, frame_handle=rcx, virt_addr=rdx, is_writable=r8) -> rax = 0
            let target_handle = unsafe { (*regs).rbx as usize };
            let frame_handle = unsafe { (*regs).rcx as usize };
            let virt_addr = unsafe { (*regs).rdx };
            let is_writable = unsafe { (*regs).r8 != 0 };

            if virt_addr % 4096 != 0 || virt_addr < 0x0000_0000_1000_0000 || virt_addr >= 0x0000_7000_0000_0000 {
                unsafe {
                    (*regs).rax = u64::MAX;
                    com1.write_str("  [sys_map_remote_frame] DENIED (invalid virtual address)\n");
                }
            } else {
                unsafe {
                    let proc = crate::scheduler::current_process();
                    let target_p4_phys = if target_handle > 0 {
                        let parent_h = target_handle - 1;
                        match proc.caps.check(parent_h, crate::caps::Rights::WRITE) {
                            Ok(obj) => match obj.as_process() {
                                Some(pid) => crate::scheduler::get_process_page_table(pid),
                                None => None,
                            },
                            Err(_) => None,
                        }
                    } else {
                        Some(proc.page_table_phys)
                    };

                    match target_p4_phys {
                        Some(p4_phys) => {
                            let req_rights = if is_writable {
                                crate::caps::Rights::WRITE
                            } else {
                                crate::caps::Rights::READ
                            };
                            match proc.caps.check(frame_handle, req_rights) {
                                Ok(obj) => {
                                    if let Some(phys) = obj.as_frame() {
                                        let p4 = crate::paging::table_at(p4_phys);
                                        let mut flags = crate::paging::PageFlags::PRESENT.union(crate::paging::PageFlags::USER_ACCESSIBLE);
                                        if is_writable {
                                            flags = flags.union(crate::paging::PageFlags::WRITABLE);
                                        }
                                        if let Some(allocator) = (&mut *(&raw mut crate::frame_allocator::FRAME_ALLOCATOR)).as_mut() {
                                            crate::paging::map_to(p4, virt_addr, phys, flags, allocator);
                                            crate::paging::flush_tlb_entry(virt_addr);
                                            (*regs).rax = 0;
                                            com1.write_str("  [sys_map_remote_frame] OK, virt=0x");
                                            com1.write_hex64(virt_addr);
                                            com1.write_str(" -> phys=0x");
                                            com1.write_hex64(phys);
                                            com1.write_str("\n");
                                        } else {
                                            (*regs).rax = u64::MAX;
                                        }
                                    } else {
                                        (*regs).rax = u64::MAX;
                                    }
                                }
                                Err(_) => {
                                    (*regs).rax = u64::MAX;
                                }
                            }
                        }
                        None => {
                            (*regs).rax = u64::MAX;
                            com1.write_str("  [sys_map_remote_frame] DENIED (invalid process capability)\n");
                        }
                    }
                }
            }
        }
        18 => {
            // sys_send_msg(handle=rbx, tag=rcx, data0=rdx, data1=r8, cap_handle=r9) -> rax = status
            // المرحلة 14: بروتوكول IPC الموسع متعدد الكلمات عبر السجلات مباشرة.
            let handle = unsafe { (*regs).rbx as usize };
            let tag = unsafe { (*regs).rcx };
            let data0 = unsafe { (*regs).rdx };
            let data1 = unsafe { (*regs).r8 };
            let cap_handle = unsafe { (*regs).r9 as usize };
            unsafe {
                let proc = crate::scheduler::current_process();
                let registry_opt: &mut Option<crate::ipc::EndpointRegistry> = &mut *(&raw mut crate::ipc::ENDPOINT_REGISTRY);
                let registry = registry_opt
                    .as_mut()
                    .expect("ipc: EndpointRegistry غير مُهيَّأ");

                let cap_to_send = if cap_handle != 0 {
                    match proc.caps.delegate(cap_handle - 1) {
                        Ok(cap) => Some(cap),
                        Err(_) => {
                            com1.write_str("  [sys_send_msg] DENIED (no GRANT rights on cap to delegate)\n");
                            (*regs).rax = u64::MAX;
                            return;
                        }
                    }
                } else {
                    None
                };

                crate::ALLOCATOR.use_kernel_heap();
                let msg = crate::ipc::Message::new_register(tag, data0, data1, cap_to_send);
                let result = crate::ipc::sys_send(&proc.caps, registry, handle, msg);
                crate::ALLOCATOR.set_current_heap(&proc.heap as *const _);

                match result {
                    Ok(endpoint_obj) => {
                        com1.write_str("  [sys_send_msg] OK, tag=0x");
                        com1.write_hex64(tag);
                        com1.write_str("\n");
                        (*regs).rax = 0;
                        if crate::scheduler::unblock_first_waiting(endpoint_obj) {
                            com1.write_str("  [sys_send_msg] Woke up waiting receiver!\n");
                        }
                    }
                    Err(crate::ipc::IpcError::PermissionDenied) => {
                        com1.write_str("  [sys_send_msg] DENIED (insufficient rights)\n");
                        (*regs).rax = 1;
                    }
                    Err(crate::ipc::IpcError::NoSuchEndpoint) => {
                        com1.write_str("  [sys_send_msg] ERROR: no such endpoint\n");
                        (*regs).rax = 2;
                    }
                    Err(crate::ipc::IpcError::Empty) => unreachable!(),
                }
            }
        }
        19 => {
            // sys_recv_msg(handle=rbx, non_blocking=rcx) -> rax=status, rbx=tag, rcx=data0, rdx=data1, rsi=cap_h
            // المرحلة 14: استقبال الرسائل الموسعة وتمريرها عبر السجلات مباشرة، مع حظر العملية تلقائياً عند الفراغ.
            let handle = unsafe { (*regs).rbx as usize };
            let non_blocking = unsafe { (*regs).rcx as usize == 1 };
            unsafe {
                let proc = crate::scheduler::current_process();
                let registry_opt: &mut Option<crate::ipc::EndpointRegistry> = &mut *(&raw mut crate::ipc::ENDPOINT_REGISTRY);
                let registry = registry_opt
                    .as_mut()
                    .expect("ipc: EndpointRegistry غير مُهيَّأ");

                crate::ALLOCATOR.use_kernel_heap();
                let result = crate::ipc::sys_receive(&proc.caps, registry, handle);
                match result {
                    Ok(msg) => {
                        com1.write_str("  [sys_recv_msg] OK, tag=0x");
                        com1.write_hex64(msg.tag);
                        com1.write_str(" d0=0x");
                        com1.write_hex64(msg.data0);
                        com1.write_str(" d1=0x");
                        com1.write_hex64(msg.data1);
                        com1.write_str(" badge=0x");
                        com1.write_hex64(msg.badge);
                        (*regs).rax = 0;
                        (*regs).rbx = msg.tag;
                        (*regs).rcx = msg.data0;
                        (*regs).r10 = msg.data0;
                        (*regs).rdx = msg.data1;
                        (*regs).r8 = msg.badge;
                        if let Some(cap) = msg.cap {
                            crate::ALLOCATOR.set_current_heap(&proc.heap as *const _);
                            let new_handle = proc.caps.insert_delegated(cap);
                            (*regs).rsi = (new_handle + 1) as u64;
                            com1.write_str(" (delegated cap -> handle ");
                            com1.write_hex64((new_handle + 1) as u64);
                            com1.write_str(")");
                        } else {
                            (*regs).rsi = 0;
                        }
                        com1.write_str("\n");
                    }
                    Err(crate::ipc::IpcError::PermissionDenied) => {
                        com1.write_str("  [sys_recv_msg] DENIED (insufficient rights)\n");
                        (*regs).rax = 1;
                    }
                    Err(crate::ipc::IpcError::NoSuchEndpoint) => {
                        com1.write_str("  [sys_recv_msg] ERROR: no such endpoint\n");
                        (*regs).rax = 2;
                    }
                    Err(crate::ipc::IpcError::Empty) => {
                        if non_blocking {
                            com1.write_str("  [sys_recv_msg] Empty (non-blocking)\n");
                            (*regs).rax = 3;
                        } else {
                            com1.write_str("  [sys_recv_msg] Empty -> Blocking process until message arrives...\n");
                            if let Ok(endpoint_obj) = crate::ipc::check_receive_handle(&proc.caps, handle) {
                                crate::ALLOCATOR.set_current_heap(&proc.heap as *const _);
                                crate::scheduler::block_current_process(endpoint_obj);
                                crate::ALLOCATOR.use_kernel_heap();
                                let retry = crate::ipc::sys_receive(&proc.caps, registry, handle);
                                if let Ok(msg) = retry {
                                    com1.write_str("  [sys_recv_msg] Woken up! tag=0x");
                                    com1.write_hex64(msg.tag);
                                    com1.write_str(" d0=0x");
                                    com1.write_hex64(msg.data0);
                                    com1.write_str(" d1=0x");
                                    com1.write_hex64(msg.data1);
                                    com1.write_str(" badge=0x");
                                    com1.write_hex64(msg.badge);
                                    (*regs).rax = 0;
                                    (*regs).rbx = msg.tag;
                                    (*regs).rcx = msg.data0;
                                    (*regs).r10 = msg.data0;
                                    (*regs).rdx = msg.data1;
                                    (*regs).r8 = msg.badge;
                                    if let Some(cap) = msg.cap {
                                        crate::ALLOCATOR.set_current_heap(&proc.heap as *const _);
                                        let new_handle = proc.caps.insert_delegated(cap);
                                        (*regs).rsi = (new_handle + 1) as u64;
                                        com1.write_str(" (delegated cap -> handle ");
                                        com1.write_hex64((new_handle + 1) as u64);
                                        com1.write_str(")");
                                    } else {
                                        (*regs).rsi = 0;
                                    }
                                    com1.write_str("\n");
                                } else {
                                    (*regs).rax = 3;
                                }
                            }
                        }
                    }
                }
                crate::ALLOCATOR.set_current_heap(&proc.heap as *const _);
            }
        }
        20 => {
            // sys_mint_badge(src_handle=rbx, badge=rcx) -> rax=status, rbx=new_handle
            // المرحلة 17: اشتقاق قدرة مختومة (seL4-Style Capability Badging).
            let src_handle = unsafe { (*regs).rbx as usize };
            let badge = unsafe { (*regs).rcx };
            unsafe {
                let proc = crate::scheduler::current_process();
                crate::ALLOCATOR.set_current_heap(&proc.heap as *const _);
                match proc.caps.mint_badge(src_handle, badge) {
                    Ok(new_handle) => {
                        com1.write_str("  [sys_mint_badge] OK, src=");
                        com1.write_hex64(src_handle as u64);
                        com1.write_str(" badge=0x");
                        com1.write_hex64(badge);
                        com1.write_str(" -> handle ");
                        com1.write_hex64(new_handle as u64);
                        com1.write_str("\n");
                        (*regs).rax = 0;
                        (*regs).rbx = new_handle as u64;
                    }
                    Err(crate::caps::CapError::InsufficientRights) => {
                        com1.write_str("  [sys_mint_badge] DENIED (insufficient rights)\n");
                        (*regs).rax = 1;
                    }
                    Err(crate::caps::CapError::InvalidHandle) => {
                        com1.write_str("  [sys_mint_badge] ERROR: invalid handle\n");
                        (*regs).rax = 2;
                    }
                }
                crate::ALLOCATOR.use_kernel_heap();
            }
        }
        21 => {
            // sys_revoke(handle=rbx) -> rax=status, rbx=revoked_count
            // المرحلة 18: سحب الصلاحيات الهرمي التلقائي (Cascading Revocation).
            let handle = unsafe { (*regs).rbx as usize };
            unsafe {
                let proc = crate::scheduler::current_process();
                if let Some(cap) = proc.caps.get_cap(handle) {
                    let root_cap_id = cap.cap_id();
                    let count = crate::scheduler::revoke_capability_descendants(root_cap_id);
                    com1.write_str("  [sys_revoke] OK, handle=");
                    com1.write_hex64(handle as u64);
                    com1.write_str(" cap_id=");
                    com1.write_hex64(root_cap_id);
                    com1.write_str(" revoked_count=");
                    com1.write_hex64(count as u64);
                    com1.write_str("\n");
                    (*regs).rax = 0;
                    (*regs).rbx = count as u64;
                } else {
                    com1.write_str("  [sys_revoke] ERROR: invalid handle\n");
                    (*regs).rax = 1;
                    (*regs).rbx = 0;
                }
                crate::ALLOCATOR.set_current_heap(&proc.heap as *const _);
            }
        }
        22 => {
            // sys_smp_ping() -> rax=status (1=OK), rbx=ipi_count
            // المرحلة 20: فحص واستدعاء النواة الثانوية Core 1 عبر IPI
            unsafe {
                if crate::smp::AP_ONLINE.load(core::sync::atomic::Ordering::SeqCst) {
                    crate::apic::send_ipi(1, 0x40);
                    for _ in 0..100_000 {
                        core::hint::spin_loop();
                    }
                    let count = crate::smp::AP_IPI_COUNT.load(core::sync::atomic::Ordering::SeqCst);
                    (*regs).rax = 1;
                    (*regs).rbx = count;
                } else {
                    (*regs).rax = 0;
                    (*regs).rbx = 0;
                }
            }
        }
        33 | 34 => {
            // sys_storage_read(lba=rbx, user_buf=r10/rcx, cap_handle=rdx) [33]
            // sys_storage_write(lba=rbx, user_buf=r10/rcx, cap_handle=rdx) [34]
            let lba = unsafe { (*regs).rbx };
            let user_ptr = unsafe { (*regs).rcx };
            let cap_handle = unsafe { (*regs).rdx as usize };
            let is_write = syscall_num == 34;

            let min_lba = if is_write { 18u64 } else { 2u64 };
            if lba < min_lba || lba >= 256 {
                unsafe {
                    (*regs).rax = (-1i64) as u64; // NOVA_ERR_INVALID_ARG
                }
            } else {
                unsafe {
                    let proc = crate::scheduler::current_process();
                    let req = if is_write {
                        crate::caps::Rights::WRITE
                    } else {
                        crate::caps::Rights::READ
                    };
                    let p4 = crate::paging::table_at(proc.page_table_phys);
                    match proc.caps.check(cap_handle, req) {
                        Ok(obj) if obj.as_storage_dev().is_some() => {
                            let mut sec = [0u8; 512];
                            if is_write {
                                match crate::paging::copy_from_user(p4, &mut sec, user_ptr) {
                                    Ok(()) => {
                                        let ok = crate::ata::write_sector(lba as u32, &sec);
                                        crate::ai_core::GLOBAL_AUDIT_PIPELINE.lock().log_decision(
                                            proc.pid,
                                            10,
                                            if ok { 1 } else { 2 },
                                            if ok { "STORAGE_WRITE_OK" } else { "STORAGE_WRITE_ERR" },
                                        );
                                        (*regs).rax = if ok { 0 } else { (-61i64) as u64 };
                                    }
                                    Err(err) => {
                                        crate::ai_core::GLOBAL_AUDIT_PIPELINE.lock().log_decision(
                                            proc.pid,
                                            80,
                                            2,
                                            "STORAGE_USERPTR_DENIED",
                                        );
                                        (*regs).rax = err as u64;
                                    }
                                }
                            } else if let Err(err) = crate::paging::validate_user_range(p4, user_ptr, 512, true) {
                                crate::ai_core::GLOBAL_AUDIT_PIPELINE.lock().log_decision(
                                    proc.pid,
                                    80,
                                    2,
                                    "STORAGE_USERPTR_DENIED",
                                );
                                (*regs).rax = err as u64;
                            } else if crate::ata::read_sector(lba as u32, &mut sec) {
                                (*regs).rax = match crate::paging::copy_to_user(p4, user_ptr, &sec) {
                                    Ok(()) => 0,
                                    Err(e) => e as u64,
                                };
                            } else {
                                (*regs).rax = (-61i64) as u64; // NOVA_ERR_IO_ERROR
                            }
                        }
                        _ => {
                            crate::ai_core::GLOBAL_AUDIT_PIPELINE.lock().log_decision(
                                proc.pid,
                                75,
                                2,
                                "STORAGE_CAP_DENIED",
                            );
                            (*regs).rax = (-2i64) as u64; // NOVA_ERR_NO_PERMISSION
                        }
                    }
                }
            }
        }
        35 => {
            // sys_net_packet_op(op=rbx: 0=Query, 1=Enable, 2=Disable, 3=PacketOp; cap_handle=r10)
            let op = unsafe { (*regs).rbx };
            let cap_handle = unsafe { (*regs).rcx as usize };
            if op == 0 {
                unsafe {
                    (*regs).rax = if crate::pci::is_network_active() { 1 } else { 0 };
                }
            } else {
                unsafe {
                    let proc = crate::scheduler::current_process();
                    let req = if op == 3 {
                        crate::caps::Rights::READ
                    } else {
                        crate::caps::Rights::WRITE
                    };
                    match proc.caps.check(cap_handle, req) {
                        Ok(obj) if obj.as_network_if().is_some() => match op {
                            1 => {
                                let ok = crate::pci::set_network_on_demand(true);
                                crate::ai_core::GLOBAL_AUDIT_PIPELINE.lock().log_decision(
                                    proc.pid,
                                    10,
                                    0,
                                    "NET_ON_DEMAND_ENABLED",
                                );
                                (*regs).rax = if ok { 0 } else { u64::MAX };
                            }
                            2 => {
                                let _ = crate::pci::set_network_on_demand(false);
                                crate::ai_core::GLOBAL_AUDIT_PIPELINE.lock().log_decision(
                                    proc.pid,
                                    0,
                                    0,
                                    "NET_ON_DEMAND_DISABLED",
                                );
                                (*regs).rax = 0;
                            }
                            3 => {
                                if crate::pci::is_network_active() {
                                    crate::pci::touch_network_activity(ticks());
                                    (*regs).rax = 0;
                                } else {
                                    (*regs).rax = u64::MAX;
                                }
                            }
                            _ => {
                                (*regs).rax = u64::MAX;
                            }
                        },
                        _ => {
                            (*regs).rax = u64::MAX;
                        }
                    }
                }
            }
        }
        _ => {
            com1.write_str("  [syscall] unknown number, ignoring\n");
        }
    }

    if let Some(pid) = crate::scheduler::current_pid() {
        let err = unsafe { (*regs).rax == u64::MAX };
        crate::ai_kernel::anomaly_core::record_syscall(pid, syscall_num, err);
    }
}

// نقطة دخول #PF مكتوبة يدوياً بلغة Assembly -- بدل extern "x86-interrupt"
// التي أثبتت تجريبياً (هنا، وسابقاً مع timer_handler) أنها تُنتج كوداً
// معطوباً على هذه السلسلة الأدواتية. الفرق عن timer_interrupt_stub:
// استثناءات مثل #PF تدفع "رمز خطأ" (Error Code) إضافياً على المكدس *قبل*
// إطار المقاطعة القياسي (RIP/CS/RFLAGS/RSP/SS) -- يجب قراءته يدوياً ثم
// إزالته صراحة (`add rsp, 8`) قبل `iretq`، وإلا فسيُفسَّر خطأً كجزء من
// إطار المقاطعة القياسي، محرِّفاً كل شيء بعده.
core::arch::global_asm!(
    ".global page_fault_stub",
    "page_fault_stub:",
    "push rax",
    "push rbx",
    "push rcx",
    "push rdx",
    "push rsi",
    "push rdi",
    "push rbp",
    "push r8",
    "push r9",
    "push r10",
    "push r11",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "mov ax, 0x10",
    "mov ds, ax",
    "mov es, ax",
    "mov rdi, rsp",
    "mov rsi, [rsp + 120]",
    "call page_fault_handler_rust",
    "test byte ptr [rsp + 136], 3",
    "jz 1f",
    "mov ax, 0x23",
    "mov ds, ax",
    "mov es, ax",
    "jmp 2f",
    "1:",
    "mov ax, 0x10",
    "mov ds, ax",
    "mov es, ax",
    "mov ss, ax",
    "2:",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop r11",
    "pop r10",
    "pop r9",
    "pop r8",
    "pop rbp",
    "pop rdi",
    "pop rsi",
    "pop rdx",
    "pop rcx",
    "pop rbx",
    "pop rax",
    "add rsp, 8", // إزالة رمز الخطأ نفسه قبل iretq
    "iretq",
);

extern "C" {
    fn page_fault_stub();
}

// نقطة دخول مقاطعة ما بين المعالجات (IPI - Vector 0x40) -- المرحلة 19
core::arch::global_asm!(
    ".global ipi_interrupt_stub",
    "ipi_interrupt_stub:",
    "push rax",
    "push rbx",
    "push rcx",
    "push rdx",
    "push rsi",
    "push rdi",
    "push rbp",
    "push r8",
    "push r9",
    "push r10",
    "push r11",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "call ipi_handler_rust",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop r11",
    "pop r10",
    "pop r9",
    "pop r8",
    "pop rbp",
    "pop rdi",
    "pop rsi",
    "pop rdx",
    "pop rcx",
    "pop rbx",
    "pop rax",
    "iretq",
);

extern "C" {
    fn ipi_interrupt_stub();
}

#[no_mangle]
extern "C" fn ipi_handler_rust() {
    unsafe {
        crate::smp::on_ipi_received();
        crate::apic::eoi();
    }
}

/// تحميل جدول واصفات المقاطعات IDT عبر lidt
pub unsafe fn load_idt() {
    let descriptor = IdtDescriptor {
        limit: (core::mem::size_of::<[IdtEntry; 256]>() - 1) as u16,
        base: &raw const IDT as u64,
    };
    core::arch::asm!("lidt [{}]", in(reg) &descriptor, options(readonly, nostack, preserves_flags));
}

/// يبني جدول IDT ويحمّله فعلياً عبر lidt. يجب استدعاؤها مرة واحدة فقط
/// عند الإقلاع، **قبل** أي محاولة لاحقة لتفعيل مقاطعات خارجية (sti).
///
/// # Safety
/// يكتب مباشرة في IDT العام (static mut) وينفّذ lidt -- يجب استدعاؤها
/// من سياق تنفيذ واحد فقط (لا تزامن)، ومرة واحدة حصراً.
pub unsafe fn init() {
    IDT[0].set_handler(crate::fault_handler::divide_error_stub as *const () as usize as u64);
    IDT[3].set_handler(breakpoint_stub as *const () as usize as u64);
    IDT[6].set_handler(crate::fault_handler::invalid_opcode_stub as *const () as usize as u64);
    IDT[8].set_handler(double_fault_stub as *const () as usize as u64);
    IDT[12].set_handler(crate::fault_handler::stack_segment_fault_stub as *const () as usize as u64);
    IDT[13].set_handler(general_protection_fault_stub as *const () as usize as u64);
    IDT[0x80].set_handler_user(syscall_stub as *const () as usize as u64);
    IDT[14].set_handler(page_fault_stub as *const () as usize as u64);
    IDT[32].set_handler(timer_interrupt_stub as *const () as usize as u64); // IRQ0 بعد remap PIC -- stub يدوي (انظر الشرح أعلاه)
    IDT[33].set_handler(keyboard_interrupt_stub as *const () as usize as u64); // IRQ1 (لوحة المفاتيح) -- المرحلة 9.2
    IDT[44].set_handler(mouse_interrupt_stub as *const () as usize as u64); // IRQ12 (الفأرة PS/2) -- المرحلة 30
    IDT[0x40].set_handler(ipi_interrupt_stub as *const () as usize as u64); // IPI Vector 0x40 -- المرحلة 19

    load_idt();
}

/// يُفعّل استقبال المقاطعات القابلة للتعطيل (Maskable) على مستوى المعالج.
/// يجب استدعاؤها فقط *بعد* init() و pic::remap_and_mask() بالكامل --
/// تفعيلها قبل ذلك يعني أن أول IRQ يصل سيُسبب Triple Fault فوري (تصادم
/// مع استثناءات المعالج الداخلية، انظر الشرح النظري أعلى الملف).
pub unsafe fn enable_interrupts() {
    core::arch::asm!("sti", options(nostack, preserves_flags));
}

pub unsafe fn disable_interrupts() {
    core::arch::asm!("cli", options(nostack, preserves_flags));
}
