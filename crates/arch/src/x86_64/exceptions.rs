use core::{arch::naked_asm, cell::UnsafeCell};

use cpu::x86_64::idt::Gate;

use crate::x86_64::gdt::KERNEL_CODE;

/// The vector of page faults, which report the faulting address in CR2.
const PAGE_FAULT: u64 = 14;

/// The number of exception vectors, which come first in the IDT.
const EXCEPTIONS: usize = 32;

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

/// The state of the interrupted code, as saved by the CPU and the entry
/// stubs.
#[repr(C)]
#[derive(Debug)]
struct Frame {
    // Pushed by `entry`, in reverse.
    r15: u64,
    r14: u64,
    r13: u64,
    r12: u64,
    r11: u64,
    r10: u64,
    r9: u64,
    r8: u64,
    rbp: u64,
    rdi: u64,
    rsi: u64,
    rdx: u64,
    rcx: u64,
    rbx: u64,
    rax: u64,
    // Pushed by the stub of the vector.
    vector: u64,
    /// Pushed by the CPU for some exceptions, otherwise 0 from the stub.
    error_code: u64,
    // Pushed by the CPU.
    rip: u64,
    cs: u64,
    rflags: u64,
    rsp: u64,
    ss: u64,
}

// The CPU aligns the stack to 16 bytes before pushing its part, and `entry`
// calls the handler right below the frame, where the stack must be aligned.
base::static_assert!(size_of::<Frame>() % 16 == 0);

/// Saves the registers below the vector and error code pushed by a stub,
/// calls the handler, and returns to the interrupted code.
#[unsafe(naked)]
unsafe extern "C" fn entry() {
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
static STUBS: [unsafe extern "C" fn(); EXCEPTIONS] = [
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

/// Handles an exception, which so far is always fatal.
extern "C" fn handle(frame: &mut Frame) {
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

/// The IDT, which all CPUs share.
struct Idt(UnsafeCell<[Gate; 256]>);

// SAFETY: The IDT is only written by `init`, before any CPU loads it.
unsafe impl Sync for Idt {}

static IDT: Idt = Idt(UnsafeCell::new([Gate::MISSING; 256]));

/// Fills the IDT with the exception stubs.
///
/// # Safety
///
/// The caller ensures that this is called once, before any CPU loads the
/// IDT.
pub unsafe fn init() {
    let idt = IDT.0.get();
    for (vector, stub) in STUBS.iter().enumerate() {
        // SAFETY: Ensured by the caller.
        unsafe { (*idt)[vector] = Gate::interrupt(*stub as usize, KERNEL_CODE, 0) };
    }
}

/// Loads the IDT on the current CPU.
///
/// # Safety
///
/// The caller ensures that [`init`] was called, and that the current CPU's
/// GDT is loaded, as the gates select its kernel code segment.
pub unsafe fn load() {
    // SAFETY: The IDT is static and not changed after `init`, and its gates
    // lead to the stubs, ensured by the caller.
    unsafe { cpu::x86_64::idt::load(IDT.0.get()) };
}
