// NOVA_OS - core/src/audio.rs
// Real PCI Intel 82801AA AC97 Audio Subsystem & On-Demand PCM DMA Chime Driver

#![allow(dead_code)]

use crate::pci::PciDevice;
use crate::spinlock::Spinlock;

#[repr(C, align(8))]
#[derive(Copy, Clone)]
struct BdlEntry {
    addr: u32,
    samples: u16,
    flags: u16,
}

#[repr(C, align(16))]
struct Ac97DmaArena {
    bdl: [BdlEntry; 32],
    pcm: [i16; 8192], // 4096 stereo frames @ 48kHz (~85ms)
}

static mut AC97_DMA: Ac97DmaArena = Ac97DmaArena {
    bdl: [BdlEntry { addr: 0, samples: 0, flags: 0 }; 32],
    pcm: [0i16; 8192],
};

#[derive(Copy, Clone, Debug)]
pub struct AudioState {
    pub present: bool,
    pub is_ac97: bool,
    pub vendor_id: u16,
    pub device_id: u16,
    pub nam_port: u16,
    pub nabm_port: u16,
    pub codec_id1: u16,
    pub codec_id2: u16,
    pub enabled: bool,
    pub play_count: u32,
    pub last_civ: u8,
    pub last_picb: u16,
    pub dev: PciDevice,
}

impl AudioState {
    pub const fn empty() -> Self {
        Self {
            present: false,
            is_ac97: false,
            vendor_id: 0,
            device_id: 0,
            nam_port: 0,
            nabm_port: 0,
            codec_id1: 0,
            codec_id2: 0,
            enabled: false,
            play_count: 0,
            last_civ: 0,
            last_picb: 0,
            dev: PciDevice::empty(),
        }
    }
}

pub static GLOBAL_AUDIO: Spinlock<AudioState> = Spinlock::new(AudioState::empty());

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

#[inline(always)]
unsafe fn outw(port: u16, val: u16) {
    core::arch::asm!("out dx, ax", in("dx") port, in("ax") val, options(nomem, nostack));
}

#[inline(always)]
unsafe fn inl(port: u16) -> u32 {
    let val: u32;
    core::arch::asm!("in eax, dx", out("eax") val, in("dx") port, options(nomem, nostack));
    val
}

#[inline(always)]
unsafe fn outl(port: u16, val: u32) {
    core::arch::asm!("out dx, eax", in("dx") port, in("eax") val, options(nomem, nostack));
}

fn fill_cyber_chime_pcm() {
    // 48kHz stereo: first half 880 Hz (54 frames/period), second half 1320 Hz (36 frames/period)
    unsafe {
        let arena = &mut *(&raw mut AC97_DMA);
        for f in 0..4096usize {
            let period = if f < 2048 { 54usize } else { 36usize };
            let phase = (f % period) as isize;
            let half = (period / 2) as isize;
            // Smooth triangle wave to avoid harsh clipping
            let norm = if phase < half {
                (phase * 2 - half) * 14000 / half.max(1)
            } else {
                ((period as isize - phase) * 2 - half) * 14000 / half.max(1)
            };
            let env = if f < 128 {
                (norm * f as isize) / 128
            } else if f > 3840 {
                (norm * (4096 - f) as isize) / 256
            } else {
                norm
            };
            let sample = env.clamp(-16000, 16000) as i16;
            arena.pcm[f * 2] = sample;
            arena.pcm[f * 2 + 1] = sample;
        }
    }
}

pub unsafe fn probe_and_init_audio() -> AudioState {
    let mut st = AudioState::empty();
    let Some(dev) = crate::pci::find_pci_matching(|d| d.is_audio_device()) else {
        *GLOBAL_AUDIO.lock() = st;
        return st;
    };

    st.present = true;
    st.vendor_id = dev.vendor_id;
    st.device_id = dev.device_id;
    st.is_ac97 = dev.is_ac97_audio();
    st.dev = dev;

    if st.is_ac97 {
        st.nam_port = (dev.bar0 & 0xFFFC) as u16;
        st.nabm_port = (dev.bar1 & 0xFFFC) as u16;
        // Enable I/O space (bit 0) + Bus Master (bit 2)
        let cmd = crate::pci::pci_read_config_word(dev.bus, dev.slot, dev.func, 0x04);
        crate::pci::pci_write_config_word(dev.bus, dev.slot, dev.func, 0x04, cmd | 0x0005);

        // Cold reset via NABM GLOB_CNT (0x2C) and wait for primary codec ready
        outl(st.nabm_port + 0x2C, 0x0000_0002);
        for _ in 0..20_000 {
            if (inl(st.nabm_port + 0x30) & 0x0100) != 0 {
                break;
            }
            core::hint::spin_loop();
        }

        // NAM cold reset + set unmuted Master/PCM volumes + probe Codec IDs
        outw(st.nam_port + 0x00, 0x0000);
        outw(st.nam_port + 0x02, 0x0202); // Master volume near max
        outw(st.nam_port + 0x18, 0x0404); // PCM Out volume
        st.codec_id1 = inw(st.nam_port + 0x7C);
        st.codec_id2 = inw(st.nam_port + 0x7E);
        st.enabled = true;
        fill_cyber_chime_pcm();
    }

    *GLOBAL_AUDIO.lock() = st;
    st
}

pub fn toggle_audio_enabled() -> bool {
    let mut st = GLOBAL_AUDIO.lock();
    if !st.present {
        return false;
    }
    st.enabled = !st.enabled;
    if st.is_ac97 && st.nam_port != 0 {
        unsafe {
            outw(st.nam_port + 0x02, if st.enabled { 0x0202 } else { 0x8000 });
            if !st.enabled && st.nabm_port != 0 {
                outb(st.nabm_port + 0x1B, 0x00);
            }
        }
    }
    st.enabled
}

pub fn play_chime() -> bool {
    let mut caps = crate::caps::CapTable::new();
    let h = caps.mint(crate::caps::ObjectId::audio_dev(0), crate::caps::Rights::WRITE);
    if !matches!(caps.check(h, crate::caps::Rights::WRITE), Ok(o) if o.as_audio_dev() == Some(0)) {
        crate::ai_core::GLOBAL_AUDIT_PIPELINE.lock().log_decision(1, 50, 2, "AUDIO_CAP_DENIED");
        return false;
    }
    let mut st = GLOBAL_AUDIO.lock();
    if !st.present || !st.is_ac97 || !st.enabled || st.nabm_port == 0 {
        return false;
    }

    unsafe {
        let cmd = crate::pci::pci_read_config_word(st.dev.bus, st.dev.slot, st.dev.func, 0x04);
        crate::pci::pci_write_config_word(st.dev.bus, st.dev.slot, st.dev.func, 0x04, cmd | 0x0005);

        outw(st.nam_port + 0x02, 0x0202);
        outw(st.nam_port + 0x18, 0x0404);

        // Reset PCM Out channel
        outb(st.nabm_port + 0x1B, 0x02);
        for _ in 0..10_000 {
            if (inb(st.nabm_port + 0x1B) & 0x02) == 0 {
                break;
            }
            core::hint::spin_loop();
        }
        outw(st.nabm_port + 0x16, 0x001C); // Clear PO_SR status bits

        let arena = &mut *(&raw mut AC97_DMA);
        let pcm_phys = (&raw const arena.pcm as u64) as u32;
        arena.bdl[0] = BdlEntry {
            addr: pcm_phys,
            samples: 4096,
            flags: 0x0000,
        };
        arena.bdl[1] = BdlEntry {
            addr: pcm_phys + 8192,
            samples: 4096,
            flags: 0xC000, // IOC | BUP
        };

        let bdl_phys = (&raw const arena.bdl as u64) as u32;
        outl(st.nabm_port + 0x10, bdl_phys); // PO_BDBAR
        outb(st.nabm_port + 0x15, 1);        // PO_LVI = 1
        outb(st.nabm_port + 0x1B, 0x01);     // Start DMA (RPBM)

        for _ in 0..100_000 {
            core::hint::spin_loop();
        }
        st.last_civ = inb(st.nabm_port + 0x14);
        st.last_picb = inw(st.nabm_port + 0x18);
        st.play_count = st.play_count.saturating_add(1);
    }

    true
}

pub fn current_state() -> AudioState {
    *GLOBAL_AUDIO.lock()
}
