use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use crate::{
    Clock, ClockSource, Down, Duration, Fraction, Instant, Timer, TimerSource, Up,
    clock::CurrentClock, timer::CurrentTimer,
};

/// A clock whose counter is set by the test.
struct Fake {
    counter: AtomicU64,
    frequency: u64,
    priority: AtomicU32,
}

impl Fake {
    const fn new(start: u64, frequency: u64) -> Self {
        Self::with_priority(start, frequency, 0)
    }

    const fn with_priority(start: u64, frequency: u64, priority: u32) -> Self {
        Self {
            counter: AtomicU64::new(start),
            frequency,
            priority: AtomicU32::new(priority),
        }
    }

    fn tick(&self) -> Fraction<Down> {
        Fraction::new(1_000_000_000, self.frequency)
    }

    fn advance(&self, ticks: u64) {
        let counter = self.counter.load(Ordering::Relaxed);
        self.counter
            .store(counter.wrapping_add(ticks), Ordering::Relaxed);
    }
}

impl ClockSource for Fake {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn read(&self) -> u64 {
        self.counter.load(Ordering::Relaxed)
    }

    fn priority(&self) -> u32 {
        self.priority.load(Ordering::Relaxed)
    }
}

/// Declares a `CURRENT` clock to register with, and a clock for each fake
/// source.
macro_rules! clocks {
    ($($clock:ident = $source:expr;)*) => {
        static CURRENT: CurrentClock = CurrentClock::new();
        $(static $clock: Clock = Clock::new(&$source);)*
    };
}

#[test]
fn time_stands_still_without_a_clock() {
    clocks! {}
    assert_eq!(CURRENT.now(), Instant::BOOT);
    assert!(CURRENT.current().is_none());
}

#[test]
fn time_starts_when_registering() {
    static SOURCE: Fake = Fake::new(1_000, 1_000_000_000);
    clocks! { CLOCK = SOURCE; }

    assert!(CURRENT.register(&CLOCK, SOURCE.tick()));
    assert_eq!(CURRENT.now(), Instant::BOOT);
    SOURCE.advance(1_500);
    assert_eq!(CURRENT.now(), Instant::from_nanos(1_500));
}

#[test]
fn ticks_are_converted_to_nanoseconds() {
    static SOURCE: Fake = Fake::new(0, 3);
    clocks! { CLOCK = SOURCE; }

    CURRENT.register(&CLOCK, SOURCE.tick());
    SOURCE.advance(1);
    assert_eq!(CURRENT.now(), Instant::from_nanos(333_333_333));
    SOURCE.advance(2);
    // Rounded down, as the conversion factor is.
    assert_eq!(CURRENT.now(), Instant::from_nanos(999_999_999));
}

#[test]
fn fast_clocks_stay_accurate() {
    // A 3.7 GHz TSC, running for a day.
    static SOURCE: Fake = Fake::new(0, 3_700_000_000);
    clocks! { CLOCK = SOURCE; }

    CURRENT.register(&CLOCK, SOURCE.tick());
    SOURCE.advance(3_700_000_000 * 86_400);
    let error = Duration::from_secs(86_400).abs_diff(CURRENT.now() - Instant::BOOT);
    assert!(error < Duration::from_micros(100), "off by {error:?}");
}

#[test]
fn counters_may_wrap_around() {
    static SOURCE: Fake = Fake::new(u64::MAX - 9, 1_000_000_000);
    clocks! { CLOCK = SOURCE; }

    CURRENT.register(&CLOCK, SOURCE.tick());
    SOURCE.advance(20);
    assert_eq!(CURRENT.now(), Instant::from_nanos(20));
}

#[test]
fn better_clocks_take_over_without_a_jump() {
    static SLOW: Fake = Fake::with_priority(0, 1_000, 1);
    static FAST: Fake = Fake::with_priority(500, 1_000_000_000, 2);
    clocks! {
        SLOW_CLOCK = SLOW;
        FAST_CLOCK = FAST;
    }

    assert!(CURRENT.register(&SLOW_CLOCK, SLOW.tick()));
    SLOW.advance(3);
    assert_eq!(CURRENT.now(), Instant::from_nanos(3_000_000));

    assert!(CURRENT.register(&FAST_CLOCK, FAST.tick()));
    assert_eq!(CURRENT.now(), Instant::from_nanos(3_000_000));
    FAST.advance(42);
    SLOW.advance(1_000);
    assert_eq!(CURRENT.now(), Instant::from_nanos(3_000_042));
}

#[test]
fn worse_clocks_are_ignored() {
    static GOOD: Fake = Fake::with_priority(0, 1_000_000_000, 2);
    static EQUAL: Fake = Fake::with_priority(0, 1, 2);
    static WORSE: Fake = Fake::with_priority(0, 1, 1);
    clocks! {
        GOOD_CLOCK = GOOD;
        EQUAL_CLOCK = EQUAL;
        WORSE_CLOCK = WORSE;
    }

    assert!(CURRENT.register(&GOOD_CLOCK, GOOD.tick()));
    assert!(!CURRENT.register(&EQUAL_CLOCK, EQUAL.tick()));
    assert!(!CURRENT.register(&WORSE_CLOCK, WORSE.tick()));
    GOOD.advance(7);
    assert_eq!(CURRENT.now(), Instant::from_nanos(7));
    assert!(core::ptr::eq(CURRENT.current().unwrap(), &GOOD_CLOCK));
}

#[test]
fn there_is_no_limit_on_clocks() {
    static SOURCES: [Fake; 32] = {
        let mut sources = [const { Fake::new(0, 1) }; 32];
        let mut i = 0;
        while i < sources.len() {
            sources[i] = Fake::with_priority(0, 1, i as u32);
            i += 1;
        }
        sources
    };
    static CURRENT: CurrentClock = CurrentClock::new();
    static CLOCK_LIST: [Clock; 32] = {
        let mut clocks = [const { Clock::new(&SOURCES[0]) }; 32];
        let mut i = 0;
        while i < clocks.len() {
            clocks[i] = Clock::new(&SOURCES[i]);
            i += 1;
        }
        clocks
    };

    for (clock, source) in CLOCK_LIST.iter().zip(&SOURCES) {
        assert!(CURRENT.register(clock, source.tick()));
    }
    assert!(core::ptr::eq(CURRENT.current().unwrap(), &CLOCK_LIST[31]));
}

#[test]
#[should_panic = "already used"]
fn used_clocks_cannot_be_registered_again() {
    static FIRST: Fake = Fake::with_priority(0, 1, 1);
    static SECOND: Fake = Fake::with_priority(0, 1, 2);
    clocks! {
        FIRST_CLOCK = FIRST;
        SECOND_CLOCK = SECOND;
    }

    assert!(CURRENT.register(&FIRST_CLOCK, FIRST.tick()));
    assert!(CURRENT.register(&SECOND_CLOCK, SECOND.tick()));
    // Would take over again by its priority, but was used before.
    FIRST.priority.store(3, Ordering::Relaxed);
    CURRENT.register(&FIRST_CLOCK, FIRST.tick());
}

#[test]
fn fractions_round_in_their_direction() {
    let down = Fraction::<Down>::new(1_000_000_000, 3);
    let up = Fraction::<Up>::new(1_000_000_000, 3);
    assert_eq!(down * 1, 333_333_333);
    assert_eq!(up * 1, 333_333_334);
    assert_eq!(down * 3, 999_999_999);
    // Both the factor and the product round up, so this is one more than
    // the exact result.
    assert_eq!(up * 3, 1_000_000_001);

    // The exact result is 1, but the factor is already rounded.
    assert_eq!(Fraction::<Down>::new(1, u64::MAX) * u64::MAX, 0);
    assert_eq!(Fraction::<Up>::new(1, u64::MAX) * u64::MAX, 2);
}

#[test]
fn exact_fractions_round_once() {
    for (num, denom) in [(1, 1), (7, 7), (1, 1 << 40), (u64::MAX, 1), (1 << 63, 1)] {
        for x in [0, 1, 3, 1 << 40, u64::MAX >> 1] {
            let product = u128::from(x) * u128::from(num);
            let floor = u64::try_from(product / u128::from(denom)).unwrap_or(u64::MAX);
            let ceil = u64::try_from(product.div_ceil(u128::from(denom))).unwrap_or(u64::MAX);
            assert_eq!(Fraction::<Down>::new(num, denom) * x, floor);
            assert_eq!(Fraction::<Up>::new(num, denom) * x, ceil);
        }
    }
}

#[test]
fn fractions_keep_63_bits() {
    for (num, denom) in [
        (1, 3),
        (1_000_000_000, 3_700_000_000),
        (u64::MAX, 3),
        (5, u64::MAX),
    ] {
        let fraction = Fraction::<Down>::new(num, denom);
        assert!(fraction.factor() >= 1 << 62, "{fraction:?}");
    }

    // A 3.7 GHz TSC running for a day is off by at most a nanosecond.
    let ticks = 3_700_000_000 * 86_400;
    let nanos = 86_400 * 1_000_000_000;
    assert!((nanos - 1..=nanos).contains(&(Fraction::<Down>::new(10, 37) * ticks)));
    assert!((nanos..=nanos + 1).contains(&(Fraction::<Up>::new(10, 37) * ticks)));
}

#[test]
fn fractions_saturate() {
    assert_eq!(Fraction::<Down>::new(u64::MAX, 1) * 2, u64::MAX);
    assert_eq!(Fraction::<Up>::new(3, 2) * u64::MAX, u64::MAX);
}

#[test]
fn reciprocals_are_upper_bounds() {
    for (num, denom) in [
        (1, 1),
        (10, 37),
        (1_000_000_000, 1_193_182),
        // The reciprocal is above 2^63, so it has no bits after the point.
        (1, (1 << 63) + 1),
        (u64::MAX, 3),
    ] {
        let fraction = Fraction::<Down>::new(num, denom);
        let reciprocal = fraction.reciprocal();
        for x in [0, 1, 2, 999, 1_000_000_000, 86_400_000_000_000] {
            let y = reciprocal * x;
            if y != u64::MAX {
                assert!(fraction * y >= x, "{fraction:?} {reciprocal:?} {x}");
            }
            // And not much more than needed.
            let exact = u128::from(x) * u128::from(denom) / u128::from(num);
            assert!(
                u128::from(y) <= exact + 2,
                "{fraction:?} {reciprocal:?} {x}"
            );
        }
    }
}

#[test]
fn fractions_can_be_given_as_parts() {
    // kvmclock's scale for a 2 GHz TSC: `ticks * 2^31 >> 32`.
    let fraction = Fraction::<Down>::from_parts(1 << 31, 32);
    assert_eq!(fraction * 2_000_000_000, 1_000_000_000);
}

#[test]
#[should_panic = "too large"]
fn reciprocals_must_fit() {
    // Rounded down to 2^-64, whose reciprocal does not fit.
    Fraction::<Down>::new(1, u64::MAX).reciprocal();
}

#[test]
#[should_panic = "must be positive"]
fn fractions_must_be_positive() {
    Fraction::<Down>::new(1, 0);
}

#[test]
fn instant_arithmetic() {
    let start = Instant::from_nanos(1_500);
    let later = start + Duration::from_micros(2);

    assert_eq!(later.as_nanos(), 3_500);
    assert_eq!(later - start, Duration::from_nanos(2_000));
    assert_eq!(later - Duration::from_nanos(3_500), Instant::BOOT);
    assert!(start < later);
}

#[test]
fn instants_saturate_or_fail_instead_of_wrapping() {
    let start = Instant::from_nanos(10);
    let later = Instant::from_nanos(20);

    assert_eq!(start.duration_since(later), Duration::ZERO);
    assert_eq!(start.checked_duration_since(later), None);
    assert_eq!(start.checked_sub(Duration::from_nanos(11)), None);
    assert_eq!(
        Instant::from_nanos(u64::MAX).checked_add(Duration::from_nanos(1)),
        None
    );
    assert_eq!(start.checked_add(Duration::MAX), None);
}

/// A timer that records the deadline it is armed with, or [`u64::MAX`] if
/// it is disarmed.
struct FakeTimer {
    deadline: AtomicU64,
    priority: u32,
}

impl FakeTimer {
    const fn new(priority: u32) -> Self {
        Self {
            deadline: AtomicU64::new(u64::MAX),
            priority,
        }
    }

    fn deadline(&self) -> u64 {
        self.deadline.load(Ordering::Relaxed)
    }
}

impl TimerSource for FakeTimer {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn arm(&self, deadline: Instant) {
        self.deadline.store(deadline.as_nanos(), Ordering::Relaxed);
    }

    fn disarm(&self) {
        self.deadline.store(u64::MAX, Ordering::Relaxed);
    }

    fn priority(&self) -> u32 {
        self.priority
    }
}

#[test]
fn timers_are_armed_and_disarmed() {
    static SOURCE: FakeTimer = FakeTimer::new(0);
    static TIMER: Timer = Timer::new(&SOURCE);
    static CURRENT: CurrentTimer = CurrentTimer::new();

    assert!(CURRENT.current().is_none());
    assert!(CURRENT.register(&TIMER));
    CURRENT.arm(Instant::from_nanos(1_000));
    assert_eq!(SOURCE.deadline(), 1_000);
    CURRENT.arm(Instant::from_nanos(500));
    assert_eq!(SOURCE.deadline(), 500);
    CURRENT.disarm();
    assert_eq!(SOURCE.deadline(), u64::MAX);
}

#[test]
fn better_timers_take_over() {
    static WORSE: FakeTimer = FakeTimer::new(1);
    static BETTER: FakeTimer = FakeTimer::new(2);
    static WORSE_TIMER: Timer = Timer::new(&WORSE);
    static BETTER_TIMER: Timer = Timer::new(&BETTER);
    static CURRENT: CurrentTimer = CurrentTimer::new();

    assert!(CURRENT.register(&WORSE_TIMER));
    assert!(CURRENT.register(&BETTER_TIMER));
    assert!(!CURRENT.register(&WORSE_TIMER));
    CURRENT.arm(Instant::from_nanos(1_000));
    assert_eq!(BETTER.deadline(), 1_000);
    assert_eq!(WORSE.deadline(), u64::MAX);
}

#[test]
#[should_panic = "no timer is registered"]
fn timers_cannot_be_armed_without_one() {
    static CURRENT: CurrentTimer = CurrentTimer::new();
    CURRENT.arm(Instant::BOOT);
}

#[test]
fn expiries_call_the_handler() {
    static CALLS: AtomicU32 = AtomicU32::new(0);
    // Without a handler, expiries are ignored.
    crate::expired();
    crate::set_expiry_handler(|| {
        CALLS.fetch_add(1, Ordering::Relaxed);
    });
    crate::expired();
    assert_eq!(CALLS.load(Ordering::Relaxed), 1);
}

#[test]
fn used_timers_are_not_replaced() {
    static WORSE: FakeTimer = FakeTimer::new(1);
    static BETTER: FakeTimer = FakeTimer::new(2);
    static WORSE_TIMER: Timer = Timer::new(&WORSE);
    static BETTER_TIMER: Timer = Timer::new(&BETTER);
    static CURRENT: CurrentTimer = CurrentTimer::new();

    assert!(CURRENT.register(&WORSE_TIMER));
    // Disarming uses the timer too.
    CURRENT.disarm();
    assert!(!CURRENT.register(&BETTER_TIMER));
    assert!(core::ptr::eq(CURRENT.current().unwrap(), &WORSE_TIMER));
    CURRENT.arm(Instant::from_nanos(1_000));
    assert_eq!(WORSE.deadline(), 1_000);
    assert_eq!(BETTER.deadline(), u64::MAX);
}
