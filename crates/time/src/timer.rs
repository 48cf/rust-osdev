use core::sync::atomic::{AtomicPtr, Ordering};

use sync::{Once, Spinlock};

use crate::Instant;

/// A timer that every CPU has, which interrupts it at a deadline, and which
/// [`arm`] uses once it is [registered](register_timer).
pub trait TimerSource: Sync {
    /// Returns the name of the timer, e.g. `"lapic"`.
    fn name(&self) -> &'static str;

    /// Arms the current CPU's timer, so that it calls [`expired`] once, at
    /// or after `deadline`, in place of a deadline it was armed with. A
    /// deadline that has already passed expires right away.
    fn arm(&self, deadline: Instant);

    /// Disarms the current CPU's timer, so that the deadline it was armed
    /// with does not expire.
    fn disarm(&self);

    /// Returns how good the timer is. A timer only replaces the current one
    /// if it has a higher priority.
    fn priority(&self) -> u32;
}

/// A [`TimerSource`] that can be [registered](register_timer) for [`arm`]
/// to use.
pub struct Timer {
    source: &'static dyn TimerSource,
}

impl Timer {
    /// Returns a timer for `source`, which is not registered yet.
    pub const fn new(source: &'static dyn TimerSource) -> Self {
        Self { source }
    }

    /// Returns the source of the timer.
    pub fn source(&self) -> &'static dyn TimerSource {
        self.source
    }
}

/// Holds the timer that [`arm`] uses.
static CURRENT: CurrentTimer = CurrentTimer::new();

/// Called by [`expired`], see [`set_expiry_handler`].
static EXPIRY_HANDLER: Once<fn()> = Once::new();

/// Makes [`arm`] use `timer` if there is no current timer, or if it has a
/// higher [priority](TimerSource::priority) than the current one and that
/// one was never [armed](arm) or [disarmed](disarm). Returns whether it did.
///
/// Waits for other contexts that register a timer, so this must not be
/// called from interrupt handlers.
///
/// TODO: A timer that was used is never replaced, as the deadlines that CPUs
/// armed it with would not be handed over, and could expire early or after
/// they were disarmed.
pub fn register_timer(timer: &'static Timer) -> bool {
    CURRENT.register(timer)
}

/// Returns the timer that [`arm`] uses, if any.
pub fn timer() -> Option<&'static Timer> {
    CURRENT.current()
}

/// Arms the current CPU's timer, so that [`expired`] is called once, at or
/// after `deadline`, in place of the deadline it was armed with.
///
/// # Panics
///
/// Panics if no timer is [registered](register_timer).
pub fn arm(deadline: Instant) {
    CURRENT.arm(deadline);
}

/// Disarms the current CPU's timer, see [`arm`].
///
/// # Panics
///
/// Panics if no timer is [registered](register_timer).
pub fn disarm() {
    CURRENT.disarm();
}

/// Makes [`expired`] call `handler`.
///
/// # Panics
///
/// Panics if a handler is already set.
pub fn set_expiry_handler(handler: fn()) {
    EXPIRY_HANDLER.set(handler);
}

/// Handles the expiry of the deadline that the current CPU's timer was
/// armed with, by calling the [expiry handler](set_expiry_handler), if any.
///
/// Called by timers, in their interrupt handlers.
pub fn expired() {
    if let Some(handler) = EXPIRY_HANDLER.try_get() {
        handler();
    }
}

/// Set in the pointer to the current timer once it is used, so that it is
/// not replaced anymore.
const USED: usize = 1;

base::static_assert!(align_of::<Timer>() > USED, "the used bit is in the address");

/// The [`Timer`] that [`arm`] uses, which can be replaced by a better one
/// until it is used.
pub struct CurrentTimer {
    /// Held while registering a timer.
    registering: Spinlock<()>,
    /// The current timer, or null if there is none, with [`USED`] set once
    /// it is used.
    current: AtomicPtr<Timer>,
}

impl CurrentTimer {
    pub const fn new() -> Self {
        Self {
            registering: Spinlock::new(()),
            current: AtomicPtr::new(core::ptr::null_mut()),
        }
    }

    /// See [`register_timer`].
    pub fn register(&self, timer: &'static Timer) -> bool {
        let _guard = self.registering.lock();
        let current = self.current.load(Ordering::Acquire);
        if current.addr() & USED != 0 {
            return false;
        }
        // SAFETY: Only `&'static` timers are stored.
        if let Some(current) = unsafe { current.as_ref() }
            && timer.source().priority() <= current.source().priority()
        {
            return false;
        }
        // Only fails if the current timer was used in the meantime, as only
        // registering, with the lock held, replaces it.
        self.current
            .compare_exchange(
                current,
                core::ptr::from_ref(timer).cast_mut(),
                Ordering::Release,
                Ordering::Relaxed,
            )
            .is_ok()
    }

    /// See [`timer`].
    pub fn current(&self) -> Option<&'static Timer> {
        let current = self.current.load(Ordering::Acquire);
        // SAFETY: Only `&'static` timers are stored, apart from the used bit.
        unsafe { current.map_addr(|address| address & !USED).as_ref() }
    }

    /// Returns the current timer, and marks it as used, so that it is not
    /// replaced anymore.
    ///
    /// # Panics
    ///
    /// Panics if there is none.
    fn use_current(&self) -> &'static Timer {
        let mut current = self.current.load(Ordering::Acquire);
        assert!(!current.is_null(), "no timer is registered");
        if current.addr() & USED == 0 {
            // Returns the timer that is marked, which may have replaced the
            // one loaded above.
            current = self.current.fetch_or(USED, Ordering::Acquire);
        }
        // SAFETY: Only `&'static` timers are stored, apart from the used bit.
        unsafe { &*current.map_addr(|address| address & !USED) }
    }

    /// See [`arm`].
    pub fn arm(&self, deadline: Instant) {
        self.use_current().source().arm(deadline);
    }

    /// See [`disarm`].
    pub fn disarm(&self) {
        self.use_current().source().disarm();
    }
}
