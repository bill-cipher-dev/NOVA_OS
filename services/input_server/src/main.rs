// NOVA_OS - services/input_server/src/main.rs
// Ring 3 Input Server (PID 205): PS/2 Scancode & Mouse Packet IPC Router

#![no_std]
#![no_main]

mod event_router;
mod shortcuts;

use core::panic::PanicInfo;
use event_router::{EventRouter, InputEvent};
use shortcuts::{ShortcutManager, SystemAction};

const SYS_EXIT: u64 = 1;
const SYS_PRINT_CHAR: u64 = 2;
const SYS_SEND_MSG: u64 = 18;
const SYS_RECV_MSG: u64 = 19;

const TAG_INPUT_RAW_KEY: u64 = 0x0401;
const TAG_INPUT_RAW_MOUSE: u64 = 0x0402;
const TAG_INPUT_STATUS: u64 = 0x0403;
const TAG_INPUT_STATUS_REPLY: u64 = 0x0404;
const TAG_GUI_INPUT_EVENT: u64 = 0x0501;
const TAG_SHUTDOWN: u64 = 0x0999;

const NOVA_EVENT_KEY_DOWN: u32 = 1;
const NOVA_EVENT_MOUSE_MOVE: u32 = 3;
const NOVA_EVENT_MOUSE_DOWN: u32 = 4;
const NOVA_EVENT_MOUSE_UP: u32 = 5;

struct Ps2MouseState {
    cycle: u8,
    packet: [u8; 3],
    x: i32,
    y: i32,
    left_down: bool,
}

impl Ps2MouseState {
    const fn new() -> Self {
        Self {
            cycle: 0,
            packet: [0; 3],
            x: 400,
            y: 300,
            left_down: false,
        }
    }

    fn feed_byte(&mut self, byte: u8) -> Option<(u32, i32, i32, u32)> {
        match self.cycle {
            0 => {
                if (byte & 0x08) != 0 {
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
            _ => {
                self.packet[2] = byte;
                self.cycle = 0;
                let flags = self.packet[0];
                if (flags & 0xC0) != 0 {
                    return None;
                }
                let dx = if (flags & 0x10) != 0 { (self.packet[1] as i32) | !0xFF } else { self.packet[1] as i32 };
                let dy = if (flags & 0x20) != 0 { (self.packet[2] as i32) | !0xFF } else { self.packet[2] as i32 };
                self.x = (self.x + dx).clamp(0, 799);
                self.y = (self.y - dy).clamp(0, 599);
                let left = (flags & 0x01) != 0;
                let ev_type = if left && !self.left_down {
                    NOVA_EVENT_MOUSE_DOWN
                } else if !left && self.left_down {
                    NOVA_EVENT_MOUSE_UP
                } else {
                    NOVA_EVENT_MOUSE_MOVE
                };
                self.left_down = left;
                Some((ev_type, self.x, self.y, (flags & 0x07) as u32))
            }
        }
    }
}

#[inline(always)]
unsafe fn sys_print_char(c: u8) {
    core::arch::asm!(
        "push rbx",
        "mov rbx, {ch}",
        "syscall",
        "pop rbx",
        ch = in(reg) c as u64,
        in("rax") SYS_PRINT_CHAR,
        lateout("rcx") _,
        lateout("r11") _,
    );
}

fn print_str(s: &str) {
    for b in s.bytes() {
        unsafe { sys_print_char(b); }
    }
}

#[inline(always)]
unsafe fn sys_recv_msg() -> (u64, u64, u64, u64) {
    let mut status = SYS_RECV_MSG;
    let tag: u64;
    let d0: u64;
    let d1: u64;
    let badge: u64;
    core::arch::asm!(
        "push rbx",
        "xor rbx, rbx",
        "syscall",
        "mov {tag}, rbx",
        "pop rbx",
        inout("rax") status,
        tag = out(reg) tag,
        inlateout("r10") 0u64 => d0,
        lateout("rdx") d1,
        lateout("r8") badge,
        lateout("rcx") _,
        lateout("r11") _,
    );
    let _ = status;
    (tag, d0, d1, badge)
}

#[inline(always)]
unsafe fn sys_send_msg(handle: u64, tag: u64, d0: u64, d1: u64) {
    core::arch::asm!(
        "push rbx",
        "mov rbx, {handle}",
        "syscall",
        "pop rbx",
        handle = in(reg) handle,
        in("rax") SYS_SEND_MSG,
        in("r10") tag,
        in("rdx") d0,
        in("r8") d1,
        in("r9") 0u64,
        lateout("rcx") _,
        lateout("r11") _,
    );
}

#[inline(always)]
unsafe fn sys_exit(code: u64) -> ! {
    core::arch::asm!(
        "mov rbx, {code}",
        "syscall",
        code = in(reg) code,
        in("rax") SYS_EXIT,
        options(noreturn),
    );
}

#[no_mangle]
pub extern "C" fn _start() -> ! {
    print_str("[INPUT] Ring 3 Input Service online (PID 205).\n");

    let mut router = EventRouter::new();
    router.set_focus(1);
    let mut mouse = Ps2MouseState::new();
    let mut routed_events: u64 = 0;

    loop {
        let (tag, d0, d1, _badge) = unsafe { sys_recv_msg() };
        match tag {
            TAG_INPUT_RAW_KEY => {
                let scancode = (d0 & 0xFF) as u8;
                let mods = d1 as u32;
                let action = ShortcutManager::evaluate(scancode, (mods & 4) != 0, (mods & 2) != 0, false);
                let ev = InputEvent {
                    event_type: NOVA_EVENT_KEY_DOWN,
                    keycode: scancode as u32,
                    modifiers: mods,
                    mouse_x: mouse.x,
                    mouse_y: mouse.y,
                    buttons: 0,
                };
                if action == SystemAction::None && router.dispatch(&ev) {
                    routed_events = routed_events.saturating_add(1);
                    let packed_pos = ((mouse.y as u64 & 0xFFFF) << 16) | (mouse.x as u64 & 0xFFFF);
                    unsafe { sys_send_msg(0, TAG_GUI_INPUT_EVENT, (NOVA_EVENT_KEY_DOWN as u64) | ((scancode as u64) << 32), packed_pos); }
                }
            }
            TAG_INPUT_RAW_MOUSE => {
                let byte = (d0 & 0xFF) as u8;
                if let Some((ev_type, mx, my, btns)) = mouse.feed_byte(byte) {
                    let ev = InputEvent {
                        event_type: ev_type,
                        keycode: 0,
                        modifiers: 0,
                        mouse_x: mx,
                        mouse_y: my,
                        buttons: btns,
                    };
                    if router.dispatch(&ev) {
                        routed_events = routed_events.saturating_add(1);
                        let packed_pos = ((my as u64 & 0xFFFF) << 16) | (mx as u64 & 0xFFFF);
                        unsafe { sys_send_msg(0, TAG_GUI_INPUT_EVENT, ev_type as u64, packed_pos); }
                    }
                }
            }
            TAG_INPUT_STATUS => {
                let packed_pos = ((mouse.y as u64 & 0xFFFF) << 16) | (mouse.x as u64 & 0xFFFF);
                unsafe { sys_send_msg(0, TAG_INPUT_STATUS_REPLY, routed_events, packed_pos); }
            }
            TAG_SHUTDOWN => {
                print_str("[INPUT] Ring 3 Input Service shutting down safely.\n");
                unsafe { sys_exit(0); }
            }
            _ => {}
        }
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    print_str("[INPUT] FATAL: Panic in Input Service!\n");
    unsafe { sys_exit(1); }
}
