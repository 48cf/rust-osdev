use core::arch::x86_64::__cpuid;

use base::units::Hertz;
use time::{Clock, ClockSource};

use crate::x86_64::pit;

/// The CPUID leaf with advanced power management features.
const CPUID_POWER_MANAGEMENT: u32 = 0x8000_0007;
/// Set if the TSC counts at a constant rate in all power states.
const CPUID_POWER_MANAGEMENT_EDX_INVARIANT_TSC: u32 = 1 << 8;

struct Tsc;

impl ClockSource for Tsc {
    fn name(&self) -> &'static str {
        "tsc"
    }

    fn read(&self) -> u64 {
        cpu::x86_64::rdtsc()
    }

    fn priority(&self) -> u32 {
        100
    }
}

static CLOCK: Clock = Clock::new(&Tsc);

/// Returns whether the TSC counts at a constant rate in all power states,
/// so that it can be used as a clock.
fn is_invariant() -> bool {
    __cpuid(0x8000_0000).eax >= CPUID_POWER_MANAGEMENT
        && __cpuid(CPUID_POWER_MANAGEMENT).edx & CPUID_POWER_MANAGEMENT_EDX_INVARIANT_TSC != 0
}

/// Calibrates the TSC and registers it as a clock, if it is invariant.
fn register() {
    if !is_invariant() {
        klog::info!("Not using the TSC as a clock, as it is not invariant");
        return;
    }
    let Some(tick) = pit::measure(cpu::x86_64::rdtsc) else {
        klog::warn!("Not using the TSC as a clock, as it could not be calibrated");
        return;
    };

    let frequency = Hertz(tick.reciprocal() * 1_000_000_000);
    if time::register(&CLOCK, tick) {
        klog::info!("Using the TSC as a clock, at {frequency}");
    } else {
        klog::info!("Not using the TSC as a clock at {frequency}");
    }
}

init::task! {
    name: "x86_64.tsc-clock",
    entails: [&crate::CLOCK_READY],
    run: register,
}
