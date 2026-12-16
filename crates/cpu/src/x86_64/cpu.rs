use core::arch::asm;

use crate::{
    Cpu,
    x86_64::{Arch, msr},
};

const RFLAGS_IF: u64 = 1 << 9;

/// The base of the GS segment, used as the local offset.
const MSR_GS_BASE: u32 = 0xc000_0101;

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

    unsafe fn set_local_offset(offset: usize) {
        // SAFETY: The MSR exists on all x86_64 CPUs and accepts any value,
        // as segment base arithmetic wraps around. GS only points at memory,
        // so writing it cannot violate memory safety by itself.
        unsafe { msr::write(MSR_GS_BASE, offset as u64) };
    }
}
