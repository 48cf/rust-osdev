use core::arch::naked_asm;

use crate::x86_64::entry::{Frame, entry};

/// The vector of NMIs, which also stop CPUs, see [`smp::Ipi::Stop`].
const NMI: u64 = 2;
/// The vector of page faults, which report the faulting address in CR2.
const PAGE_FAULT: u64 = 14;

/// The number of exception vectors, which come first in the IDT.
pub const EXCEPTIONS: usize = 32;

/// The names of the exceptions, by vector.
const NAMES: [&str; EXCEPTIONS] = [
    "Division error (#DE)",
    "Debug exception (#DB)",
    "Non-maskable interrupt (NMI)",
    "Breakpoint (#BP)",
    "Overflow (#OF)",
    "Bound range exceeded (#BR)",
    "Invalid opcode (#UD)",
    "Device not available (#NM)",
    "Double fault (#DF)",
    "Coprocessor segment overrun",
    "Invalid TSS (#TS)",
    "Segment not present (#NP)",
    "Stack-segment fault (#SS)",
    "General protection fault (#GP)",
    "Page fault (#PF)",
    "Reserved exception 15",
    "x87 floating-point exception (#MF)",
    "Alignment check (#AC)",
    "Machine check (#MC)",
    "SIMD floating-point exception (#XM)",
    "Virtualization exception (#VE)",
    "Control protection exception (#CP)",
    "Reserved exception 22",
    "Reserved exception 23",
    "Reserved exception 24",
    "Reserved exception 25",
    "Reserved exception 26",
    "Reserved exception 27",
    "Hypervisor injection exception (#HV)",
    "VMM communication exception (#VC)",
    "Security exception (#SX)",
    "Reserved exception 31",
];

/// Returns the entry stub of an exception vector, which pushes the vector
/// and, if the CPU does not push an error code for it, a 0 in its place.
macro_rules! stub {
    ($vector:literal) => {
        stub!($vector, "push 0")
    };
    ($vector:literal, has_error_code) => {
        stub!($vector, "")
    };
    ($vector:literal, $push_error_code:literal) => {{
        #[unsafe(naked)]
        unsafe extern "C" fn stub() {
            naked_asm!(
                $push_error_code,
                concat!("push ", $vector),
                "jmp {entry}",
                entry = sym entry,
            );
        }
        stub as unsafe extern "C" fn()
    }};
}

/// The entry stubs of the exception vectors.
pub static STUBS: [unsafe extern "C" fn(); EXCEPTIONS] = [
    stub!(0),
    stub!(1),
    stub!(2),
    stub!(3),
    stub!(4),
    stub!(5),
    stub!(6),
    stub!(7),
    stub!(8, has_error_code),
    stub!(9),
    stub!(10, has_error_code),
    stub!(11, has_error_code),
    stub!(12, has_error_code),
    stub!(13, has_error_code),
    stub!(14, has_error_code),
    stub!(15),
    stub!(16),
    stub!(17, has_error_code),
    stub!(18),
    stub!(19),
    stub!(20),
    stub!(21, has_error_code),
    stub!(22),
    stub!(23),
    stub!(24),
    stub!(25),
    stub!(26),
    stub!(27),
    stub!(28),
    stub!(29, has_error_code),
    stub!(30, has_error_code),
    stub!(31),
];

/// Handles an exception, which so far is always fatal, unless it is an NMI
/// that stops the CPU.
pub fn handle(frame: &mut Frame) {
    if frame.vector == NMI && smp::is_stopping() {
        smp::received(smp::Ipi::Stop);
    }

    let name = NAMES
        .get(frame.vector as usize)
        .unwrap_or(&"Unknown exception");
    klog::error!(
        "RAX {:#018x} RBX {:#018x} RCX {:#018x} RDX {:#018x}",
        frame.rax,
        frame.rbx,
        frame.rcx,
        frame.rdx,
    );
    klog::error!(
        "RSI {:#018x} RDI {:#018x} RBP {:#018x} RSP {:#018x}",
        frame.rsi,
        frame.rdi,
        frame.rbp,
        frame.rsp,
    );
    klog::error!(
        " R8 {:#018x}  R9 {:#018x} R10 {:#018x} R11 {:#018x}",
        frame.r8,
        frame.r9,
        frame.r10,
        frame.r11,
    );
    klog::error!(
        "R12 {:#018x} R13 {:#018x} R14 {:#018x} R15 {:#018x}",
        frame.r12,
        frame.r13,
        frame.r14,
        frame.r15,
    );
    klog::error!(
        "RIP {:#018x} RFLAGS {:#x} CS {:#x} SS {:#x}",
        frame.rip,
        frame.rflags,
        frame.cs,
        frame.ss,
    );
    if frame.vector == PAGE_FAULT {
        panic!(
            "{name} at {:#x}, error code {:#x}, accessing {}",
            frame.rip,
            frame.error_code,
            cpu::x86_64::regs::Cr2::read(),
        );
    }
    panic!(
        "{name} at {:#x}, error code {:#x}",
        frame.rip, frame.error_code,
    );
}
