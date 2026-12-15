use core::{
    cell::UnsafeCell,
    mem::MaybeUninit,
    sync::atomic::{AtomicBool, AtomicPtr, Ordering},
};

use sync::Spinlock;

use crate::{ClockSource, Down, Fraction, Instant};

/// A [`ClockSource`] that can be [registered](register) for [`now`] to read.
///
/// Holds what is needed to convert the counter of its source into
/// [`Instant`]s.
pub struct Clock {
    source: &'static dyn ClockSource,
    /// Set once the clock was used.
    used: AtomicBool,
    /// Written once, before the clock is used.
    conversion: UnsafeCell<MaybeUninit<Conversion>>,
}

/// SAFETY: The conversion is written at most once, by the context that set
/// `Clock::used`, before the clock is published with `Release` as the
/// current one. It is only read through the current clock, loaded with
/// `Acquire`. The source is [`Sync`].
unsafe impl Sync for Clock {}

impl Clock {
    pub const fn new(source: &'static dyn ClockSource) -> Self {
        Self {
            source,
            used: AtomicBool::new(false),
            conversion: UnsafeCell::new(MaybeUninit::uninit()),
        }
    }

    pub fn source(&self) -> &'static dyn ClockSource {
        self.source
    }

    /// Returns the current time on this clock.
    ///
    /// # Safety
    ///
    /// The caller ensures that the clock was published as the current one.
    unsafe fn now(&self) -> Instant {
        // SAFETY: Ensured by the caller.
        let conversion = unsafe { (*self.conversion.get()).assume_init_ref() };
        conversion.instant(self.source.read())
    }
}

/// Holds the clock that [`now`] reads.
static CURRENT: CurrentClock = CurrentClock::new();

/// Makes [`now`] read from `clock` if it has a higher
/// [priority](ClockSource::priority) than the current clock, or if there is
/// none. Returns whether it did.
///
/// `tick` is how many nanoseconds a tick of its counter takes, e.g.
/// `Fraction::new(1_000_000_000, hz)`, or the ratio measured when
/// calibrating it.
///
/// The time continues from the current one, so it does not jump when the
/// clock is replaced. A clock that was not used may be registered again
/// later.
///
/// Waits for other contexts that register a clock, so this must not be
/// called from interrupt handlers.
///
/// # Panics
///
/// Panics if the clock was already used.
pub fn register(clock: &'static Clock, tick: Fraction<Down>) -> bool {
    CURRENT.register(clock, tick)
}

/// Returns the current time, or [`Instant::BOOT`] if no clock is
/// [registered](register) yet.
///
/// Works in any context, including NMIs.
pub fn now() -> Instant {
    CURRENT.now()
}

/// Returns the clock that [`now`] reads, if any.
pub fn current() -> Option<&'static Clock> {
    CURRENT.current()
}

/// Converts counter values of a [`ClockSource`] into [`Instant`]s.
struct Conversion {
    /// The counter at [`Self::base`].
    start: u64,
    /// The time when the clock was registered.
    base: Instant,
    /// The duration of a tick in nanoseconds.
    tick: Fraction<Down>,
}

impl Conversion {
    fn instant(&self, counter: u64) -> Instant {
        let ticks = counter.wrapping_sub(self.start);
        // Only saturates after centuries, see `Instant`.
        Instant::from_nanos(self.base.as_nanos().saturating_add(self.tick * ticks))
    }
}

/// The [`Clock`] that [`now`] reads, which can be replaced by a better one.
///
/// Readers never see a clock whose conversion is being written, as it is
/// only published afterwards and never written again. So they never have
/// to wait or retry, even if they interrupted a replacement.
pub(crate) struct CurrentClock {
    /// Held while registering a clock.
    registering: Spinlock<()>,
    /// The current clock, or null if there is none.
    current: AtomicPtr<Clock>,
}

impl CurrentClock {
    pub(crate) const fn new() -> Self {
        Self {
            registering: Spinlock::new(()),
            current: AtomicPtr::new(core::ptr::null_mut()),
        }
    }

    /// See [`register`].
    pub(crate) fn register(&self, clock: &'static Clock, tick: Fraction<Down>) -> bool {
        let _guard = self.registering.lock();
        if let Some(current) = self.current()
            && clock.source.priority() <= current.source.priority()
        {
            return false;
        }
        assert!(
            !clock.used.swap(true, Ordering::Relaxed),
            "clock {} was already used",
            clock.source.name(),
        );

        // Read the new counter first, so that the time it counts from is not
        // later than what readers of the current clock may still see.
        let start = clock.source.read();
        let base = self.now();
        let conversion = Conversion { start, base, tick };
        // SAFETY: We set `used`, so nothing else writes the conversion, and
        // nothing reads it before the clock is published below.
        unsafe { (*clock.conversion.get()).write(conversion) };
        // Pairs with the `Acquire` load in `current`, which then sees the
        // conversion.
        self.current
            .store(core::ptr::from_ref(clock).cast_mut(), Ordering::Release);
        true
    }

    /// See [`now`].
    pub(crate) fn now(&self) -> Instant {
        self.current().map_or(Instant::BOOT, |clock| {
            // SAFETY: The clock is the current one.
            unsafe { clock.now() }
        })
    }

    /// See [`current`].
    pub(crate) fn current(&self) -> Option<&'static Clock> {
        let current = self.current.load(Ordering::Acquire);
        // SAFETY: Only `&'static` clocks are stored.
        unsafe { current.as_ref() }
    }
}
