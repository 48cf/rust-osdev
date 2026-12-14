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

const _: () = {
    const fn assert_impl_mmu<T: Mmu>() {}
    const fn assert_impl_cpu<T: Cpu>() {}

    assert_impl_mmu::<Arch>();
    assert_impl_cpu::<Arch>();
};

pub trait MmuEntry: Sized + Copy {
    /// Returns whether the entry is marked as present.
    fn is_present(self) -> bool;
}

pub trait Mmu {
    type Entry: MmuEntry;

    /// Returns the current page size.
    fn get_page_size() -> usize;
}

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
}
