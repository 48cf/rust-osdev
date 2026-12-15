use core::arch::asm;

use crate::x86_64::{TablePointer, gdt::Selector};

/// An entry in the IDT.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Gate {
    offset_low: u16,
    selector: u16,
    /// The IST index, the type, the privilege level and the present bit.
    options: u16,
    offset_middle: u16,
    offset_high: u32,
    reserved: u32,
}

base::static_assert!(size_of::<Gate>() == 16);

impl Gate {
    /// A gate that is not present, so that the vector raises a
    /// segment-not-present fault.
    pub const MISSING: Self = Self {
        offset_low: 0,
        selector: 0,
        options: 0,
        offset_middle: 0,
        offset_high: 0,
        reserved: 0,
    };

    /// Returns an interrupt gate, which disables interrupts on entry, to the
    /// kernel code at `handler` in the segment selected by `code_selector`.
    ///
    /// The CPU switches to the IST stack `stack` (1 to 7), or stays on the
    /// current stack if it is 0.
    pub const fn interrupt(handler: usize, code_selector: Selector, stack: u8) -> Self {
        assert!(stack <= 7, "the IST index is out of range");
        Self {
            offset_low: handler as u16,
            selector: code_selector.bits(),
            // Present, privilege level 0, 64-bit interrupt gate.
            options: 0x8e00 | stack as u16,
            offset_middle: (handler >> 16) as u16,
            offset_high: (handler >> 32) as u32,
            reserved: 0,
        }
    }
}

/// Loads `idt` as the current CPU's IDT.
///
/// # Safety
///
/// The caller ensures that `idt` stays alive, in place and unchanged while it
/// is loaded, and that its gates lead to handlers that can handle their
/// vectors.
pub unsafe fn load(idt: *const [Gate]) {
    let pointer = TablePointer::new(idt.cast(), idt.len() * size_of::<Gate>());
    // SAFETY: Ensured by the caller.
    unsafe {
        asm!(
            "lidt [{pointer}]",
            pointer = in(reg) &raw const pointer,
            options(readonly, nostack, preserves_flags),
        )
    };
}
