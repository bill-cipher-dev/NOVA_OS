// NOVA_OS - core/src/syscall_msr.rs
//
// المرحلة الخامسة عشرة (Phase 15):
// استدعاءات النظام السريعة العتادية عبر تعليمات SYSCALL/SYSRETQ ومسجلات MSR و SWAPGS.
// توفير انتقال فائق السرعة بين Ring 3 و Ring 0 دون المرور عبر بوابة مقاطعات IDT.

use core::arch::asm;

pub const IA32_EFER: u32 = 0xC000_0080;
pub const IA32_STAR: u32 = 0xC000_0081;
pub const IA32_LSTAR: u32 = 0xC000_0082;
pub const IA32_FMASK: u32 = 0xC000_0084;
pub const IA32_KERNEL_GS_BASE: u32 = 0xC000_0102;

/// بنية المتغيرات الخاصة بالمعالج لمكدس النواة (Per-CPU / Per-Core State).
#[repr(C, align(16))]
pub struct CpuLocal {
    pub kernel_rsp: u64,
    pub user_rsp: u64,
}

pub static mut CPU_LOCAL: CpuLocal = CpuLocal {
    kernel_rsp: 0,
    user_rsp: 0,
};

/// قراءة مسجل MSR عتادي
pub unsafe fn rdmsr(msr: u32) -> u64 {
    let low: u32;
    let high: u32;
    asm!(
        "rdmsr",
        in("ecx") msr,
        out("eax") low,
        out("edx") high,
        options(nomem, nostack)
    );
    ((high as u64) << 32) | (low as u64)
}

/// كتابة مسجل MSR عتادي
pub unsafe fn wrmsr(msr: u32, val: u64) {
    let low = val as u32;
    let high = (val >> 32) as u32;
    asm!(
        "wrmsr",
        in("ecx") msr,
        in("eax") low,
        in("edx") high,
        options(nomem, nostack)
    );
}

// روتين الدخول العتادي فائق السرعة fast_syscall_stub
core::arch::global_asm!(
    ".global fast_syscall_stub",
    "fast_syscall_stub:",
    // 1. تبديل قاعدة مقطع GS للوصول إلى CPU_LOCAL
    "swapgs",
    // 2. حفظ مكدس المستخدم في user_rsp
    "mov gs:[8], rsp",
    // 3. التبديل إلى قمة مكدس النواة
    "mov rsp, gs:[0]",
    // 4. حفظ سياق العودة لـ sysretq على مكدس النواة (RSP ثم RFLAGS ثم RIP)
    "push qword ptr gs:[8]",  // user RSP
    // استعادة GS فوراً: بهذا تكون IA32_KERNEL_GS_BASE دائماً = &CPU_LOCAL
    // حتى لو قطعت المقاطعة أو خرجت العملية عبر sys_exit دون الوصول لنهاية الروتين!
    "swapgs",
    "push r11",               // user RFLAGS (حفظه المعالج عتادياً في r11)
    "push rcx",               // user RIP (حفظه المعالج عتادياً في rcx)
    // 5. حفظ السجلات وفق تخطيط SyscallRegs تماماً
    "push rax",
    "push rbx",
    "push r10",               // خانة rcx في SyscallRegs تأخذ وسيط r10 من المستخدم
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
    // 6. تحميل قطاعات بيانات النواة واستدعاء المعالج المنطقي
    "mov ax, 0x10",
    "mov ds, ax",
    "mov es, ax",
    "mov rdi, rsp",
    "call syscall_handler_rust",
    // 7. إعادة تحميل قطاعات المستخدم
    "mov ax, 0x23",
    "mov ds, ax",
    "mov es, ax",
    // 8. استعادة السجلات المحفوظة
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
    "pop rcx",               // إهمال الخانة الوسيطة
    "pop rbx",
    "pop rax",               // ناتج الاستدعاء في rax
    // 9. استعادة سياق العودة لـ sysretq
    "pop rcx",               // استعادة user RIP إلى rcx
    "pop r11",               // استعادة user RFLAGS إلى r11
    "pop rsp",               // استعادة user RSP
    // 10. العودة الفورية لمساحة المستخدم (GS سليم مسبقاً)
    "sysretq",
);

extern "C" {
    pub fn fast_syscall_stub();
}

/// تهيئة مسجلات التحكم الخاصة بالمعالج MSRs لتفعيل SYSCALL/SYSRETQ
pub unsafe fn init_fast_syscalls() {
    // مكدس النواة الافتراضي لكل عملية يقع عند STACK_VIRT_BASE + 16KB
    CPU_LOCAL.kernel_rsp = crate::paging::STACK_VIRT_BASE + crate::process::STACK_SIZE as u64;
    CPU_LOCAL.user_rsp = 0;

    // 1. تفعيل SCE (System Call Extension) في IA32_EFER
    let efer = rdmsr(IA32_EFER);
    wrmsr(IA32_EFER, efer | 1);

    // 2. ضبط محددات المقاطع في IA32_STAR:
    // [47:32] = 0x0008 (Kernel CS = 0x08, Kernel SS = 0x10)
    // [63:48] = 0x0018 (User SS = 0x20|3 = 0x23, User CS = 0x28|3 = 0x2B)
    let star: u64 = (0x0018u64 << 48) | (0x0008u64 << 32);
    wrmsr(IA32_STAR, star);

    // 3. ضبط نقطة دخول الاستدعاء السريع في IA32_LSTAR
    wrmsr(IA32_LSTAR, fast_syscall_stub as *const () as u64);

    // 4. ضبط قناع الأعلام في IA32_FMASK: حجب IF (0x200) و DF (0x400) و TF (0x100)
    wrmsr(IA32_FMASK, 0x700);

    // 5. ضبط عنوان CPU_LOCAL في IA32_KERNEL_GS_BASE
    wrmsr(IA32_KERNEL_GS_BASE, &raw const CPU_LOCAL as u64);
}
