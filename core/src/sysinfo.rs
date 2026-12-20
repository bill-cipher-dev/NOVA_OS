// NOVA_OS - core/src/sysinfo.rs
// Dynamic Multiboot2 Memory Map & x86_64 CPUID / KVM Hardware Telemetry

#![allow(dead_code)]

use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

static TOTAL_USABLE_RAM_BYTES: AtomicU64 = AtomicU64::new(0);
static MAX_PHYS_ADDR_BYTES: AtomicU64 = AtomicU64::new(0);
static USABLE_REGION_COUNT: AtomicUsize = AtomicUsize::new(0);

#[derive(Copy, Clone, Debug)]
pub struct RamStats {
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub used_bytes: u64,
    pub total_mb: u64,
    pub free_mb: u64,
    pub used_mb: u64,
    pub region_count: usize,
}

#[derive(Copy, Clone, Debug)]
pub struct CpuInfo {
    pub vendor: [u8; 12],
    pub hypervisor: [u8; 12],
    pub brand: [u8; 48],
    pub brand_len: usize,
    pub is_kvm: bool,
    pub is_hypervisor: bool,
}

impl CpuInfo {
    pub fn vendor_str(&self) -> &str {
        core::str::from_utf8(&self.vendor).unwrap_or("x86_64")
    }

    pub fn hypervisor_str(&self) -> &str {
        if self.is_kvm {
            "KVM"
        } else if self.is_hypervisor {
            core::str::from_utf8(&self.hypervisor)
                .unwrap_or("HYPERVISOR")
                .trim_end_matches('\0')
        } else {
            "BARE-METAL"
        }
    }

    pub fn brand_str(&self) -> &str {
        core::str::from_utf8(&self.brand[..self.brand_len])
            .unwrap_or("x86_64 CPU")
            .trim()
    }
}

pub unsafe fn init_from_multiboot(mboot_addr: u64) -> Option<RamStats> {
    let map = crate::multiboot::read_memory_map(mboot_addr)?;
    let mut usable: u64 = 0;
    let mut max_end: u64 = 0;
    let mut regions: usize = 0;

    for entry in map.usable_entries() {
        usable = usable.saturating_add(entry.length);
        let end = entry.base_addr.saturating_add(entry.length);
        if end > max_end {
            max_end = end;
        }
        regions += 1;
    }

    TOTAL_USABLE_RAM_BYTES.store(usable, Ordering::Release);
    MAX_PHYS_ADDR_BYTES.store(max_end, Ordering::Release);
    USABLE_REGION_COUNT.store(regions, Ordering::Release);
    Some(ram_stats())
}

pub fn record_total_usable(usable_bytes: u64, regions: usize) {
    TOTAL_USABLE_RAM_BYTES.store(usable_bytes, Ordering::Release);
    USABLE_REGION_COUNT.store(regions, Ordering::Release);
}

pub fn ram_stats() -> RamStats {
    let total_bytes = TOTAL_USABLE_RAM_BYTES.load(Ordering::Acquire);
    let free_bytes = crate::frame_allocator::remaining_usable_bytes().unwrap_or(total_bytes);
    let clamped_free = free_bytes.min(total_bytes);
    let used_bytes = total_bytes.saturating_sub(clamped_free);
    let total_mb = (total_bytes + 524_288) / (1024 * 1024);
    let free_mb = clamped_free / (1024 * 1024);
    let used_mb = total_mb.saturating_sub(free_mb);

    RamStats {
        total_bytes,
        free_bytes: clamped_free,
        used_bytes,
        total_mb,
        free_mb,
        used_mb,
        region_count: USABLE_REGION_COUNT.load(Ordering::Acquire),
    }
}

#[inline(always)]
fn cpuid(leaf: u32, subleaf: u32) -> (u32, u32, u32, u32) {
    let eax: u32;
    let ebx: u32;
    let ecx: u32;
    let edx: u32;
    unsafe {
        core::arch::asm!(
            "push rbx",
            "cpuid",
            "mov {ebx_out:e}, ebx",
            "pop rbx",
            inout("eax") leaf => eax,
            ebx_out = out(reg) ebx,
            inout("ecx") subleaf => ecx,
            lateout("edx") edx,
            options(nomem, preserves_flags),
        );
    }
    (eax, ebx, ecx, edx)
}

pub fn detect_cpu_info() -> CpuInfo {
    let mut info = CpuInfo {
        vendor: [b' '; 12],
        hypervisor: [0u8; 12],
        brand: [0u8; 48],
        brand_len: 0,
        is_kvm: false,
        is_hypervisor: false,
    };

    let (_max_leaf, b0, c0, d0) = cpuid(0, 0);
    info.vendor[0..4].copy_from_slice(&b0.to_le_bytes());
    info.vendor[4..8].copy_from_slice(&d0.to_le_bytes());
    info.vendor[8..12].copy_from_slice(&c0.to_le_bytes());

    let (_a1, _b1, c1, _d1) = cpuid(1, 0);
    info.is_hypervisor = (c1 & (1 << 31)) != 0;
    if info.is_hypervisor {
        let (hv_max, hb, hc, hd) = cpuid(0x4000_0000, 0);
        if hv_max >= 0x4000_0000 {
            info.hypervisor[0..4].copy_from_slice(&hb.to_le_bytes());
            info.hypervisor[4..8].copy_from_slice(&hc.to_le_bytes());
            info.hypervisor[8..12].copy_from_slice(&hd.to_le_bytes());
            if &info.hypervisor[0..9] == b"KVMKVMKVM" {
                info.is_kvm = true;
            }
        }
    }

    let (max_ext, _, _, _) = cpuid(0x8000_0000, 0);
    if max_ext >= 0x8000_0004 {
        for i in 0..3u32 {
            let (ra, rb, rc, rd) = cpuid(0x8000_0002 + i, 0);
            let off = (i as usize) * 16;
            info.brand[off..off + 4].copy_from_slice(&ra.to_le_bytes());
            info.brand[off + 4..off + 8].copy_from_slice(&rb.to_le_bytes());
            info.brand[off + 8..off + 12].copy_from_slice(&rc.to_le_bytes());
            info.brand[off + 12..off + 16].copy_from_slice(&rd.to_le_bytes());
        }
        let mut end = 48usize;
        while end > 0 && (info.brand[end - 1] == 0 || info.brand[end - 1] == b' ') {
            end -= 1;
        }
        info.brand_len = end;
    }

    info
}

pub fn hw_security_flags() -> (bool, bool) {
    let cr0: u64;
    let efer_lo: u32;
    let efer_hi: u32;
    unsafe {
        core::arch::asm!("mov {}, cr0", out(reg) cr0, options(nomem, nostack, preserves_flags));
        core::arch::asm!(
            "rdmsr",
            in("ecx") 0xC000_0080u32,
            out("eax") efer_lo,
            out("edx") efer_hi,
            options(nomem, nostack, preserves_flags),
        );
    }
    let _ = efer_hi;
    let wp = (cr0 & (1 << 16)) != 0;
    let nxe = (efer_lo & (1 << 11)) != 0;
    (wp, nxe)
}
