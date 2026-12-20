#![no_std]
#![no_main]

mod ai_hooks;
mod behavior_scanner;
mod shadow_manager;
mod watchdog;

use core::panic::PanicInfo;
use ai_hooks::{print_str, sys_exit, sys_recv_msg, sys_yield, SentinelAction, TAG_SHUTDOWN};
use behavior_scanner::BehaviorScanner;
use shadow_manager::ShadowManager;
use watchdog::Watchdog;

const IPC_ENDPOINT_HANDLE: u64 = 0;

#[no_mangle]
pub extern "C" fn _start() -> ! {
    print_str("[SENTINEL] Userland Immune Service online (PID 300).\n");

    // PIDs aligned with .config/kernel_security.policy allowed_pids
    let mut wd = Watchdog::new(16);
    wd.register(201, 1, 1); // vfs_daemon
    wd.register(202, 2, 2); // auth_daemon
    wd.register(203, 3, 3); // userland_shell

    let mut scanner = BehaviorScanner::new();
    let mut shadows = ShadowManager::new();
    shadows.register_pair(201, 211, 1, 4);
    shadows.register_pair(202, 212, 2, 5);

    loop {
        let (status, tag, d0, d1, badge) = unsafe { sys_recv_msg(IPC_ENDPOINT_HANDLE, true) };
        if status == 0 {
            if tag == TAG_SHUTDOWN {
                print_str("[SENTINEL] Immune daemon shutting down safely.\n");
                unsafe { sys_exit(0); }
            }
            let pid = if badge != 0 { badge } else { d0 };
            let risk = scanner.record_telemetry(pid, (d1 & 0xFFFF) as u32, ((d1 >> 16) & 0xFFFF) as u32, 1, false);
            let act = ai_hooks::enforce_action(IPC_ENDPOINT_HANDLE, 0, 0, pid, risk);
            if matches!(act, SentinelAction::IsolateService | SentinelAction::HaltAndRecover) {
                shadows.mark_quarantined(pid);
                let _ = shadows.promote_shadow(pid);
            }
        }

        if let Some((pid, proc_h, cap_h)) = wd.poll_all() {
            let risk = scanner.record_telemetry(pid, 0, 0, 0, true);
            if risk >= 61 {
                let _ = ai_hooks::enforce_action(IPC_ENDPOINT_HANDLE, proc_h, cap_h, pid, risk);
                let _ = shadows.promote_shadow(pid);
            }
        }

        unsafe { sys_yield(); }
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    print_str("[SENTINEL] FATAL: Panic in Sentinel Watchdog!\n");
    unsafe { sys_exit(1); }
}
