#![no_std]

#[cfg(all(target_os = "none", target_arch = "x86_64"))]
pub mod x86_64;

/// Reached once the clocks of the architecture are registered, so that
/// [`time::now`] advances if there is one.
pub static CLOCK_READY: init::Stage = init::Stage::new("arch.clock-ready");

/// Reached once the timers of the architecture are registered, so that
/// [`time::arm`] works if there is one.
pub static TIMER_READY: init::Stage = init::Stage::new("arch.timer-ready");

/// Reached once the other CPUs are started, so that they handle interrupts.
pub static CPUS_READY: init::Stage = init::Stage::new("arch.cpus-ready");

/// Sets up the boot CPU, e.g. so that exceptions are reported.
///
/// # Safety
///
/// The caller ensures that this is called once, on the boot CPU, right after
/// its per-CPU region is set up.
#[cfg(all(target_os = "none", target_arch = "x86_64"))]
pub unsafe fn init_boot_cpu() {
    // SAFETY: Ensured by the caller.
    unsafe { x86_64::init_boot_cpu() };
}

/// Sets up a CPU other than the boot CPU, like [`init_boot_cpu`] and the
/// tasks of the architecture did for the boot CPU, e.g. its interrupt
/// controller and its timer.
///
/// # Safety
///
/// The caller ensures that this is called once, on a CPU other than the boot
/// CPU, right after its per-CPU region is set up, once the kernel's page
/// tables are active on it and [`irq::CONTROLLERS_READY`] and
/// [`TIMER_READY`] are reached.
#[cfg(all(target_os = "none", target_arch = "x86_64"))]
pub unsafe fn init_this_cpu() {
    // SAFETY: Ensured by the caller.
    unsafe { x86_64::init_this_cpu() };
}
