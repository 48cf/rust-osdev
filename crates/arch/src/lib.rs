#![no_std]

#[cfg(all(target_os = "none", target_arch = "x86_64"))]
pub mod x86_64;

/// Reached once the clocks of the architecture are registered, so that
/// [`time::now`] advances if there is one.
pub static CLOCK_READY: init::Stage = init::Stage::new("arch.clock-ready");
