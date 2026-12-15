use cpu::x86_64::port::Port;
use sync::IrqSpinlock;
use time::{Down, Fraction};

/// The PIT counts at 1.193182 MHz, which is exactly `3_579_545 / 3` Hz.
const FREQUENCY_NUM: u64 = 3_579_545;
const FREQUENCY_DENOM: u64 = 3;

/// How many PIT ticks a measurement waits for, about 50 ms. Fits into the
/// 16-bit counter.
const TICKS: u16 = 59_659;

/// How often the output of the PIT is polled before giving up, as some
/// machines do not have one. Reading a port takes about a microsecond, so
/// this is far longer than a measurement.
const MAX_POLLS: u32 = 10_000_000;

/// Selects the mode of a channel.
// SAFETY: Programming the PIT does not access memory.
const COMMAND: Port<u8> = unsafe { Port::new(0x43) };
/// The counter of channel 2, the only one whose output can be polled.
// SAFETY: See `COMMAND`.
const CHANNEL_2: Port<u8> = unsafe { Port::new(0x42) };
/// System control port B, which gates channel 2 and shows its output.
// SAFETY: See `COMMAND`. The other bits enable the speaker and NMIs for
// hardware errors, which are preserved.
const CONTROL: Port<u8> = unsafe { Port::new(0x61) };

/// Lets channel 2 count.
const CONTROL_GATE_2: u8 = 1 << 0;
/// Connects channel 2 to the speaker.
const CONTROL_SPEAKER: u8 = 1 << 1;
/// The output of channel 2.
const CONTROL_OUT_2: u8 = 1 << 5;

/// Channel 2, loading the low and then the high byte of the count, mode 0
/// (the output goes high once the count reaches 0), binary counting.
const COMMAND_CHANNEL_2_ONE_SHOT: u8 = 0b10_11_000_0;

/// Serializes measurements, and keeps interrupts from delaying them.
static LOCK: IrqSpinlock<()> = IrqSpinlock::new(());

/// Measures how many nanoseconds a tick of `counter` takes, by reading it
/// before and after the PIT counts down for about 50 ms.
///
/// Returns `None` if the PIT does not count down, or `counter` did not
/// change.
pub fn measure(mut counter: impl FnMut() -> u64) -> Option<Fraction<Down>> {
    let _guard = LOCK.lock();

    let control = CONTROL.read();
    CONTROL.write(control & !CONTROL_SPEAKER | CONTROL_GATE_2);
    COMMAND.write(COMMAND_CHANNEL_2_ONE_SHOT);
    let [low, high] = TICKS.to_le_bytes();
    CHANNEL_2.write(low);
    // Counting starts once the high byte is written.
    CHANNEL_2.write(high);

    let start = counter();
    let expired = (0..MAX_POLLS).any(|_| {
        core::hint::spin_loop();
        CONTROL.read() & CONTROL_OUT_2 != 0
    });
    let end = counter();
    CONTROL.write(control);

    if expired {
        let ticks = end.wrapping_sub(start);
        // The PIT counted `TICKS / (FREQUENCY_NUM / FREQUENCY_DENOM)` seconds.
        let nanos = u64::from(TICKS) * 1_000_000_000 * FREQUENCY_DENOM;
        let ticks = ticks
            .checked_mul(FREQUENCY_NUM)
            .filter(|&ticks| ticks != 0)?;
        Some(Fraction::new(nanos, ticks))
    } else {
        None
    }
}
