// NOVA_OS - core/src/power.rs
// Real ACPI RSDP / RSDT / FADT / DSDT & CMOS/PM Power & Battery Probing

#![allow(dead_code)]

use crate::spinlock::Spinlock;

#[derive(Copy, Clone, Debug)]
pub struct PowerStatus {
    pub acpi_found: bool,
    pub rsdp_rev: u8,
    pub pm_profile: u8,
    pub pm1a_evt_blk: u32,
    pub pm1a_cnt_blk: u32,
    pub pm1_sts: u16,
    pub dsdt_bytes: u32,
    pub has_battery: bool,
    pub has_ac_adapter: bool,
    pub ac_online: bool,
    pub battery_pct: u8,
    pub cmos_vrt_ok: bool,
}

impl PowerStatus {
    pub const fn empty() -> Self {
        Self {
            acpi_found: false,
            rsdp_rev: 0,
            pm_profile: 0,
            pm1a_evt_blk: 0,
            pm1a_cnt_blk: 0,
            pm1_sts: 0,
            dsdt_bytes: 0,
            has_battery: false,
            has_ac_adapter: false,
            ac_online: true,
            battery_pct: 0,
            cmos_vrt_ok: false,
        }
    }
}

pub static GLOBAL_POWER_STATUS: Spinlock<PowerStatus> = Spinlock::new(PowerStatus::empty());

#[inline(always)]
unsafe fn inb(port: u16) -> u8 {
    let val: u8;
    core::arch::asm!("in al, dx", out("al") val, in("dx") port, options(nomem, nostack));
    val
}

#[inline(always)]
unsafe fn outb(port: u16, val: u8) {
    core::arch::asm!("out dx, al", in("dx") port, in("al") val, options(nomem, nostack));
}

#[inline(always)]
unsafe fn inw(port: u16) -> u16 {
    let val: u16;
    core::arch::asm!("in ax, dx", out("ax") val, in("dx") port, options(nomem, nostack));
    val
}

fn valid_phys_range(addr: u64, len: usize) -> bool {
    addr >= 0x1000 && addr.saturating_add(len as u64) < 0x1_0000_0000
}

unsafe fn checksum_ok(addr: u64, len: usize) -> bool {
    if !valid_phys_range(addr, len) || len == 0 || len > 0x10_0000 {
        return false;
    }
    let slice = core::slice::from_raw_parts(addr as *const u8, len);
    let mut sum: u8 = 0;
    for &b in slice {
        sum = sum.wrapping_add(b);
    }
    sum == 0
}

#[inline(always)]
unsafe fn read_u32_unaligned(addr: u64) -> u32 {
    core::ptr::read_unaligned(addr as *const u32)
}

unsafe fn find_rsdp_bios() -> Option<u64> {
    let mut a = 0xE0000u64;
    while a < 0x100000 {
        let sig = core::slice::from_raw_parts(a as *const u8, 8);
        if sig == b"RSD PTR " && checksum_ok(a, 20) {
            return Some(a);
        }
        a += 16;
    }
    None
}

unsafe fn bytes_contains(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

unsafe fn probe_cmos_vrt() -> bool {
    outb(0x70, 0x0D);
    let reg_d = inb(0x71);
    (reg_d & 0x80) != 0
}

pub unsafe fn probe_acpi_power(mboot_addr: u64) -> PowerStatus {
    let mut st = PowerStatus::empty();
    st.cmos_vrt_ok = probe_cmos_vrt();

    let rsdp_addr = match crate::multiboot::read_acpi_rsdp(mboot_addr) {
        Some(a) => Some(a),
        None => find_rsdp_bios(),
    };

    let Some(rsdp) = rsdp_addr else {
        *GLOBAL_POWER_STATUS.lock() = st;
        return st;
    };

    if !valid_phys_range(rsdp, 20) {
        *GLOBAL_POWER_STATUS.lock() = st;
        return st;
    }

    let sig = core::slice::from_raw_parts(rsdp as *const u8, 8);
    if sig != b"RSD PTR " || !checksum_ok(rsdp, 20) {
        *GLOBAL_POWER_STATUS.lock() = st;
        return st;
    }

    st.acpi_found = true;
    st.rsdp_rev = core::ptr::read_unaligned((rsdp + 15) as *const u8);
    let rsdt_addr = read_u32_unaligned(rsdp + 16) as u64;

    if !valid_phys_range(rsdt_addr, 36) {
        *GLOBAL_POWER_STATUS.lock() = st;
        return st;
    }

    let rsdt_sig = core::slice::from_raw_parts(rsdt_addr as *const u8, 4);
    let rsdt_len = read_u32_unaligned(rsdt_addr + 4) as usize;
    if rsdt_sig != b"RSDT" || rsdt_len < 36 || !checksum_ok(rsdt_addr, rsdt_len) {
        *GLOBAL_POWER_STATUS.lock() = st;
        return st;
    }

    let entry_count = (rsdt_len - 36) / 4;
    for i in 0..entry_count.min(32) {
        let tbl_addr = read_u32_unaligned(rsdt_addr + 36 + (i * 4) as u64) as u64;
        if !valid_phys_range(tbl_addr, 36) {
            continue;
        }
        let tbl_sig = core::slice::from_raw_parts(tbl_addr as *const u8, 4);
        let tbl_len = read_u32_unaligned(tbl_addr + 4) as usize;
        if tbl_len < 36 || !checksum_ok(tbl_addr, tbl_len) {
            continue;
        }
        if tbl_sig == b"FACP" && tbl_len >= 68 {
            st.pm_profile = core::ptr::read_unaligned((tbl_addr + 45) as *const u8);
            let dsdt_addr = read_u32_unaligned(tbl_addr + 40) as u64;
            st.pm1a_evt_blk = read_u32_unaligned(tbl_addr + 56);
            st.pm1a_cnt_blk = read_u32_unaligned(tbl_addr + 64);
            if st.pm1a_evt_blk > 0 && st.pm1a_evt_blk <= 0xFFFF {
                st.pm1_sts = inw(st.pm1a_evt_blk as u16);
            }
            if valid_phys_range(dsdt_addr, 36) {
                let d_sig = core::slice::from_raw_parts(dsdt_addr as *const u8, 4);
                let d_len = read_u32_unaligned(dsdt_addr + 4) as usize;
                if d_sig == b"DSDT" && d_len >= 36 && valid_phys_range(dsdt_addr, d_len) {
                    st.dsdt_bytes = d_len as u32;
                    let aml = core::slice::from_raw_parts(dsdt_addr as *const u8, d_len.min(65536));
                    st.has_battery = bytes_contains(aml, b"PNP0C0A");
                    st.has_ac_adapter = bytes_contains(aml, b"ACPI0003");
                }
            }
        }
    }

    st.ac_online = true;
    *GLOBAL_POWER_STATUS.lock() = st;
    st
}

pub fn current_power_status() -> PowerStatus {
    let mut st = *GLOBAL_POWER_STATUS.lock();
    if st.pm1a_evt_blk > 0 && st.pm1a_evt_blk <= 0xFFFF {
        st.pm1_sts = unsafe { inw(st.pm1a_evt_blk as u16) };
    }
    st.cmos_vrt_ok = unsafe { probe_cmos_vrt() };
    st
}
