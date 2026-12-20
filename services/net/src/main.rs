#![no_std]
#![no_main]

mod e1000;
mod protocol;

use core::panic::PanicInfo;
use e1000::E1000Device;

const SYS_EXIT: u64 = 1;
const SYS_PRINT_CHAR: u64 = 2;
const SYS_SEND_MSG: u64 = 18;
const SYS_RECV_MSG: u64 = 19;
const SYS_NET_PACKET_OP: u64 = 35;

const TAG_NET_STATUS: u64 = 0x0301;
const TAG_NET_STATUS_REPLY: u64 = 0x0302;
const TAG_NET_PING: u64 = 0x0303;
const TAG_NET_PING_REPLY: u64 = 0x0304;
const TAG_NET_ENABLE: u64 = 0x0307;
const TAG_NET_DISABLE: u64 = 0x0308;
const TAG_NET_IDLE_TICK: u64 = 0x0309;
const TAG_NET_DENIED: u64 = 0x030F;
const TAG_SHUTDOWN: u64 = 0x0999;
const NET_IDLE_LIMIT: u32 = 10;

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
unsafe fn sys_net_op(op: u64, cap_handle: u64) -> u64 {
    let mut ret = SYS_NET_PACKET_OP;
    core::arch::asm!(
        "push rbx",
        "mov rbx, {op}",
        "syscall",
        "pop rbx",
        op = in(reg) op,
        inout("rax") ret,
        in("r10") cap_handle,
        lateout("rcx") _,
        lateout("r11") _,
    );
    ret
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
    print_str("[NET] Network Service Daemon online (PID 204). Policy: ON-DEMAND DORMANT.\n");

    let mut nic = E1000Device::new();
    nic.init();
    let mut net_enabled = false;
    let mut idle_ticks: u32 = 0;

    loop {
        let (tag, d0, _d1, badge) = unsafe { sys_recv_msg() };

        match tag {
            TAG_NET_STATUS => {
                let kernel_active = unsafe { sys_net_op(0, 0) } == 1;
                if !kernel_active {
                    net_enabled = false;
                    nic.link_up = false;
                }
                let status_val = if net_enabled && nic.link_up { 1u64 } else { 0u64 };
                let counts = ((nic.tx_count as u64) << 32) | (nic.rx_count as u64);
                unsafe { sys_send_msg(0, TAG_NET_STATUS_REPLY, status_val, counts); }
            }
            TAG_NET_ENABLE => {
                if badge != 0 && unsafe { sys_net_op(1, d0) } == 0 {
                    net_enabled = true;
                    nic.link_up = true;
                    idle_ticks = 0;
                    print_str("[NET] On-Demand Network ENABLED by capability.\n");
                    unsafe { sys_send_msg(0, TAG_NET_STATUS_REPLY, 1, 0); }
                } else {
                    unsafe { sys_send_msg(0, TAG_NET_DENIED, 0, 0); }
                }
            }
            TAG_NET_DISABLE => {
                let _ = unsafe { sys_net_op(2, d0) };
                net_enabled = false;
                nic.link_up = false;
                idle_ticks = 0;
                print_str("[NET] On-Demand Network LOCKED (DORMANT).\n");
                unsafe { sys_send_msg(0, TAG_NET_STATUS_REPLY, 0, 0); }
            }
            TAG_NET_IDLE_TICK => {
                if net_enabled {
                    idle_ticks = idle_ticks.saturating_add(1);
                    let kernel_active = unsafe { sys_net_op(0, 0) } == 1;
                    if !kernel_active || idle_ticks >= NET_IDLE_LIMIT {
                        let _ = unsafe { sys_net_op(2, d0) };
                        net_enabled = false;
                        nic.link_up = false;
                        idle_ticks = 0;
                        print_str("[NET] On-Demand Network AUTO-DISABLED on idle.\n");
                        unsafe { sys_send_msg(0, TAG_NET_STATUS_REPLY, 0, 0); }
                    }
                }
            }
            TAG_NET_PING => {
                if !net_enabled || !nic.link_up || unsafe { sys_net_op(3, d0) } != 0 {
                    net_enabled = false;
                    nic.link_up = false;
                    unsafe { sys_send_msg(0, TAG_NET_DENIED, 0, 0); }
                } else {
                    idle_ticks = 0;
                    let pkt = [0u8; 64];
                    nic.send_packet(&pkt);
                    let _ = nic.receive_packet();
                    unsafe { sys_send_msg(0, TAG_NET_PING_REPLY, 1, 0x100020f); }
                }
            }
            TAG_SHUTDOWN => {
                print_str("[NET] Network Daemon shutting down safely.\n");
                unsafe { sys_exit(0); }
            }
            _ => {}
        }
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    print_str("[NET] FATAL: Panic in Network Daemon!\n");
    unsafe { sys_exit(1); }
}
