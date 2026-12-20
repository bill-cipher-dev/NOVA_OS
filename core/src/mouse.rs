// NOVA_OS - core/src/mouse.rs
// Hardware PS/2 Controller (8042) & Mouse Driver with Lock-Free IRQ Queue

#![allow(dead_code)]

use core::sync::atomic::{AtomicUsize, Ordering};
use crate::pic;
use crate::spinlock::Spinlock;

const MOUSE_PORT_DATA: u16    = 0x60;
const MOUSE_PORT_STATUS: u16  = 0x64;
const MOUSE_PORT_COMMAND: u16 = 0x64;

static MOUSE_SCREEN_W: AtomicUsize = AtomicUsize::new(800);
static MOUSE_SCREEN_H: AtomicUsize = AtomicUsize::new(600);

pub unsafe fn set_screen_bounds(w: usize, h: usize) {
    let sw = w.clamp(640, 1280);
    let sh = h.clamp(480, 768);
    MOUSE_SCREEN_W.store(sw, Ordering::Release);
    MOUSE_SCREEN_H.store(sh, Ordering::Release);
    let drv = &mut *(&raw mut IRQ_MOUSE_DRIVER);
    drv.x = drv.x.min(sw - 1);
    drv.y = drv.y.min(sh - 1);
}
const MOUSE_QUEUE_CAP: usize = 64;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct MouseEvent {
    pub x:             usize,
    pub y:             usize,
    pub dx:            i32,
    pub dy:            i32,
    pub left_button:   bool,
    pub right_button:  bool,
    pub middle_button: bool,
}

pub struct MouseDriver {
    packet:        [u8; 3],
    cycle:         u8,
    pub x:         usize,
    pub y:         usize,
    pub left_down: bool,
    pub right_down: bool,
}

impl MouseDriver {
    pub const fn new() -> Self {
        Self {
            packet:        [0; 3],
            cycle:         0,
            x:             400,
            y:             300,
            left_down:     false,
            right_down:    false,
        }
    }

    /// معالجة بايت واحد قادم من مقاطعة الفأرة IRQ 12
    pub fn process_byte(&mut self, byte: u8) -> Option<MouseEvent> {
        match self.cycle {
            0 => {
                // Byte 0 of standard PS/2 packet always has bit 3 set and overflow bits (6..7) clear
                if (byte & 0x08) != 0 && (byte & 0xC0) == 0 {
                    self.packet[0] = byte;
                    self.cycle = 1;
                }
                None
            }
            1 => {
                self.packet[1] = byte;
                self.cycle = 2;
                None
            }
            2 => {
                self.packet[2] = byte;
                self.cycle = 0;

                let flags = self.packet[0];
                let raw_x = self.packet[1];
                let raw_y = self.packet[2];

                /* Discard corrupted overflow packets while updating button state */
                if (flags & 0xC0) != 0 {
                    self.left_down = (flags & 0x01) != 0;
                    self.right_down = (flags & 0x02) != 0;
                    return None;
                }

                // فك تشفير الإشارة (Sign Extension) لإزاحة X و Y (9-bit signed)
                let dx = if (flags & 0x10) != 0 {
                    (raw_x as i32) | (!0xFF)
                } else {
                    raw_x as i32
                };

                let dy = if (flags & 0x20) != 0 {
                    (raw_y as i32) | (!0xFF)
                } else {
                    raw_y as i32
                };

                // في بروتوكول PS/2، المحور Y موجب للأعلى وسالب للأسفل، لذلك نعكسه ليتوافق مع الشاشة
                let screen_dy = -dy;

                let sw = MOUSE_SCREEN_W.load(Ordering::Acquire) as isize;
                let sh = MOUSE_SCREEN_H.load(Ordering::Acquire) as isize;
                let new_x = (self.x as isize + dx as isize).clamp(0, sw - 1) as usize;
                let new_y = (self.y as isize + screen_dy as isize).clamp(0, sh - 1) as usize;

                self.x = new_x;
                self.y = new_y;

                self.left_down = (flags & 0x01) != 0;
                self.right_down = (flags & 0x02) != 0;
                let middle_down = (flags & 0x04) != 0;

                Some(MouseEvent {
                    x: self.x,
                    y: self.y,
                    dx,
                    dy: screen_dy,
                    left_button: self.left_down,
                    right_button: self.right_down,
                    middle_button: middle_down,
                })
            }
            _ => {
                self.cycle = 0;
                None
            }
        }
    }
}

impl MouseEvent {
    pub const fn empty() -> Self {
        Self {
            x: 400,
            y: 300,
            dx: 0,
            dy: 0,
            left_button: false,
            right_button: false,
            middle_button: false,
        }
    }
}

pub static GLOBAL_MOUSE: Spinlock<MouseDriver> = Spinlock::new(MouseDriver::new());
static mut IRQ_MOUSE_DRIVER: MouseDriver = MouseDriver::new();
static mut MOUSE_RING: [MouseEvent; MOUSE_QUEUE_CAP] = [MouseEvent::empty(); MOUSE_QUEUE_CAP];
static MOUSE_HEAD: AtomicUsize = AtomicUsize::new(0);
static MOUSE_TAIL: AtomicUsize = AtomicUsize::new(0);

pub unsafe fn push_mouse_byte_irq(byte: u8) {
    let drv = &mut *(&raw mut IRQ_MOUSE_DRIVER);
    if let Some(ev) = drv.process_byte(byte) {
        let head = MOUSE_HEAD.load(Ordering::Acquire);
        let next = (head + 1) % MOUSE_QUEUE_CAP;
        if next != MOUSE_TAIL.load(Ordering::Acquire) {
            MOUSE_RING[head] = ev;
            MOUSE_HEAD.store(next, Ordering::Release);
        }
    }
}

pub fn pop_mouse_event() -> Option<MouseEvent> {
    let tail = MOUSE_TAIL.load(Ordering::Acquire);
    let head = MOUSE_HEAD.load(Ordering::Acquire);
    if tail == head {
        return None;
    }
    let ev = unsafe { MOUSE_RING[tail] };
    MOUSE_TAIL.store((tail + 1) % MOUSE_QUEUE_CAP, Ordering::Release);
    Some(ev)
}

unsafe fn flush_output_buffer() {
    for _ in 0..64 {
        if (pic::read_port_u8(MOUSE_PORT_STATUS) & 0x01) == 0 {
            break;
        }
        let _ = pic::read_port_u8(MOUSE_PORT_DATA);
    }
}

unsafe fn mouse_wait_write() {
    let mut timeout = 100_000;
    while timeout > 0 && (pic::read_port_u8(MOUSE_PORT_STATUS) & 0x02) != 0 {
        timeout -= 1;
    }
}

unsafe fn mouse_wait_read() {
    let mut timeout = 100_000;
    while timeout > 0 && (pic::read_port_u8(MOUSE_PORT_STATUS) & 0x01) == 0 {
        timeout -= 1;
    }
}

unsafe fn mouse_write(cmd: u8) {
    mouse_wait_write();
    pic::write_port_u8(MOUSE_PORT_COMMAND, 0xD4);
    mouse_wait_write();
    pic::write_port_u8(MOUSE_PORT_DATA, cmd);
}

unsafe fn mouse_read() -> u8 {
    mouse_wait_read();
    pic::read_port_u8(MOUSE_PORT_DATA)
}

pub unsafe fn init_ps2_controller_and_devices() {
    flush_output_buffer();

    /* 1. Disable both PS/2 ports during configuration */
    mouse_wait_write();
    pic::write_port_u8(MOUSE_PORT_COMMAND, 0xAD);
    mouse_wait_write();
    pic::write_port_u8(MOUSE_PORT_COMMAND, 0xA7);
    flush_output_buffer();

    /* 2. Enable IRQ1 (Keyboard), IRQ12 (Mouse), Set-1 translation, and both clocks */
    mouse_wait_write();
    pic::write_port_u8(MOUSE_PORT_COMMAND, 0x20);
    let mut cfg = mouse_read();
    cfg |= 0x01 | 0x02 | 0x40;
    cfg &= !(0x10 | 0x20);

    mouse_wait_write();
    pic::write_port_u8(MOUSE_PORT_COMMAND, 0x60);
    mouse_wait_write();
    pic::write_port_u8(MOUSE_PORT_DATA, cfg);

    /* 3. Re-enable both PS/2 ports */
    mouse_wait_write();
    pic::write_port_u8(MOUSE_PORT_COMMAND, 0xAE);
    mouse_wait_write();
    pic::write_port_u8(MOUSE_PORT_COMMAND, 0xA8);

    /* 4. Enable keyboard scanning */
    mouse_wait_write();
    pic::write_port_u8(MOUSE_PORT_DATA, 0xF4);
    let _ = mouse_read();
    flush_output_buffer();

    /* 5. Configure mouse streaming mode and clear packet sync state */
    *(&mut *(&raw mut IRQ_MOUSE_DRIVER)) = MouseDriver::new();
    MOUSE_HEAD.store(0, Ordering::Release);
    MOUSE_TAIL.store(0, Ordering::Release);

    mouse_write(0xF6);
    let _ = mouse_read();
    mouse_write(0xF4);
    let _ = mouse_read();
    flush_output_buffer();

    /* 6. Unmask Keyboard (IRQ1), Cascade (IRQ2), and Mouse (IRQ12) on 8259 PIC */
    pic::unmask_irq(1);
    pic::unmask_irq(2);
    pic::unmask_irq(12);
}

/// تهيئة متحكم PS/2 وتفعيل الفأرة ومقاطعة IRQ 12
pub unsafe fn init_ps2_mouse() {
    init_ps2_controller_and_devices();
}
