pub mod cpu_fault;
pub mod page_fault;

pub use cpu_fault::{divide_error_stub, invalid_opcode_stub, stack_segment_fault_stub};
