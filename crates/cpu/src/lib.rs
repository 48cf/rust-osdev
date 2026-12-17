#![no_std]
#![feature(get_set_bit)]

#[cfg(not(target_os = "none"))]
extern crate std;

use base::{PhysicalAddress, VirtualAddress};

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

mod paging;

pub use paging::{Caching, PageFlags, PageTableEntry};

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

/// A memory management unit with radix page tables: tables of 8-byte
/// entries, each table is the size of a page with a number of levels
/// chosen at runtime.
///
/// Levels are numbered from the lowest, so that level 0 maps pages, and
/// a leaf at level `n` maps a block of `PAGE_SIZE << (n * LEVEL_SHIFT)`
/// bytes.
pub trait Mmu {
    /// The log2 of the size of a page.
    const PAGE_SHIFT: u32;
    /// The size of a page.
    const PAGE_SIZE: u64 = 1 << Self::PAGE_SHIFT;
    /// The log2 of the number of entries in a page table.
    const LEVEL_SHIFT: u32;

    /// Returns the number of levels of the page tables.
    fn num_levels() -> u32;

    /// Returns whether an entry at `level` can map a page.
    fn leaf_allowed(level: u32) -> bool;

    /// Returns whether `address` lies in the address space of a page table
    /// with `levels` levels. Addresses outside of it cannot be mapped, e.g.
    /// non-canonical ones on x86-64.
    fn is_valid(address: VirtualAddress, levels: u32) -> bool;

    /// Decodes a raw page table entry at `level`.
    fn decode(entry: u64, level: u32) -> PageTableEntry;

    /// Encodes an entry that points to the page table at `table`.
    fn encode_table(table: PhysicalAddress) -> u64;

    /// Encodes an entry that points to a page at `level` that maps `address`,
    /// which must be aligned to the size of the leaf.
    fn encode_leaf(level: u32, address: PhysicalAddress, flags: PageFlags, caching: Caching)
    -> u64;

    /// Makes the page tables at `root` the current ones on this CPU.
    ///
    /// # Safety
    ///
    /// The caller ensures that the tables have [`Self::num_levels`] levels,
    /// and map everything that is in use to the same memory as the current
    /// ones, e.g. the running code, its stack and all referenced data.
    unsafe fn activate(root: PhysicalAddress);

    /// Removes the cached translation of `address` on this CPU, including a
    /// global one, so that the next access uses the page tables.
    ///
    /// Other CPUs keep their cached translations.
    fn flush(address: VirtualAddress);

    /// Removes all cached translations on this CPU, including global ones.
    ///
    /// Other CPUs keep their cached translations.
    fn flush_all();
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

/// Runs `f` with delivery of external interrupts disabled on the current CPU,
/// and restores it afterwards, so that `f` stays on the current CPU and is
/// not interrupted.
///
/// Calls nest, so the states are always restored in the reverse order they
/// were saved in, see [`Cpu::restore_interrupts`].
pub fn without_interrupts<R>(f: impl FnOnce() -> R) -> R {
    let state = Arch::disable_interrupts();
    let result = f();
    // SAFETY: The state was saved on this CPU, which `f` stayed on, as
    // interrupts were disabled, and states that `f` saved were restored
    // before it returned. If interrupts were enabled before, the handlers
    // are set up, and nothing relied on them being disabled.
    unsafe { Arch::restore_interrupts(state) };
    result
}
