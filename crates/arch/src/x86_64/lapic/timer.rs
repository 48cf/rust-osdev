use core::sync::atomic::Ordering;

use base::units::Hertz;
use cpu::x86_64::{cpuid::FeatureEcx, msr};
use irq::{
    Configuration, ConfigureError, IrqPin, IrqSink, IrqStatus, PinOps, Polarity, Strategy,
    TriggerMode,
};
use percpu::Local;
use sync::Once;
use time::{Down, Fraction, Instant, Timer, TimerSource, Up};

use crate::x86_64::{
    interrupts,
    lapic::{LVT_MASKED, LVT_TIMER, end_of_interrupt, read, write},
    pit, tsc,
};

/// The value of the TSC at which the timer fires in TSC-deadline mode, or 0
/// if it is disarmed.
const MSR_TSC_DEADLINE: u32 = 0x6e0;

// The registers, by their offset in xAPIC mode.

/// The count that the timer counts down from in one-shot mode, which arms
/// it, or 0 to disarm it.
const INITIAL_COUNT: u32 = 0x380;
const CURRENT_COUNT: u32 = 0x390;
/// Divides the frequency that the timer counts at in one-shot mode.
const DIVIDE_CONFIGURATION: u32 = 0x3e0;

const DIVIDE_BY_1: u32 = 0b1011;
/// TSC-deadline mode, instead of one-shot mode.
const LVT_TIMER_TSC_DEADLINE: u32 = 0b10 << 17;

/// The vector of the timer, in the class with the highest priority, so that
/// other interrupts do not delay it.
const TIMER_VECTOR: u8 = 0xfe;

/// The deadline of a timer that is disarmed.
const DISARMED: u64 = u64::MAX;

/// How the timers count to their deadlines, which is the same on all CPUs.
enum Mode {
    /// Until the TSC reaches the deadline, with the ticks of the TSC per
    /// nanosecond.
    TscDeadline(Fraction<Up>),
    /// Down from an initial count, with the ticks of the timer per
    /// nanosecond.
    OneShot(Fraction<Up>),
}

static MODE: Once<Mode> = Once::new();

/// The timers of the local APICs, for [`time::arm`].
struct LapicTimer;

impl TimerSource for LapicTimer {
    fn name(&self) -> &'static str {
        "lapic"
    }

    fn arm(&self, deadline: Instant) {
        // Interrupts are disabled, so that the deadline and the timer are of
        // the same CPU.
        cpu::without_interrupts(|| {
            DEADLINE.write(deadline.as_nanos());
            program(deadline.as_nanos());
        });
    }

    fn disarm(&self) {
        cpu::without_interrupts(|| {
            DEADLINE.write(DISARMED);
            // SAFETY: The registers exist in their mode, and 0 disarms the
            // timer.
            unsafe {
                match MODE.get() {
                    Mode::TscDeadline(_) => msr::write(MSR_TSC_DEADLINE, 0),
                    Mode::OneShot(_) => write(INITIAL_COUNT, 0),
                }
            }
        });
    }

    fn priority(&self) -> u32 {
        100
    }
}

static TIMER: Timer = Timer::new(&LapicTimer);

/// The timer interrupts of a local APIC.
struct TimerPin;

impl PinOps for TimerPin {
    fn program(&self, configuration: Configuration) -> Result<Strategy, ConfigureError> {
        match configuration.trigger() {
            TriggerMode::Edge => Ok(Strategy::MASKABLE | Strategy::END_OF_INTERRUPT),
            TriggerMode::Level => Err(ConfigureError::Unsupported),
        }
    }

    fn mask(&self) {
        // SAFETY: The register exists, and only the mask bit changes.
        unsafe { write(LVT_TIMER, read(LVT_TIMER) | LVT_MASKED) };
    }

    fn unmask(&self) {
        // SAFETY: The register exists, and only the mask bit changes.
        unsafe { write(LVT_TIMER, read(LVT_TIMER) & !LVT_MASKED) };
    }

    fn end_of_interrupt(&self) {
        end_of_interrupt();
    }
}

percpu::percpu! {
    /// The deadline that the current CPU's timer is armed with, in
    /// nanoseconds since boot, or `DISARMED`.
    static DEADLINE: Local<u64> = Local::new(DISARMED);

    /// The timer interrupts of the current CPU.
    static PIN: IrqPin = IrqPin::new("lapic.timer", &TimerPin);

    /// Handles the timer interrupts of the current CPU, see `handle`.
    static SINK: IrqSink = IrqSink::new("lapic.timer", &handle);
}

/// Makes the current CPU's timer fire at `deadline`, in nanoseconds since
/// boot, or earlier if it cannot count that far.
fn program(deadline: u64) {
    let delay = deadline.saturating_sub(time::now().as_nanos());
    match MODE.get() {
        Mode::TscDeadline(rate) => {
            let target = cpu::x86_64::rdtsc().saturating_add(*rate * delay);
            // SAFETY: The CPU supports TSC-deadline mode, see `init`. The
            // TSC is not 0, which would disarm the timer.
            unsafe { msr::write(MSR_TSC_DEADLINE, target) };
        }
        Mode::OneShot(rate) => {
            // A count of 0 would disarm the timer, and one that does not fit
            // fires early, see `handle`.
            let count = (*rate * delay).clamp(1, u32::MAX.into()) as u32;
            // SAFETY: The register exists.
            unsafe { write(INITIAL_COUNT, count) };
        }
    }
}

/// Handles a timer interrupt: re-arms the timer if it fired before its
/// deadline, and otherwise reports the expiry to [`time::expired`].
fn handle() -> IrqStatus {
    let deadline = DEADLINE.read();
    // A timer that was disarmed after it fired has nothing to report.
    if deadline != DISARMED {
        if time::now().as_nanos() < deadline {
            program(deadline);
        } else {
            DEADLINE.write(DISARMED);
            time::expired();
        }
    }
    IrqStatus::Acked
}

/// Measures how many nanoseconds a tick of the timer takes in one-shot mode,
/// dividing by 1, or returns [`None`] if it could not be measured.
fn calibrate() -> Option<Fraction<Down>> {
    // SAFETY: The registers exist, and the timer is masked, as nothing uses
    // it yet.
    unsafe {
        write(DIVIDE_CONFIGURATION, DIVIDE_BY_1);
        write(LVT_TIMER, LVT_MASKED);
        write(INITIAL_COUNT, u32::MAX);
    }
    // The timer counts down, and stops at 0, long after the measurement.
    // SAFETY: The register exists.
    let tick = pit::measure(|| u64::from(u32::MAX - unsafe { read(CURRENT_COUNT) }));
    // SAFETY: The register exists, and 0 stops the timer.
    unsafe { write(INITIAL_COUNT, 0) };
    tick
}

/// Sets up the timer of the current CPU in the chosen mode, disarmed, and
/// dispatches its interrupts, unless no mode is chosen yet, or the timers
/// are not used.
pub fn init_this_cpu() {
    let Some(mode) = MODE.try_get() else {
        return;
    };
    let mode = match mode {
        Mode::TscDeadline(_) => LVT_TIMER_TSC_DEADLINE,
        Mode::OneShot(_) => {
            // SAFETY: The register exists.
            unsafe { write(DIVIDE_CONFIGURATION, DIVIDE_BY_1) };
            0
        }
    };
    // SAFETY: The register exists, and the timer stays masked until its pin
    // is configured.
    unsafe { write(LVT_TIMER, mode | LVT_MASKED | u32::from(TIMER_VECTOR)) };
    // Writes to the TSC-deadline MSR must not pass the write to the LVT in
    // xAPIC mode, which the CPU only orders with a fence.
    core::sync::atomic::fence(Ordering::SeqCst);

    let pin = PIN.get();
    pin.attach(SINK.get());
    interrupts::link_local(TIMER_VECTOR, pin);
    pin.configure(Configuration::new(TriggerMode::Edge, Polarity::High))
        .expect("the timer interrupts cannot be configured");
}

/// Chooses how the timers count, sets up the one of the boot CPU, and
/// registers them for [`time::arm`].
fn init() {
    let tsc_deadline = FeatureEcx::read().contains(FeatureEcx::TSC_DEADLINE);
    let mode = match tsc::tick() {
        Some(tick) if tsc_deadline => Mode::TscDeadline(tick.reciprocal()),
        _ => {
            let Some(tick) = calibrate() else {
                klog::warn!("Not using the local APIC timer, as it could not be calibrated");
                return;
            };
            Mode::OneShot(tick.reciprocal())
        }
    };
    MODE.set(mode);
    interrupts::allocate_fixed(TIMER_VECTOR);
    init_this_cpu();

    let used = if time::register_timer(&TIMER) {
        "Using"
    } else {
        "Not using"
    };
    match MODE.get() {
        Mode::TscDeadline(_) => klog::info!("{used} the local APIC timer in TSC-deadline mode"),
        Mode::OneShot(rate) => klog::info!(
            "{used} the local APIC timer in one-shot mode, at {}",
            Hertz(*rate * 1_000_000_000),
        ),
    }
}

init::task! {
    name: "x86_64.lapic-timer",
    requires: [&crate::CLOCK_READY, &irq::CONTROLLERS_READY],
    entails: [&crate::TIMER_READY],
    run: init,
}
