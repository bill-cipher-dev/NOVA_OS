// NOVA_OS - services/auth_server/src/main.rs
//
// خادم التوثيق والأمان (Auth & Security Daemon - PID 202)
// يحرس إصدار أختام القدرات (Capability Badges) في Ring 3.

#![no_std]
#![no_main]

mod token_manager;
mod policy_engine;

use core::panic::PanicInfo;
use token_manager::{TokenManager, ROOT_BADGE};

const SYS_EXIT:       u64 = 1;
const SYS_PRINT_CHAR: u64 = 2;
const SYS_SEND_MSG:   u64 = 18;
const SYS_RECV_MSG:   u64 = 19;

// تاجات IPC لخدمة Auth
const TAG_AUTH_LOGIN:       u64 = 0x0201;
const TAG_AUTH_LOGIN_REPLY: u64 = 0x0202;
const TAG_SHUTDOWN:         u64 = 0x0999;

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
    print_str("[AUTH] Security & Capability Server online (PID 202). Guarding tokens.\n");

    let mut manager = TokenManager::new();

    loop {
        let (tag, _d0, _d1, _badge) = unsafe { sys_recv_msg() };

        match tag {
            TAG_AUTH_LOGIN => {
                let _ = manager.mint(0, ROOT_BADGE, 0x1F);
                unsafe {
                    sys_send_msg(
                        0,
                        TAG_AUTH_LOGIN_REPLY,
                        0xCAFE, // word0
                        0xBABE, // word1
                    );
                }
            }
            TAG_SHUTDOWN => {
                print_str("[AUTH] Security Server shutting down safely.\n");
                unsafe { sys_exit(0); }
            }
            _ => {}
        }
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    print_str("[AUTH] FATAL: Panic in Security Daemon!\n");
    unsafe { sys_exit(1); }
}
