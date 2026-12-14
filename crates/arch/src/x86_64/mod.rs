use core::arch::asm;

use crate::{Cpu, Mmu, MmuEntry};

pub mod port;

/// The interrupt flag in RFLAGS.
const RFLAGS_IF: u64 = 1 << 9;

pub struct Arch;

#[derive(Clone, Copy)]
pub struct PageTableEntry(u64);

impl MmuEntry for PageTableEntry {
    fn is_present(self) -> bool {
        todo!()
    }
}

impl Mmu for Arch {
    type Entry = PageTableEntry;

    fn get_page_size() -> usize {
        todo!()
    }
}

impl Arch {
    fn rflags() -> u64 {
        let rflags;
        // SAFETY: Reading RFLAGS has no side effects.
        unsafe { asm!("pushfq", "pop {}", out(reg) rflags, options(nomem, preserves_flags)) };
        rflags
    }
}

impl Cpu for Arch {
    /// Whether interrupts were enabled.
    type InterruptState = bool;

    fn halt() {
        // `hlt` must not be marked `nomem`, as the interrupt handler that
        // ends the halt may write to memory the compiler would cache.
        //
        // SAFETY: Halting only waits for the next interrupt.
        unsafe { asm!("hlt", options(nostack, preserves_flags)) };
    }

    fn halt_loop() -> ! {
        loop {
            Self::halt();
        }
    }

    fn interrupts_enabled() -> bool {
        Self::rflags() & RFLAGS_IF != 0
    }

    fn disable_interrupts() -> Self::InterruptState {
        let enabled = Self::interrupts_enabled();
        // `cli` must not be marked `nomem`, so that the compiler does not
        // move memory accesses out of the section with interrupts disabled.
        //
        // SAFETY: Disabling interrupts cannot violate memory safety.
        unsafe { asm!("cli", options(nostack, preserves_flags)) };
        enabled
    }

    unsafe fn enable_interrupts() {
        // `sti` must not be marked `nomem`, so that the compiler does not
        // move memory accesses out of the section with interrupts disabled.
        //
        // SAFETY: Ensured by the caller.
        unsafe { asm!("sti", options(nostack, preserves_flags)) };
    }

    unsafe fn enable_interrupts_and_halt() {
        // `sti` only takes effect after the next instruction,
        // so no interrupt can be delivered before `hlt`.
        //
        // SAFETY: Ensured by the caller.
        unsafe { asm!("sti", "hlt", options(nostack, preserves_flags)) };
    }

    unsafe fn restore_interrupts(state: Self::InterruptState) {
        if state {
            // SAFETY: Ensured by the caller.
            unsafe { Self::enable_interrupts() };
        }
    }
}
