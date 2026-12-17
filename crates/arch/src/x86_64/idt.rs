use core::cell::UnsafeCell;

use cpu::x86_64::idt::Gate;

use crate::x86_64::{
    exceptions::{EXCEPTIONS, STUBS as EXCEPTION_STUBS},
    gdt::KERNEL_CODE,
    interrupts::STUBS as INTERRUPT_STUBS,
};

/// The IDT, which all CPUs share.
struct Idt(UnsafeCell<[Gate; 256]>);

// SAFETY: The IDT is only written by `init`, before any CPU loads it.
unsafe impl Sync for Idt {}

static IDT: Idt = Idt(UnsafeCell::new([Gate::MISSING; 256]));

/// Fills the IDT with the stubs of the exceptions and interrupts.
///
/// # Safety
///
/// The caller ensures that this is called once, before any CPU loads the
/// IDT.
pub unsafe fn init() {
    let idt = IDT.0.get();
    for (vector, stub) in EXCEPTION_STUBS.iter().enumerate().chain(
        INTERRUPT_STUBS
            .as_flattened()
            .iter()
            .enumerate()
            .map(|(index, stub)| (EXCEPTIONS + index, stub)),
    ) {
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
