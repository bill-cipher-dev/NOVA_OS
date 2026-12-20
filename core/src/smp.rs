#![allow(dead_code)]

// NOVA_OS - core/src/smp.rs
//
// المرحلة التاسعة عشرة (Phase 19):
// Symmetric Multiprocessing (SMP) & Application Processor (AP) Bootstrapping
// بروتوكول إقلاع الأنوية الثانوية وتزامن المعالجات.

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub const AP_TRAMPOLINE_PHYS: u64 = 0x8000;

pub const AP_TRAMPOLINE_BYTES: [u8; 206] = [
    0xFA, 0xFC, 0x31, 0xC0, 0x8E, 0xD8, 0x8E, 0xC0, 0x8E, 0xD0, 0x0F, 0x01,
    0x16, 0xC8, 0x80, 0x0F, 0x20, 0xC0, 0x66, 0x83, 0xC8, 0x01, 0x0F, 0x22,
    0xC0, 0xEA, 0x1E, 0x80, 0x08, 0x00, 0x66, 0xB8, 0x10, 0x00, 0x8E, 0xD8,
    0x8E, 0xC0, 0x8E, 0xD0, 0x0F, 0x20, 0xE0, 0x83, 0xC8, 0x20, 0x0F, 0x22,
    0xE0, 0xA1, 0x80, 0x80, 0x00, 0x00, 0x0F, 0x22, 0xD8, 0xB9, 0x80, 0x00,
    0x00, 0xC0, 0x0F, 0x32, 0x0D, 0x00, 0x09, 0x00, 0x00, 0x0F, 0x30, 0x0F,
    0x20, 0xC0, 0x0D, 0x00, 0x00, 0x00, 0x80, 0x0F, 0x22, 0xC0, 0xEA, 0x59,
    0x80, 0x00, 0x00, 0x18, 0x00, 0x66, 0xB8, 0x20, 0x00, 0x8E, 0xD8, 0x8E,
    0xC0, 0x8E, 0xD0, 0x8E, 0xE0, 0x8E, 0xE8, 0x48, 0x8B, 0x24, 0x25, 0x88,
    0x80, 0x00, 0x00, 0x48, 0x8B, 0x04, 0x25, 0x90, 0x80, 0x00, 0x00, 0xFF,
    0xD0, 0xF4, 0xEB, 0xFD, 0x90, 0x90, 0x90, 0x90, 0x00, 0x00, 0x00, 0x00,
    0x90, 0x90, 0x90, 0x90, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x90, 0x90, 0x90, 0x90,
    0x90, 0x90, 0x90, 0x90, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0xFF, 0xFF, 0x00, 0x00, 0x00, 0x9A, 0xCF, 0x00, 0xFF, 0xFF, 0x00, 0x00,
    0x00, 0x92, 0xCF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x98, 0x20, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x92, 0x00, 0x00, 0x27, 0x00, 0xA0, 0x80,
    0x00, 0x00,
];

// مكدس خاص بالنواة الثانوية (16KB)
#[repr(align(16))]
pub struct ApStack(pub [u8; 16384]);
pub static mut AP_STACK: ApStack = ApStack([0; 16384]);

pub static AP_ONLINE: AtomicBool = AtomicBool::new(false);
pub static AP_IPI_COUNT: AtomicU64 = AtomicU64::new(0);

/// تجهيز كود الإقلاع Trampoline في الذاكرة المنخفضة
pub unsafe fn prepare_trampoline(cr3: u32, stack_top: u64, entry_fn: u64) {
    let dest = AP_TRAMPOLINE_PHYS as *mut u8;
    for (i, byte) in AP_TRAMPOLINE_BYTES.iter().enumerate() {
        dest.add(i).write(*byte);
    }
    // كتابة cr3 عند الإزاحة 0x80 (128)
    let cr3_ptr = (AP_TRAMPOLINE_PHYS + 0x80) as *mut u32;
    cr3_ptr.write(cr3);
    // كتابة stack_top عند الإزاحة 0x88 (136)
    let stack_ptr = (AP_TRAMPOLINE_PHYS + 0x88) as *mut u64;
    stack_ptr.write(stack_top);
    // كتابة entry_fn عند الإزاحة 0x90 (144)
    let entry_ptr = (AP_TRAMPOLINE_PHYS + 0x90) as *mut u64;
    entry_ptr.write(entry_fn);
}

/// إقلاع النواة الثانوية عبر بروتوكول INIT-SIPI
pub unsafe fn boot_ap(apic_id: u8, cr3: u32) -> bool {
    let stack_top = (&raw const AP_STACK.0 as u64) + 16384;
    prepare_trampoline(cr3, stack_top, ap_main as *const () as usize as u64);

    AP_ONLINE.store(false, Ordering::SeqCst);

    // 1. إرسال INIT IPI
    crate::apic::send_init_ipi(apic_id);
    // تأخير ~10ms
    delay_spin(100_000);

    // 2. إرسال Startup IPI (SIPI) - متجه 0x08 يشير لـ 0x8000
    crate::apic::send_sipi(apic_id, 0x08);
    delay_spin(50_000);

    // إذا لم تستيقظ النواة، إرسال SIPI ثانية وفق معيار Intel MP
    if !AP_ONLINE.load(Ordering::SeqCst) {
        crate::apic::send_sipi(apic_id, 0x08);
        delay_spin(100_000);
    }

    // انتظار استيقاظ النواة
    for _ in 0..1_000_000 {
        if AP_ONLINE.load(Ordering::SeqCst) {
            return true;
        }
        core::hint::spin_loop();
    }
    false
}

fn delay_spin(count: usize) {
    for _ in 0..count {
        core::hint::spin_loop();
    }
}

/// نقطة دخول كود Rust للنواة الثانوية بعد انتقالها إلى 64-بت Long Mode
#[no_mangle]
pub extern "C" fn ap_main() -> ! {
    unsafe {
        // 0. تحميل جدول واصفات المقاطع GDT الخاص بالنواة وضبط CS=0x08
        crate::gdt::load_kernel_gdt();

        // 1. تحميل جدول واصفات المقاطعات IDT
        crate::idt::load_idt();

        // 2. تهيئة وتفعيل Local APIC الخاص بهذه النواة
        crate::apic::init_local_apic();

        // 3. تفعيل المقاطعات لاستقبال IPI
        crate::idt::enable_interrupts();

        // 4. إشعار النواة الأساسية بأن النواة الثانوية تعمل بنجاح
        AP_ONLINE.store(true, Ordering::SeqCst);
    }

    // البقاء في حلقة انتظار للمقاطعات
    loop {
        unsafe {
            core::arch::asm!("hlt");
        }
    }
}

/// يُستدعى من معالج المقاطعة في idt.rs عند وصول IPI
pub fn on_ipi_received() {
    let count = AP_IPI_COUNT.fetch_add(1, Ordering::SeqCst) + 1;
    let mut com1 = crate::serial::Serial::new();
    com1.write_str("    [AP 1] IPI received! Vector=0x40 handled, EOI sent. Total IPIs=");
    com1.write_byte_digit(count as u32);
    com1.write_str("\n");
}
