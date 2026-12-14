use core::sync::atomic::Ordering;

use crate::{
    Lockable, Locked, Park, RawSpinlock, WaitQueue,
    shim::{AtomicU8, const_fn},
};

/// A lock that parks the current thread while it is held by someone else.
///
/// Unlocking wakes up the longest waiting thread, which then races with
/// any thread trying to acquire the lock at the same time.
///
/// Unlocking only touches the queue if a thread may be waiting, so an
/// uncontended lock and unlock are a single atomic operation each.
///
/// The queue of waiting threads is protected by `L`, see [`WaitQueue`].
/// As a mutex is never taken in interrupt handlers, a plain spinlock is
/// enough by default.
pub struct RawMutex<P: Park, L: Lockable = RawSpinlock> {
    state: AtomicU8,
    waiters: WaitQueue<P, L>,
}

/// The mutex is not held.
const UNLOCKED: u8 = 0;
/// The mutex is held, and no thread is waiting.
const LOCKED: u8 = 1;
/// The mutex is held, and threads may be waiting.
const CONTENDED: u8 = 2;

pub type Mutex<T, P, L = RawSpinlock> = Locked<T, RawMutex<P, L>>;

impl<P: Park, L: Lockable> RawMutex<P, L> {
    const_fn! {
        pub const fn new() -> Self {
            Self {
                state: AtomicU8::new(UNLOCKED),
                waiters: WaitQueue::new(),
            }
        }
    }
}

impl<P: Park, L: Lockable> Default for RawMutex<P, L> {
    fn default() -> Self {
        Self::new()
    }
}

/// SAFETY: The mutex is held while `state` is not `UNLOCKED`. Both acquisition
/// paths move it away from `UNLOCKED` atomically with [`Acquire`] (the CAS in
/// [`Self::try_lock`], the swap in [`Self::lock`]), so only one of them can
/// succeed until [`Self::unlock`] stores `UNLOCKED` with [`Release`].
///
/// [`Acquire`]: Ordering::Acquire
/// [`Release`]: Ordering::Release
unsafe impl<P: Park, L: Lockable> Lockable for RawMutex<P, L> {
    type Token = ();

    #[cfg(not(loom))]
    const INIT: Self = Self::new();

    #[cfg(loom)]
    fn init() -> Self {
        Self::new()
    }

    fn try_lock(&self) -> Option<Self::Token> {
        self.state
            .compare_exchange(UNLOCKED, LOCKED, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
            .then_some(())
    }

    fn lock(&self) -> Self::Token {
        if self.try_lock().is_some() {
            return;
        }

        // Mark the mutex as contended before waiting, so that the unlock wakes
        // us up. If we get the mutex this way, it stays marked as contended,
        // as other threads may still be waiting.
        self.waiters
            .wait_until(|| self.state.swap(CONTENDED, Ordering::Acquire) == UNLOCKED);
    }

    unsafe fn unlock(&self, _token: Self::Token) {
        if self.state.swap(UNLOCKED, Ordering::Release) == CONTENDED {
            self.waiters.wake_one();
        }
    }
}
