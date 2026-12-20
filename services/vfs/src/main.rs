// NOVA_OS - services/vfs/src/main.rs
//
// خادم نظام الملفات الافتراضي (VFS Daemon - PID 201)
// يعمل في مساحة المستخدم بمستوى الامتياز الأدنى (Ring 3, CPL=3).

#![no_std]
#![no_main]

mod inode;
mod ramfs;

use core::panic::PanicInfo;
use ramfs::RamFs;

const SYS_EXIT:       u64 = 1;
const SYS_PRINT_CHAR: u64 = 2;
const SYS_SEND_MSG:   u64 = 18;
const SYS_RECV_MSG:   u64 = 19;

// تاجات الـ IPC لخدمة VFS
const TAG_VFS_LS:       u64 = 0x0101;
const TAG_VFS_LS_REPLY: u64 = 0x0102;
const TAG_VFS_CAT:      u64 = 0x0103;
const TAG_VFS_CAT_REPLY:u64 = 0x0104;
const TAG_SHUTDOWN:     u64 = 0x0999;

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
    print_str("[VFS] Virtual File System Daemon online (PID 201). Ready for IPC queries.\n");

    let mut fs = RamFs::new();
    fs.init_defaults();

    loop {
        let (tag, _d0, _d1, _badge) = unsafe { sys_recv_msg() };

        match tag {
            TAG_VFS_LS => {
                let count = fs.count() as u64;
                unsafe { sys_send_msg(0, TAG_VFS_LS_REPLY, count, 0x400); }
            }
            TAG_VFS_CAT => {
                unsafe {
                    sys_send_msg(
                        0,
                        TAG_VFS_CAT_REPLY,
                        0x4e4f5641, // "NOVA"
                        0x5f4f5321, // "_OS!"
                    );
                }
            }
            TAG_SHUTDOWN => {
                print_str("[VFS] Daemon shutting down safely.\n");
                unsafe { sys_exit(0); }
            }
            _ => {}
        }
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    print_str("[VFS] FATAL: Panic in VFS Daemon!\n");
    unsafe { sys_exit(1); }
}
