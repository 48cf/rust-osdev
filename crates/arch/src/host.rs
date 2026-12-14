use core::cell::Cell;

#[cfg(loom)]
use loom::thread_local;
#[cfg(not(loom))]
use std::thread_local;

use crate::{Cpu, Mmu, MmuEntry};

thread_local! {
    /// Whether the current thread pretends to have interrupts enabled.
    // The loom version of the macro does not accept a `const` initializer.
    #[allow(clippy::missing_const_for_thread_local)]
    static INTERRUPTS_ENABLED: Cell<bool> = Cell::new(true);
}

pub struct Arch;

#[derive(Clone, Copy)]
pub struct PageTableEntry(u64);

impl MmuEntry for PageTableEntry {
    fn is_present(self) -> bool {
        self.0 & 1 != 0
    }
}

impl Mmu for Arch {
    type Entry = PageTableEntry;

    fn get_page_size() -> usize {
        4096
    }
}

impl Cpu for Arch {
    /// Whether interrupts were enabled.
    type InterruptState = bool;

    fn halt() {
        std::thread::yield_now();
    }

    fn halt_loop() -> ! {
        loop {
            std::thread::park();
        }
    }

    fn interrupts_enabled() -> bool {
        INTERRUPTS_ENABLED.with(Cell::get)
    }

    fn disable_interrupts() -> Self::InterruptState {
        INTERRUPTS_ENABLED.with(|enabled| enabled.replace(false))
    }

    unsafe fn enable_interrupts() {
        INTERRUPTS_ENABLED.with(|enabled| enabled.set(true));
    }

    unsafe fn enable_interrupts_and_halt() {
        // SAFETY: Ensured by the caller.
        unsafe { Self::enable_interrupts() };
        Self::halt();
    }

    unsafe fn restore_interrupts(state: Self::InterruptState) {
        // Like on hardware, a state with interrupts disabled does nothing,
        // so that misuse behaves the same in tests.
        if state {
            // SAFETY: Ensured by the caller.
            unsafe { Self::enable_interrupts() };
        }
    }
}
