#![no_std]

#[cfg(not(target_os = "none"))]
extern crate std;

cfg_select! {
    all(target_os = "none", target_arch = "aarch64") => {
        pub mod aarch64;
        pub use aarch64::Arch;
    }
    all(target_os = "none", target_arch = "riscv64") => {
        pub mod riscv64;
        pub use riscv64::Arch;
    }
    all(target_os = "none", target_arch = "x86_64") => {
        pub mod x86_64;
        pub use x86_64::Arch;
    }
    not(target_os = "none") => {
        pub mod host;
        pub use host::Arch;
    }
    _ => {
        compile_error!("Unsupported architecture");
    }
}

base::assert_impl!(Arch: Mmu, Cpu);

/// A value that can be read from and written to the current CPU's local
/// memory with a single instruction, so that the access is not split if the
/// code moves to another CPU.
///
/// The memory accessed is at the address plus the current CPU's local
/// offset, see [`Cpu::set_local_offset`].
///
/// Implemented for integers up to the size of a pointer, and pointers.
pub trait LocalValue: Copy + private::Sealed {
    /// Reads the value at `address` plus the current CPU's local offset.
    ///
    /// # Safety
    ///
    /// The caller ensures that the memory there is valid for reads of
    /// `Self`, aligned, initialized, and not written by other CPUs.
    unsafe fn local_read(address: *const Self) -> Self;

    /// Writes `value` to `address` plus the current CPU's local offset.
    ///
    /// # Safety
    ///
    /// The caller ensures that the memory there is valid for writes of
    /// `Self`, aligned, and not accessed by other CPUs or through
    /// references.
    unsafe fn local_write(address: *mut Self, value: Self);
}

mod private {
    pub trait Sealed {}

    impl Sealed for u8 {}
    impl Sealed for u16 {}
    impl Sealed for u32 {}
    impl Sealed for u64 {}
    impl Sealed for usize {}

    impl<T> Sealed for *const T {}
    impl<T> Sealed for *mut T {}
}

// Pointers are accessed as `usize`s, with exposed provenance.

impl<T> LocalValue for *const T {
    #[inline]
    unsafe fn local_read(address: *const Self) -> Self {
        // SAFETY: Ensured by the caller, pointers are `usize`s.
        let address = unsafe { usize::local_read(address.cast()) };
        core::ptr::with_exposed_provenance(address)
    }

    #[inline]
    unsafe fn local_write(address: *mut Self, value: Self) {
        // SAFETY: Ensured by the caller, pointers are `usize`s.
        unsafe { usize::local_write(address.cast(), value.expose_provenance()) };
    }
}

impl<T> LocalValue for *mut T {
    #[inline]
    unsafe fn local_read(address: *const Self) -> Self {
        // SAFETY: Ensured by the caller, pointers are `usize`s.
        let address = unsafe { usize::local_read(address.cast()) };
        core::ptr::with_exposed_provenance_mut(address)
    }

    #[inline]
    unsafe fn local_write(address: *mut Self, value: Self) {
        // SAFETY: Ensured by the caller, pointers are `usize`s.
        unsafe { usize::local_write(address.cast(), value.expose_provenance()) };
    }
}

pub trait MmuEntry: Sized + Copy {
    /// Returns whether the entry is marked as present.
    fn is_present(self) -> bool;
}

pub trait Mmu {
    type Entry: MmuEntry;

    /// The log2 of the size of a page.
    const PAGE_SHIFT: u32;
    /// The size of a page.
    const PAGE_SIZE: u64 = 1 << Self::PAGE_SHIFT;
}

base::static_assert!(Arch::PAGE_SIZE == 1 << Arch::PAGE_SHIFT);

pub trait Cpu {
    /// Saved state of the delivery of external interrupts.
    type InterruptState: Copy;

    /// Halts the execution.
    fn halt();

    /// Halts the execution and never returns.
    fn halt_loop() -> !;

    /// Returns whether delivery of external interrupts is enabled.
    fn interrupts_enabled() -> bool;

    /// Disables delivery of external interrupts and returns the previous state.
    fn disable_interrupts() -> Self::InterruptState;

    /// Enables delivery of external interrupts.
    ///
    /// Enabling interrupts while holding a lock that is also taken by an
    /// interrupt handler may deadlock, but this is not a safety requirement.
    ///
    /// # Safety
    ///
    /// The caller ensures that the interrupt handlers are set up, and that
    /// no code on this CPU relies on interrupts being disabled for memory
    /// safety, as an interrupt may be delivered immediately after this call.
    unsafe fn enable_interrupts();

    /// Enables delivery of external interrupts and halts until the next one,
    /// so that no interrupt can be delivered in between.
    ///
    /// This allows checking for work with interrupts disabled before halting,
    /// without missing the wakeup of an interrupt that arrives in between.
    ///
    /// # Safety
    ///
    /// See [`Self::enable_interrupts`].
    unsafe fn enable_interrupts_and_halt();

    /// Restores delivery of external interrupts to a state returned by
    /// [`Self::disable_interrupts`].
    ///
    /// States must be restored in the reverse order they were saved in,
    /// otherwise interrupts may be enabled too early. A state with interrupts
    /// disabled does nothing.
    ///
    /// # Safety
    ///
    /// The caller ensures that the state was saved on the current CPU and,
    /// if it has interrupts enabled, the requirements of
    /// [`Self::enable_interrupts`].
    unsafe fn restore_interrupts(state: Self::InterruptState);

    /// Makes `offset` the current CPU's local offset, which [`LocalValue`]
    /// accesses add to their address.
    ///
    /// # Safety
    ///
    /// The caller ensures that this does not invalidate code that relies on
    /// the current offset, e.g. to find the CPU's copies of variables.
    unsafe fn set_local_offset(offset: usize);
}
