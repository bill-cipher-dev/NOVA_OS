use crate::ai_core::GLOBAL_AUDIT_PIPELINE;
use crate::serial::Serial;

#[repr(C)]
pub struct PageFaultRegs {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rbp: u64,
    pub rdi: u64,
    pub rsi: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rbx: u64,
    pub rax: u64,
    pub error_code: u64,
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageFaultKind {
    NullPointerGuard,
    StackGuardOverflow,
    NxExecutionAttempt,
    WriteProtectionViolation,
    UserAccessViolation,
    NonPresentPage,
}

pub fn classify_page_fault(faulting_addr: u64, error_code: u64, is_user: bool) -> PageFaultKind {
    let present = (error_code & (1 << 0)) != 0;
    let write = (error_code & (1 << 1)) != 0;
    let user_mode = (error_code & (1 << 2)) != 0;
    let instr_fetch = (error_code & (1 << 4)) != 0;

    if faulting_addr < crate::paging::PAGE_SIZE {
        return PageFaultKind::NullPointerGuard;
    }

    if instr_fetch {
        return PageFaultKind::NxExecutionAttempt;
    }

    let kernel_stack_guard = crate::paging::STACK_VIRT_BASE.saturating_sub(crate::paging::PAGE_SIZE);
    let ring3_stack_guard = crate::usermode::RING3_STACK_VIRT_BASE.saturating_sub(crate::paging::PAGE_SIZE);
    if (faulting_addr >= kernel_stack_guard && faulting_addr < crate::paging::STACK_VIRT_BASE)
        || (faulting_addr >= ring3_stack_guard && faulting_addr < crate::usermode::RING3_STACK_VIRT_BASE)
    {
        return PageFaultKind::StackGuardOverflow;
    }

    if present && write {
        return PageFaultKind::WriteProtectionViolation;
    }
    if present && (user_mode || is_user) {
        return PageFaultKind::UserAccessViolation;
    }
    PageFaultKind::NonPresentPage
}

fn kind_label(kind: PageFaultKind) -> &'static str {
    match kind {
        PageFaultKind::NullPointerGuard => "NULL_GUARD",
        PageFaultKind::StackGuardOverflow => "STACK_OVERFLOW",
        PageFaultKind::NxExecutionAttempt => "NX_EXEC_VIOLATION",
        PageFaultKind::WriteProtectionViolation => "WRITE_PROT",
        PageFaultKind::UserAccessViolation => "USER_ACCESS_PROT",
        PageFaultKind::NonPresentPage => "NON_PRESENT",
    }
}

#[no_mangle]
pub extern "C" fn page_fault_handler_rust(regs: *mut PageFaultRegs, error_code: u64) {
    let faulting_address: u64;
    unsafe {
        core::arch::asm!("mov {}, cr2", out(reg) faulting_address);
    }

    let cs = unsafe { (*regs).cs };
    let rip = unsafe { (*regs).rip };
    let rsp = unsafe { (*regs).rsp };
    let is_user = (cs & 3) == 3;
    let kind = classify_page_fault(faulting_address, error_code, is_user);

    if matches!(
        kind,
        PageFaultKind::NullPointerGuard
            | PageFaultKind::StackGuardOverflow
            | PageFaultKind::NxExecutionAttempt
            | PageFaultKind::WriteProtectionViolation
    ) {
        GLOBAL_AUDIT_PIPELINE.lock().log_decision(
            if is_user { 1 } else { 0 },
            90,
            2,
            kind_label(kind),
        );
    }

    if !is_user {
        let mut com1 = Serial::new();
        com1.write_str("[NOVA_OS] FATAL: Kernel #PF (");
        com1.write_str(kind_label(kind));
        com1.write_str(") at 0x");
        com1.write_hex64(faulting_address);
        com1.write_str(", error_code=0x");
        com1.write_hex64(error_code);
        com1.write_str(", rip=0x");
        com1.write_hex64(rip);
        com1.write_str(", rsp=0x");
        com1.write_hex64(rsp);
        com1.write_str(". Halting.\n");
        loop {
            unsafe {
                core::arch::asm!("cli; hlt");
            }
        }
    }

    unsafe {
        let mut com1 = Serial::new();
        let proc = crate::scheduler::current_process();

        if let Some(ep_obj) = proc.fault_endpoint {
            proc.fault_addr = faulting_address;
            proc.fault_code = error_code;
            proc.fault_rip = rip;

            com1.write_str("  [#PF] User fault (");
            com1.write_str(kind_label(kind));
            com1.write_str(") at 0x");
            com1.write_hex64(faulting_address);
            com1.write_str(" (IP=0x");
            com1.write_hex64(rip);
            com1.write_str(") -> notifying Pager\n");

            let registry_opt: &mut Option<crate::ipc::EndpointRegistry> =
                &mut *(&raw mut crate::ipc::ENDPOINT_REGISTRY);
            if let Some(registry) = registry_opt.as_mut() {
                crate::ALLOCATOR.use_kernel_heap();
                let msg = crate::ipc::Message::new(alloc::vec![b'F']);
                let _ = registry.send_raw(ep_obj, msg);
                crate::scheduler::unblock_first_waiting(ep_obj);
            }

            crate::scheduler::block_current_process(ep_obj);

            let proc = crate::scheduler::current_process();
            crate::paging::switch_to(proc.page_table_phys);
            crate::ALLOCATOR.set_current_heap(&proc.heap as *const _);
        } else {
            com1.write_str("  [#PF] Unhandled user fault (");
            com1.write_str(kind_label(kind));
            com1.write_str(") at 0x");
            com1.write_hex64(faulting_address);
            com1.write_str(" -> terminating PID 0x");
            com1.write_hex64(proc.pid);
            com1.write_str("\n");
            crate::scheduler::exit_current_process();
        }
    }
}
