use core::cell::Cell;

#[cfg(loom)]
use loom::thread_local;
#[cfg(not(loom))]
use std::thread_local;

use crate::{Cpu, LocalValue, Mmu, MmuEntry};

// The loom version of the macro does not accept a `const` initializer.
thread_local! {
    /// Whether the current thread pretends to have interrupts enabled.
    #[allow(clippy::missing_const_for_thread_local)]
    static INTERRUPTS_ENABLED: Cell<bool> = Cell::new(true);

    /// The local offset of the current thread, which acts as a CPU.
    #[allow(clippy::missing_const_for_thread_local)]
    static LOCAL_OFFSET: Cell<usize> = Cell::new(0);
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

    // The value that tests compute with, deliberately the same as on
    // x86_64, and not the page size of the host itself.
    const PAGE_SHIFT: u32 = 12;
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

    unsafe fn set_local_offset(offset: usize) {
        LOCAL_OFFSET.with(|local| local.set(offset));
    }
}

/// Returns the address plus the current thread's local offset.
fn local<T>(address: *const T) -> *mut T {
    let offset = LOCAL_OFFSET.with(Cell::get);
    core::ptr::with_exposed_provenance_mut(address.addr().wrapping_add(offset))
}

macro_rules! impl_local_value {
    ($($type:ty),*) => {
        $(
            impl LocalValue for $type {
                #[inline]
                unsafe fn local_read(address: *const Self) -> Self {
                    // SAFETY: Ensured by the caller.
                    unsafe { local(address).read() }
                }

                #[inline]
                unsafe fn local_write(address: *mut Self, value: Self) {
                    // SAFETY: Ensured by the caller.
                    unsafe { local(address).write(value) };
                }
            }
        )*
    };
}

impl_local_value!(u8, u16, u32, u64, usize);
