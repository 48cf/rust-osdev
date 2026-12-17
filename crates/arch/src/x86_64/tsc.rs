use base::units::Hertz;
use cpu::x86_64::cpuid::PowerManagementEdx;
use sync::Once;
use time::{Clock, ClockSource, Down, Fraction};

use crate::x86_64::pit;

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

/// How many nanoseconds a tick of the TSC takes, once it is calibrated.
static TICK: Once<Fraction<Down>> = Once::new();

/// Returns how many nanoseconds a tick of the TSC takes, if it is invariant
/// and calibrated.
pub fn tick() -> Option<Fraction<Down>> {
    TICK.try_get().copied()
}

/// Calibrates the TSC and registers it as a clock, if it is invariant.
fn register() {
    if !PowerManagementEdx::read().contains(PowerManagementEdx::INVARIANT_TSC) {
        klog::info!("Not using the TSC as a clock, as it is not invariant");
        return;
    }
    let Some(tick) = pit::measure(cpu::x86_64::rdtsc) else {
        klog::warn!("Not using the TSC as a clock, as it could not be calibrated");
        return;
    };

    TICK.set(tick);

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
