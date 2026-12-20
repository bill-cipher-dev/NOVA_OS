#![no_std]
#![no_main]

mod advisor;
mod inference_server;

use core::panic::PanicInfo;
use advisor::SystemAdvisor;
use inference_server::{InferenceRequest, InferenceServer, FEATURE_DIM};

const SYS_EXIT: u64 = 1;
const SYS_PRINT_CHAR: u64 = 2;
const SYS_SEND_MSG: u64 = 18;
const SYS_RECV_MSG: u64 = 19;

const TAG_AI_INFER_REQ: u64 = 0x0401;
const TAG_AI_INFER_REPLY: u64 = 0x0402;
const TAG_SHUTDOWN: u64 = 0x0999;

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

fn unpack_features(packed: u64) -> [i8; FEATURE_DIM] {
    let mut out = [0i8; FEATURE_DIM];
    for i in 0..FEATURE_DIM {
        out[i] = ((packed >> (i * 8)) & 0xFF) as u8 as i8;
    }
    out
}

#[no_mangle]
pub extern "C" fn _start() -> ! {
    print_str("[AI_SVC] Higher-Level AI Inference & Advisor Service online.\n");

    let mut server = InferenceServer::new();
    let mut advisor = SystemAdvisor::new();

    loop {
        let (tag, d0, d1, badge) = unsafe { sys_recv_msg() };
        match tag {
            TAG_AI_INFER_REQ => {
                let req = InferenceRequest {
                    pid: if badge != 0 { badge } else { d0 },
                    features: unpack_features(d1),
                };
                let risk = server.evaluate(&req);
                let advice = advisor.recommend(risk, 0, false);
                unsafe { sys_send_msg(0, TAG_AI_INFER_REPLY, risk as u64, advice as u64); }
            }
            TAG_SHUTDOWN => {
                print_str("[AI_SVC] Shutting down cleanly.\n");
                unsafe { sys_exit(0); }
            }
            _ => {}
        }
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    print_str("[AI_SVC] FATAL: Panic in AI Services!\n");
    unsafe { sys_exit(1); }
}
