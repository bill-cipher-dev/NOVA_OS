pub const SYS_YIELD: u64 = 0;
pub const SYS_EXIT: u64 = 1;
pub const SYS_PRINT_CHAR: u64 = 2;
pub const SYS_STATUS: u64 = 12;
pub const SYS_KILL: u64 = 13;
pub const SYS_SEND_MSG: u64 = 18;
pub const SYS_RECV_MSG: u64 = 19;
pub const SYS_REVOKE: u64 = 21;

pub const TAG_SENTINEL_ALERT: u64 = 0x0301;
pub const TAG_SENTINEL_ISOLATE: u64 = 0x0302;
pub const TAG_SENTINEL_RECOVER: u64 = 0x0303;
pub const TAG_SHUTDOWN: u64 = 0x0999;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SentinelAction {
    MonitorOnly,
    AlertAndLog,
    IsolateService,
    HaltAndRecover,
}

#[inline(always)]
pub unsafe fn sys_print_char(c: u8) {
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

pub fn print_str(s: &str) {
    for b in s.bytes() {
        unsafe { sys_print_char(b); }
    }
}

#[inline(always)]
pub unsafe fn sys_yield() {
    core::arch::asm!(
        "syscall",
        in("rax") SYS_YIELD,
        lateout("rcx") _,
        lateout("r11") _,
    );
}

#[inline(always)]
pub unsafe fn sys_status(proc_handle: u64) -> u64 {
    let mut ret = SYS_STATUS;
    core::arch::asm!(
        "push rbx",
        "mov rbx, {h}",
        "syscall",
        "pop rbx",
        h = in(reg) proc_handle,
        inout("rax") ret,
        lateout("rcx") _,
        lateout("r11") _,
    );
    ret
}

#[inline(always)]
pub unsafe fn sys_kill(proc_handle: u64) -> u64 {
    let mut ret = SYS_KILL;
    core::arch::asm!(
        "push rbx",
        "mov rbx, {h}",
        "syscall",
        "pop rbx",
        h = in(reg) proc_handle,
        inout("rax") ret,
        lateout("rcx") _,
        lateout("r11") _,
    );
    ret
}

#[inline(always)]
pub unsafe fn sys_revoke(cap_handle: u64) -> u64 {
    let mut ret = SYS_REVOKE;
    core::arch::asm!(
        "push rbx",
        "mov rbx, {h}",
        "syscall",
        "pop rbx",
        h = in(reg) cap_handle,
        inout("rax") ret,
        lateout("rcx") _,
        lateout("r11") _,
    );
    ret
}

#[inline(always)]
pub unsafe fn sys_send_msg(handle: u64, tag: u64, d0: u64, d1: u64) -> u64 {
    let mut ret = SYS_SEND_MSG;
    core::arch::asm!(
        "push rbx",
        "mov rbx, {handle}",
        "syscall",
        "pop rbx",
        handle = in(reg) handle,
        inout("rax") ret,
        in("r10") tag,
        in("rdx") d0,
        in("r8") d1,
        in("r9") 0u64,
        lateout("rcx") _,
        lateout("r11") _,
    );
    ret
}

#[inline(always)]
pub unsafe fn sys_recv_msg(handle: u64, non_blocking: bool) -> (u64, u64, u64, u64, u64) {
    let mut status = SYS_RECV_MSG;
    let tag: u64;
    let d0: u64;
    let d1: u64;
    let badge: u64;
    let nb = if non_blocking { 1u64 } else { 0u64 };
    core::arch::asm!(
        "push rbx",
        "mov rbx, {h}",
        "syscall",
        "mov {tag}, rbx",
        "pop rbx",
        h = in(reg) handle,
        inout("rax") status,
        tag = out(reg) tag,
        inlateout("r10") nb => d0,
        lateout("rdx") d1,
        lateout("r8") badge,
        lateout("rcx") _,
        lateout("r11") _,
    );
    (status, tag, d0, d1, badge)
}

#[inline(always)]
pub unsafe fn sys_exit(code: u64) -> ! {
    core::arch::asm!(
        "mov rbx, {code}",
        "syscall",
        code = in(reg) code,
        in("rax") SYS_EXIT,
        options(noreturn),
    );
}

pub fn policy_action_for_risk(risk_score: u32) -> SentinelAction {
    if risk_score <= 30 {
        SentinelAction::MonitorOnly
    } else if risk_score <= 60 {
        SentinelAction::AlertAndLog
    } else if risk_score <= 85 {
        SentinelAction::IsolateService
    } else {
        SentinelAction::HaltAndRecover
    }
}

pub fn enforce_action(
    ipc_handle: u64,
    proc_handle: u64,
    cap_handle: u64,
    pid: u64,
    risk_score: u32,
) -> SentinelAction {
    let action = policy_action_for_risk(risk_score);
    unsafe {
        match action {
            SentinelAction::MonitorOnly => {}
            SentinelAction::AlertAndLog => {
                let _ = sys_send_msg(ipc_handle, TAG_SENTINEL_ALERT, pid, risk_score as u64);
            }
            SentinelAction::IsolateService => {
                let _ = sys_revoke(cap_handle);
                let _ = sys_send_msg(ipc_handle, TAG_SENTINEL_ISOLATE, pid, risk_score as u64);
            }
            SentinelAction::HaltAndRecover => {
                let _ = sys_revoke(cap_handle);
                let _ = sys_kill(proc_handle);
                let _ = sys_send_msg(ipc_handle, TAG_SENTINEL_RECOVER, pid, risk_score as u64);
            }
        }
    }
    action
}
