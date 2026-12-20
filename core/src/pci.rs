// NOVA_OS - core/src/pci.rs
// Phase 27: PCI Bus Enumerator & Device Discovery
//
// يوفر هذا الملف سائق استكشاف ناقل PCI وقراءة سجلات التكوين (Configuration Space)
// عبر منافذ I/O القياسية (0xCF8 / 0xCFC) لاكتشاف بطاقة الشبكة Intel 82540EM (e1000).

#![allow(dead_code)]

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub static NET_ON_DEMAND_ENABLED: AtomicBool = AtomicBool::new(false);
pub static NET_LAST_ACTIVE_TICK: AtomicU64 = AtomicU64::new(0);
pub const NET_IDLE_TIMEOUT_TICKS: u64 = 1000;

const PCI_CONFIG_ADDRESS: u16 = 0xCF8;
const PCI_CONFIG_DATA: u16 = 0xCFC;

#[derive(Copy, Clone, Debug)]
pub struct PciDevice {
    pub bus: u8,
    pub slot: u8,
    pub func: u8,
    pub vendor_id: u16,
    pub device_id: u16,
    pub command: u16,
    pub status: u16,
    pub class_code: u8,
    pub subclass: u8,
    pub prog_if: u8,
    pub header_type: u8,
    pub bar0: u32,
    pub bar1: u32,
    pub irq_line: u8,
}

impl PciDevice {
    pub const fn empty() -> Self {
        Self {
            bus: 0,
            slot: 0,
            func: 0,
            vendor_id: 0,
            device_id: 0,
            command: 0,
            status: 0,
            class_code: 0,
            subclass: 0,
            prog_if: 0,
            header_type: 0,
            bar0: 0,
            bar1: 0,
            irq_line: 0,
        }
    }

    /// هل هذا الجهاز هو بطاقة شبكة إيثرنت Intel Gigabit e1000؟
    pub fn is_intel_e1000(&self) -> bool {
        self.vendor_id == 0x8086 && (self.device_id == 0x100E || self.device_id == 0x1004 || self.device_id == 0x100F)
    }

    pub fn is_ac97_audio(&self) -> bool {
        self.class_code == 0x04 && self.subclass == 0x01
    }

    pub fn is_hda_audio(&self) -> bool {
        self.class_code == 0x04 && self.subclass == 0x03
    }

    pub fn is_audio_device(&self) -> bool {
        self.class_code == 0x04 && (self.subclass == 0x01 || self.subclass == 0x03 || self.subclass == 0x00)
    }

    pub fn is_wifi_controller(&self) -> bool {
        (self.class_code == 0x02 && self.subclass == 0x80)
            || (self.class_code == 0x0D && self.subclass == 0x20)
    }

    pub fn is_bluetooth_controller(&self) -> bool {
        self.class_code == 0x0D && self.subclass == 0x11
    }

    pub fn is_usb_controller(&self) -> bool {
        self.class_code == 0x0C && self.subclass == 0x03
    }

    /// تفعيل وضع Bus Mastering وذاكرة MMIO للجهاز
    pub fn enable_bus_mastering(&self) {
        let cmd = pci_read_config_word(self.bus, self.slot, self.func, 0x04);
        // Bit 0: I/O Space, Bit 1: Memory Space, Bit 2: Bus Master
        pci_write_config_word(self.bus, self.slot, self.func, 0x04, cmd | 0x0007);
    }

    pub fn disable_bus_mastering(&self) {
        let cmd = pci_read_config_word(self.bus, self.slot, self.func, 0x04);
        pci_write_config_word(self.bus, self.slot, self.func, 0x04, cmd & !0x0004);
    }
}

pub fn is_network_active() -> bool {
    NET_ON_DEMAND_ENABLED.load(Ordering::Acquire)
}

pub fn is_bus_mastering_enabled() -> bool {
    if let Some(dev) = find_intel_e1000() {
        let cmd = pci_read_config_word(dev.bus, dev.slot, dev.func, 0x04);
        (cmd & 0x0004) != 0
    } else {
        false
    }
}

pub fn touch_network_activity(tick: u64) {
    NET_LAST_ACTIVE_TICK.store(tick, Ordering::Release);
}

pub fn set_network_on_demand(enable: bool) -> bool {
    let prev = NET_ON_DEMAND_ENABLED.load(Ordering::Acquire);
    if let Some(dev) = find_intel_e1000() {
        if enable {
            dev.enable_bus_mastering();
            NET_LAST_ACTIVE_TICK.store(crate::idt::ticks(), Ordering::Release);
        } else {
            dev.disable_bus_mastering();
        }
        NET_ON_DEMAND_ENABLED.store(enable, Ordering::Release);
        if prev != enable {
            crate::ai_core::GLOBAL_AUDIT_PIPELINE.lock().log_decision(
                204,
                if enable { 10 } else { 0 },
                if enable { 1 } else { 0 },
                if enable { "NET_WAKE_ON_DEMAND" } else { "NET_LOCKED_DORMANT" },
            );
        }
        true
    } else {
        NET_ON_DEMAND_ENABLED.store(false, Ordering::Release);
        false
    }
}

pub fn check_idle_auto_disable(now_tick: u64) -> bool {
    if !is_network_active() {
        return false;
    }
    let last = NET_LAST_ACTIVE_TICK.load(Ordering::Acquire);
    if now_tick.saturating_sub(last) >= NET_IDLE_TIMEOUT_TICKS {
        let _ = set_network_on_demand(false);
        crate::ai_core::GLOBAL_AUDIT_PIPELINE.lock().log_decision(
            204,
            0,
            0,
            "NET_AUTO_DISABLED_IDLE",
        );
        true
    } else {
        false
    }
}

pub unsafe fn inl(port: u16) -> u32 {
    let value: u32;
    core::arch::asm!("in eax, dx", out("eax") value, in("dx") port, options(nomem, nostack));
    value
}

pub unsafe fn outl(port: u16, value: u32) {
    core::arch::asm!("out dx, eax", in("dx") port, in("eax") value, options(nomem, nostack));
}

/// قراءة سجل تكوين 32-بت
pub fn pci_read_config_dword(bus: u8, slot: u8, func: u8, offset: u8) -> u32 {
    let address = (1u32 << 31)
        | ((bus as u32) << 16)
        | ((slot as u32) << 11)
        | ((func as u32) << 8)
        | ((offset as u32) & 0xFC);

    unsafe {
        outl(PCI_CONFIG_ADDRESS, address);
        inl(PCI_CONFIG_DATA)
    }
}

/// كتابة سجل تكوين 32-بت
pub fn pci_write_config_dword(bus: u8, slot: u8, func: u8, offset: u8, value: u32) {
    let address = (1u32 << 31)
        | ((bus as u32) << 16)
        | ((slot as u32) << 11)
        | ((func as u32) << 8)
        | ((offset as u32) & 0xFC);

    unsafe {
        outl(PCI_CONFIG_ADDRESS, address);
        outl(PCI_CONFIG_DATA, value);
    }
}

/// قراءة سجل تكوين 16-بت
pub fn pci_read_config_word(bus: u8, slot: u8, func: u8, offset: u8) -> u16 {
    let dword = pci_read_config_dword(bus, slot, func, offset);
    ((dword >> ((offset & 2) * 8)) & 0xFFFF) as u16
}

/// كتابة سجل تكوين 16-بت
pub fn pci_write_config_word(bus: u8, slot: u8, func: u8, offset: u8, value: u16) {
    let shift = (offset & 2) * 8;
    let mask = !(0xFFFFu32 << shift);
    let current = pci_read_config_dword(bus, slot, func, offset);
    let new_val = (current & mask) | ((value as u32) << shift);
    pci_write_config_dword(bus, slot, func, offset, new_val);
}

/// قراءة سجل تكوين 8-بت
pub fn pci_read_config_byte(bus: u8, slot: u8, func: u8, offset: u8) -> u8 {
    let dword = pci_read_config_dword(bus, slot, func, offset);
    ((dword >> ((offset & 3) * 8)) & 0xFF) as u8
}

/// فحص جهاز PCI محدد وإرجاع معلوماته إذا كان موجوداً
pub fn pci_probe_device(bus: u8, slot: u8, func: u8) -> Option<PciDevice> {
    let vendor_id = pci_read_config_word(bus, slot, func, 0x00);
    if vendor_id == 0xFFFF || vendor_id == 0x0000 {
        return None;
    }

    let device_id = pci_read_config_word(bus, slot, func, 0x02);
    let command = pci_read_config_word(bus, slot, func, 0x04);
    let status = pci_read_config_word(bus, slot, func, 0x06);
    let rev_prog = pci_read_config_word(bus, slot, func, 0x08);
    let class_sub = pci_read_config_word(bus, slot, func, 0x0A);
    let header_type = pci_read_config_byte(bus, slot, func, 0x0E);
    let bar0 = pci_read_config_dword(bus, slot, func, 0x10);
    let bar1 = pci_read_config_dword(bus, slot, func, 0x14);
    let irq_line = pci_read_config_byte(bus, slot, func, 0x3C);

    Some(PciDevice {
        bus,
        slot,
        func,
        vendor_id,
        device_id,
        command,
        status,
        class_code: (class_sub >> 8) as u8,
        subclass: (class_sub & 0xFF) as u8,
        prog_if: (rev_prog >> 8) as u8,
        header_type,
        bar0,
        bar1,
        irq_line,
    })
}

/// مسح الناقلات واكتشاف الأجهزة المتصلة
pub fn scan_pci_bus() -> (usize, [PciDevice; 16]) {
    let mut devices = [PciDevice::empty(); 16];
    let mut count = 0;

    for bus in 0..=4 {
        for slot in 0..32 {
            if let Some(dev) = pci_probe_device(bus, slot, 0) {
                if count < 16 {
                    devices[count] = dev;
                    count += 1;
                }

                // فحص الوظائف المتعددة إذا كان header_type يدعمها
                if (dev.header_type & 0x80) != 0 {
                    for func in 1..8 {
                        if let Some(f_dev) = pci_probe_device(bus, slot, func) {
                            if count < 16 {
                                devices[count] = f_dev;
                                count += 1;
                            }
                        }
                    }
                }
            }
        }
    }

    (count, devices)
}

/// البحث السريع عن بطاقة Intel e1000
pub fn find_intel_e1000() -> Option<PciDevice> {
    for bus in 0..=4 {
        for slot in 0..32 {
            for func in 0..8 {
                if let Some(dev) = pci_probe_device(bus, slot, func) {
                    if dev.is_intel_e1000() {
                        return Some(dev);
                    }
                }
            }
        }
    }
    None
}

pub fn find_pci_matching<F: Fn(&PciDevice) -> bool>(pred: F) -> Option<PciDevice> {
    for bus in 0..=8 {
        for slot in 0..32 {
            for func in 0..8 {
                if let Some(dev) = pci_probe_device(bus, slot, func) {
                    if pred(&dev) {
                        return Some(dev);
                    }
                }
            }
        }
    }
    None
}
