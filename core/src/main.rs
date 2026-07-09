// NOVA_OS - core/src/main.rs
//
// هذا هو "بذرة" النواة المصغرة الموصوفة في SUPER_NOVA_ARCH.md.
// في هذه المرحلة (Phase 1) الهدف الوحيد هو: إثبات أن سلسلة الإقلاع الكاملة
// تعمل فعليًا (GRUB -> Multiboot2 -> entry.asm -> kernel_main) وأن النواة
// قادرة على الكتابة إلى الشاشة ومنفذ Serial دون الاعتماد على أي نظام تشغيل مضيف.
//
// لا يوجد هنا بعد: إدارة ذاكرة حقيقية، IPC، AI kernel، أو Capabilities.
// هذه ستُبنى تباعًا فوق هذا الأساس في المراحل القادمة، كل واحدة في وحدتها
// الخاصة (caps/, ipc/, ai_kernel/) تمامًا كما في مخطط SUPER_NOVA_ARCH.md.

#![no_std]
#![no_main]

use core::panic::PanicInfo;

mod vga;
mod serial;

/// magic number الذي يضعه أي bootloader متوافق مع Multiboot2 في EAX
/// عند تسليم التحكم للنواة. التحقق منه هو أول "بوابة ثقة" حقيقية،
/// وسيُستبدل لاحقًا بفحوصات bsot/integrity الكاملة (SHA-256 + توقيع رقمي).
const MULTIBOOT2_MAGIC: u32 = 0x36d76289;

/// نقطة الدخول التي يستدعيها entry.asm مباشرة.
/// # Safety
/// يُستدعى مرة واحدة فقط من entry.asm بعد تهيئة المكدس، ولا يُفترض أن يُستدعى
/// من أي مكان آخر.
#[no_mangle]
pub extern "C" fn kernel_main(magic: u32, mboot_info_addr: u32) -> ! {
    let mut vga = vga::Writer::new();
    let mut com1 = serial::Serial::new();

    com1.write_str("[NOVA_OS] BSOT handoff received.\n");

    if magic != MULTIBOOT2_MAGIC {
        // لاحقًا: هذا يجب أن يُسلَّم لمحرك سياسات BSOT (evaluator.rs) بدل
        // التوقف المباشر، بحيث يقرر النظام: إيقاف كامل، إقلاع مقيد، أو استرداد.
        vga.write_str("NOVA_OS: FATAL - invalid Multiboot2 magic. Halting.");
        com1.write_str("[NOVA_OS] FATAL: bad multiboot2 magic, halting.\n");
        halt_loop();
    }

    vga.clear_screen();
    vga.write_str("NOVA_OS microkernel -- Phase 2 boot successful.\n");
    vga.write_str("Long Mode (x86_64) active. Multiboot2 handoff verified.\n");

    com1.write_str("[NOVA_OS] Kernel initialized in 64-bit Long Mode.\n");
    com1.write_str("[NOVA_OS] sizeof(usize) = ");
    com1.write_str(if core::mem::size_of::<usize>() == 8 { "8 (confirmed 64-bit)\n" } else { "NOT 8 -- something is wrong!\n" });
    com1.write_str("[NOVA_OS] mboot_info @ 0x");
    com1.write_hex(mboot_info_addr);
    com1.write_str("\n[NOVA_OS] Entering idle loop (no scheduler yet).\n");

    halt_loop();
}

fn halt_loop() -> ! {
    loop {
        unsafe {
            core::arch::asm!("hlt");
        }
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    let mut com1 = serial::Serial::new();
    com1.write_str("[NOVA_OS] KERNEL PANIC: ");
    if let Some(location) = info.location() {
        com1.write_str(location.file());
    }
    com1.write_str("\n");
    halt_loop();
}
