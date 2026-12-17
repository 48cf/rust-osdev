use core::arch::naked_asm;

use crate::x86_64::exceptions::EXCEPTIONS;

/// The state of the interrupted code, as saved by the CPU and the entry
/// stubs.
#[repr(C)]
#[derive(Debug)]
pub struct Frame {
    // Pushed by `entry`, in reverse.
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
    // Pushed by the stub of the vector.
    pub vector: u64,
    /// Pushed by the CPU for some exceptions, otherwise 0 from the stub.
    pub error_code: u64,
    // Pushed by the CPU.
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

// The CPU aligns the stack to 16 bytes before pushing its part, and `entry`
// calls the handler right below the frame, where the stack must be aligned.
base::static_assert!(size_of::<Frame>() % 16 == 0);

/// Saves the registers below the vector and error code pushed by the stub of
/// an exception or interrupt, calls [`handle`], and returns to the
/// interrupted code.
#[unsafe(naked)]
pub unsafe extern "C" fn entry() {
    naked_asm!(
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
        "mov rdi, rsp",
        // The ABI requires the direction flag to be clear.
        "cld",
        "call {handler}",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop r11",
        "pop r10",
        "pop r9",
        "pop r8",
        "pop rbp",
        "pop rdi",
        "pop rsi",
        "pop rdx",
        "pop rcx",
        "pop rbx",
        "pop rax",
        // Drop the vector and the error code.
        "add rsp, 16",
        "iretq",
        handler = sym handle,
    );
}

/// Hands an exception or an interrupt to its handler.
extern "C" fn handle(frame: &mut Frame) {
    if frame.vector < EXCEPTIONS as u64 {
        crate::x86_64::exceptions::handle(frame);
    } else {
        crate::x86_64::interrupts::handle(frame.vector as u8);
    }
}
