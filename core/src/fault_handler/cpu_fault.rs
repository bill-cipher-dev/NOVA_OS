use crate::ai_core::GLOBAL_AUDIT_PIPELINE;
use crate::serial::Serial;

#[no_mangle]
pub extern "C" fn breakpoint_handler_rust() {
    let mut com1 = Serial::new();
    com1.write_str("  [IDT] Breakpoint exception (#BP) caught -- execution will continue.\n");
}

#[no_mangle]
pub extern "C" fn double_fault_handler_rust(error_code: u64) -> ! {
    let mut com1 = Serial::new();
    let cr2: u64;
    unsafe {
        core::arch::asm!("mov {}, cr2", out(reg) cr2);
    }
    GLOBAL_AUDIT_PIPELINE.lock().log_decision(0, 100, 3, "DOUBLE_FAULT");
    com1.write_str("[NOVA_OS] FATAL: Double Fault (#DF), error_code=0x");
    com1.write_hex64(error_code);
    com1.write_str(", CR2=0x");
    com1.write_hex64(cr2);
    com1.write_str(". Halting.\n");
    loop {
        unsafe {
            core::arch::asm!("cli; hlt");
        }
    }
}

#[no_mangle]
pub extern "C" fn general_protection_fault_handler_rust(error_code: u64) -> ! {
    let mut com1 = Serial::new();
    let cr2: u64;
    unsafe {
        core::arch::asm!("mov {}, cr2", out(reg) cr2);
    }
    GLOBAL_AUDIT_PIPELINE.lock().log_decision(0, 95, 3, "GP_FAULT");
    com1.write_str("[NOVA_OS] FATAL: General Protection Fault (#GP), error_code=0x");
    com1.write_hex64(error_code);
    com1.write_str(", CR2=0x");
    com1.write_hex64(cr2);
    com1.write_str(". Halting.\n");
    loop {
        unsafe {
            core::arch::asm!("cli; hlt");
        }
    }
}

core::arch::global_asm!(
    ".global divide_error_stub",
    "divide_error_stub:",
    "push 0",
    "jmp cpu_noerr_common",
    ".global invalid_opcode_stub",
    "invalid_opcode_stub:",
    "push 6",
    "jmp cpu_noerr_common",
    "cpu_noerr_common:",
    "push rax",
    "push rbx",
    "push rcx",
    "push rdx",
    "push rsi",
    "push rdi",
    "push rbp",
    "push r8",
    "push r9",
    "push r10",
    "push r11",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "mov rdi, [rsp + 120]",
    "mov rsi, [rsp + 128]",
    "call cpu_exception_handler_rust",
    "1:",
    "cli",
    "hlt",
    "jmp 1b",
);

core::arch::global_asm!(
    ".global stack_segment_fault_stub",
    "stack_segment_fault_stub:",
    "push rax",
    "push rbx",
    "push rcx",
    "push rdx",
    "push rsi",
    "push rdi",
    "push rbp",
    "push r8",
    "push r9",
    "push r10",
    "push r11",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "mov rdi, 12",
    "mov rsi, [rsp + 120]",
    "mov rdx, [rsp + 128]",
    "call cpu_exception_err_handler_rust",
    "1:",
    "cli",
    "hlt",
    "jmp 1b",
);

extern "C" {
    pub fn divide_error_stub();
    pub fn invalid_opcode_stub();
    pub fn stack_segment_fault_stub();
}

#[no_mangle]
pub extern "C" fn cpu_exception_handler_rust(vector: u64, rip: u64) -> ! {
    let mut com1 = Serial::new();
    let label = match vector {
        0 => "DIVIDE_ERROR (#DE)",
        6 => "INVALID_OPCODE (#UD)",
        _ => "CPU_EXCEPTION",
    };
    GLOBAL_AUDIT_PIPELINE.lock().log_decision(0, 95, 3, label);
    com1.write_str("[NOVA_OS] FATAL CPU Exception: ");
    com1.write_str(label);
    com1.write_str(" at RIP=0x");
    com1.write_hex64(rip);
    com1.write_str(". Halting.\n");
    loop {
        unsafe {
            core::arch::asm!("cli; hlt");
        }
    }
}

#[no_mangle]
pub extern "C" fn cpu_exception_err_handler_rust(vector: u64, error_code: u64, rip: u64) -> ! {
    let mut com1 = Serial::new();
    GLOBAL_AUDIT_PIPELINE.lock().log_decision(0, 95, 3, "STACK_SEGMENT_FAULT");
    com1.write_str("[NOVA_OS] FATAL CPU Exception vector=0x");
    com1.write_hex64(vector);
    com1.write_str(", error_code=0x");
    com1.write_hex64(error_code);
    com1.write_str(", RIP=0x");
    com1.write_hex64(rip);
    com1.write_str(". Halting.\n");
    loop {
        unsafe {
            core::arch::asm!("cli; hlt");
        }
    }
}
