use arch::{Arch, Cpu};

use crate::{Lockable, Locked, RawSpinlock, shim::const_fn};

/// A spinlock that disables delivery of external interrupts while it is held,
/// so that it can be shared with interrupt handlers.
///
/// Unlocking restores the state from before the lock was acquired,
/// so the guards of nested locks must be dropped in the reverse order
/// they were acquired in. Otherwise, interrupts may be enabled while
/// another of these locks is still held, which may deadlock. As dropping
/// guards out of order is safe, holding a guard must not be relied on
/// for memory safety by assuming that interrupts are disabled.
pub struct RawIrqSpinlock {
    inner: RawSpinlock,
}

pub type IrqSpinlock<T> = Locked<T, RawIrqSpinlock>;

impl RawIrqSpinlock {
    const_fn! {
        pub const fn new() -> Self {
            Self {
                inner: RawSpinlock::new(),
            }
        }
    }
}

impl Default for RawIrqSpinlock {
    fn default() -> Self {
        Self::new()
    }
}

/// SAFETY: Mutual exclusion and ordering come from the inner [`RawSpinlock`],
/// which is acquired only in [`Self::try_lock`]/[`Self::lock`] and released
/// only in [`Self::unlock`].
unsafe impl Lockable for RawIrqSpinlock {
    /// Whether interrupts were enabled before the lock was acquired.
    type Token = <Arch as Cpu>::InterruptState;

    #[cfg(not(loom))]
    const INIT: Self = Self::new();

    #[cfg(loom)]
    fn init() -> Self {
        Self::new()
    }

    fn try_lock(&self) -> Option<Self::Token> {
        let state = Arch::disable_interrupts();
        if self.inner.try_lock().is_some() {
            return Some(state);
        }

        // SAFETY: We just saved the state on this CPU, and restore it
        // to what it was before.
        unsafe { Arch::restore_interrupts(state) };
        None
    }

    fn lock(&self) -> Self::Token {
        // Interrupts are disabled before spinning, so an interrupt handler
        // cannot take the lock on this CPU while we hold it.
        let state = Arch::disable_interrupts();
        self.inner.lock();
        state
    }

    unsafe fn unlock(&self, token: Self::Token) {
        // SAFETY: Ensured by the caller.
        unsafe { self.inner.unlock(()) };
        // SAFETY: The token was saved on this CPU when the lock was acquired,
        // as the guard is not `Send`. If it enables interrupts, they were
        // enabled before, so the handlers are set up, and holding the lock
        // is never relied on for memory safety, see the type documentation.
        unsafe { Arch::restore_interrupts(token) };
    }
}
