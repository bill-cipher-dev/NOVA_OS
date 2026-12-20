// NOVA_OS - core/src/keyboard.rs
// Hardware PS/2 Set-1 Keyboard Driver & IRQ-Safe Lock-Free Ring Buffer

#![allow(dead_code)]

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

pub const MOD_SHIFT: u32 = 1 << 0;
pub const MOD_CTRL: u32  = 1 << 1;
pub const MOD_ALT: u32   = 1 << 2;
pub const MOD_CAPS: u32  = 1 << 3;

const KEY_QUEUE_CAP: usize = 64;

#[derive(Copy, Clone, Debug)]
pub struct KeyEvent {
    pub ascii: u8,
    pub scancode: u8,
    pub modifiers: u32,
    pub pressed: bool,
    pub extended: bool,
}

impl KeyEvent {
    pub const fn empty() -> Self {
        Self {
            ascii: 0,
            scancode: 0,
            modifiers: 0,
            pressed: false,
            extended: false,
        }
    }
}

static mut KEY_RING: [KeyEvent; KEY_QUEUE_CAP] = [KeyEvent::empty(); KEY_QUEUE_CAP];
static KEY_HEAD: AtomicUsize = AtomicUsize::new(0);
static KEY_TAIL: AtomicUsize = AtomicUsize::new(0);
static MOD_STATE: AtomicU32 = AtomicU32::new(0);
static E0_PREFIX: AtomicBool = AtomicBool::new(false);

pub fn decode_set1(scancode: u8, shift: bool, caps: bool) -> u8 {
    let upper = shift ^ caps;
    let alpha = match scancode {
        0x1E => b'a',
        0x30 => b'b',
        0x2E => b'c',
        0x20 => b'd',
        0x12 => b'e',
        0x21 => b'f',
        0x22 => b'g',
        0x23 => b'h',
        0x17 => b'i',
        0x24 => b'j',
        0x25 => b'k',
        0x26 => b'l',
        0x32 => b'm',
        0x31 => b'n',
        0x18 => b'o',
        0x19 => b'p',
        0x10 => b'q',
        0x13 => b'r',
        0x1F => b's',
        0x14 => b't',
        0x16 => b'u',
        0x2F => b'v',
        0x11 => b'w',
        0x2D => b'x',
        0x15 => b'y',
        0x2C => b'z',
        _ => 0,
    };
    if alpha != 0 {
        return if upper { alpha - 32 } else { alpha };
    }

    if shift {
        match scancode {
            0x02 => b'!',
            0x03 => b'@',
            0x04 => b'#',
            0x05 => b'$',
            0x06 => b'%',
            0x07 => b'^',
            0x08 => b'&',
            0x09 => b'*',
            0x0A => b'(',
            0x0B => b')',
            0x0C => b'_',
            0x0D => b'+',
            0x1A => b'{',
            0x1B => b'}',
            0x27 => b':',
            0x28 => b'"',
            0x2B => b'|',
            0x33 => b'<',
            0x34 => b'>',
            0x35 => b'?',
            0x0E => 0x08,
            0x0F => b'\t',
            0x1C => b'\n',
            0x39 => b' ',
            _ => 0,
        }
    } else {
        match scancode {
            0x02 => b'1',
            0x03 => b'2',
            0x04 => b'3',
            0x05 => b'4',
            0x06 => b'5',
            0x07 => b'6',
            0x08 => b'7',
            0x09 => b'8',
            0x0A => b'9',
            0x0B => b'0',
            0x0C => b'-',
            0x0D => b'=',
            0x0E => 0x08,
            0x0F => b'\t',
            0x1A => b'[',
            0x1B => b']',
            0x1C => b'\n',
            0x27 => b';',
            0x28 => b'\'',
            0x29 => b'`',
            0x2B => b'\\',
            0x33 => b',',
            0x34 => b'.',
            0x35 => b'/',
            0x39 => b' ',
            _ => 0,
        }
    }
}

pub unsafe fn push_scancode_irq(raw: u8) {
    if raw == 0xE0 {
        E0_PREFIX.store(true, Ordering::Release);
        return;
    }
    if raw == 0xFA || raw == 0xFE || raw == 0x00 || raw == 0xFF {
        return;
    }

    let extended = E0_PREFIX.swap(false, Ordering::AcqRel);
    let released = (raw & 0x80) != 0;
    let code = raw & 0x7F;
    let mut mods = MOD_STATE.load(Ordering::Acquire);

    match code {
        0x2A | 0x36 => {
            if released { mods &= !MOD_SHIFT; } else { mods |= MOD_SHIFT; }
            MOD_STATE.store(mods, Ordering::Release);
        }
        0x1D => {
            if released { mods &= !MOD_CTRL; } else { mods |= MOD_CTRL; }
            MOD_STATE.store(mods, Ordering::Release);
        }
        0x38 => {
            if released { mods &= !MOD_ALT; } else { mods |= MOD_ALT; }
            MOD_STATE.store(mods, Ordering::Release);
        }
        0x3A if !released => {
            mods ^= MOD_CAPS;
            MOD_STATE.store(mods, Ordering::Release);
        }
        _ => {}
    }

    let ascii = if released || extended {
        0
    } else {
        decode_set1(code, (mods & MOD_SHIFT) != 0, (mods & MOD_CAPS) != 0)
    };

    let head = KEY_HEAD.load(Ordering::Acquire);
    let next = (head + 1) % KEY_QUEUE_CAP;
    if next != KEY_TAIL.load(Ordering::Acquire) {
        KEY_RING[head] = KeyEvent {
            ascii,
            scancode: code,
            modifiers: mods,
            pressed: !released,
            extended,
        };
        KEY_HEAD.store(next, Ordering::Release);
    }
}

pub fn pop_key_event() -> Option<KeyEvent> {
    let tail = KEY_TAIL.load(Ordering::Acquire);
    let head = KEY_HEAD.load(Ordering::Acquire);
    if tail == head {
        return None;
    }
    let ev = unsafe { KEY_RING[tail] };
    KEY_TAIL.store((tail + 1) % KEY_QUEUE_CAP, Ordering::Release);
    Some(ev)
}
