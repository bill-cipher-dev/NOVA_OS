#![allow(dead_code)]

// NOVA_OS - core/src/apic.rs
//
// المرحلة التاسعة عشرة (Phase 19):
// Local APIC (Advanced Programmable Interrupt Controller) Driver
// إدارة وتحكم بالمقاطعات العتادية، وإرسال إشارات INIT و Startup IPI (SIPI)
// ومقاطعات ما بين المعالجات (Inter-Processor Interrupts - IPI).

pub const APIC_BASE_PHYS: u64 = 0xFEE0_0000;

pub const REG_APIC_ID: u32    = 0x0020;
pub const REG_APIC_VER: u32   = 0x0030;
pub const REG_TPR: u32        = 0x0080;
pub const REG_EOI: u32        = 0x00B0;
pub const REG_LDR: u32        = 0x00D0;
pub const REG_DFR: u32        = 0x00E0;
pub const REG_SVR: u32        = 0x00F0;
pub const REG_ESR: u32        = 0x0280;
pub const REG_ICR_LOW: u32    = 0x0300;
pub const REG_ICR_HIGH: u32   = 0x0310;
pub const REG_LVT_TIMER: u32  = 0x0320;
pub const REG_LVT_LINT0: u32  = 0x0350;
pub const REG_LVT_LINT1: u32  = 0x0360;
pub const REG_LVT_ERROR: u32  = 0x0370;

pub const IA32_APIC_BASE_MSR: u32 = 0x1B;

/// قراءة سجل Local APIC عبر MMIO
pub unsafe fn read_reg(offset: u32) -> u32 {
    let ptr = (APIC_BASE_PHYS + offset as u64) as *const u32;
    core::ptr::read_volatile(ptr)
}

/// كتابة قيمة في سجل Local APIC عبر MMIO
pub unsafe fn write_reg(offset: u32, val: u32) {
    let ptr = (APIC_BASE_PHYS + offset as u64) as *mut u32;
    core::ptr::write_volatile(ptr, val);
}

/// تهيئة وتفعيل Local APIC للنواة الجارية
pub unsafe fn init_local_apic() {
    // 1. تفعيل APIC عالمياً عبر مسجل MSR 0x1B
    let apic_base_msr = crate::syscall_msr::rdmsr(IA32_APIC_BASE_MSR);
    crate::syscall_msr::wrmsr(IA32_APIC_BASE_MSR, apic_base_msr | (1 << 11));

    // 2. تصفير سجل أولوية المهام TPR لقبول كافة المقاطعات
    write_reg(REG_TPR, 0);

    // 3. تفعيل APIC برمجياً وتحديد متجهة المقاطعات العشوائية (Spurious Vector = 0xFF)
    // Bit 8 = 1 (APIC Software Enable), Bits 0..7 = 0xFF
    write_reg(REG_SVR, 0x1FF);

    // 4. تصفير سجل الأخطاء
    write_reg(REG_ESR, 0);

    // 5. إرسال EOI في حال وجود أي مقاطعة عالقة
    write_reg(REG_EOI, 0);
}

/// قراءة معرف Local APIC ID للنواة الحالية
pub unsafe fn lapic_id() -> u8 {
    ((read_reg(REG_APIC_ID) >> 24) & 0xFF) as u8
}

/// قراءة إصدار Local APIC
pub unsafe fn lapic_version() -> u32 {
    read_reg(REG_APIC_VER)
}

/// إرسال إشعار إنهاء المقاطعة (End of Interrupt)
pub unsafe fn eoi() {
    write_reg(REG_EOI, 0);
}

/// انتظار اكتمال إرسال الأمر عبر سجل ICR
unsafe fn wait_icr_idle() {
    while (read_reg(REG_ICR_LOW) & (1 << 12)) != 0 {
        core::hint::spin_loop();
    }
}

/// إرسال إشارة INIT IPI إلى نواة محددة
pub unsafe fn send_init_ipi(dest_apic_id: u8) {
    write_reg(REG_ICR_HIGH, (dest_apic_id as u32) << 24);
    // Delivery Mode = 101b (INIT), Assert = 1 (bit 14), Edge triggered = 0
    write_reg(REG_ICR_LOW, 0x0000_4500);
    wait_icr_idle();
}

/// إرسال إشارة Startup IPI (SIPI) مع تحديد رقم صفحة الـ Trampoline
pub unsafe fn send_sipi(dest_apic_id: u8, vector_page: u8) {
    write_reg(REG_ICR_HIGH, (dest_apic_id as u32) << 24);
    // Delivery Mode = 110b (Startup), Assert = 1 (bit 14), Vector = vector_page
    write_reg(REG_ICR_LOW, 0x0000_4600 | (vector_page as u32));
    wait_icr_idle();
}

/// إرسال مقاطعة عتادية مباشرة بين المعالجات (Inter-Processor Interrupt)
pub unsafe fn send_ipi(dest_apic_id: u8, vector: u8) {
    write_reg(REG_ICR_HIGH, (dest_apic_id as u32) << 24);
    // Delivery Mode = 000b (Fixed), Assert = 1 (bit 14), Vector = vector
    write_reg(REG_ICR_LOW, 0x0000_4000 | (vector as u32));
    wait_icr_idle();
}
