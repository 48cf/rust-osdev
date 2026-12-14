use core::sync::atomic::Ordering;

use crate::{
    Lockable, Locked,
    shim::{AtomicBool, const_fn, spin_loop},
};

#[derive(Default)]
pub struct RawSpinlock {
    flag: AtomicBool,
}

pub type Spinlock<T> = Locked<T, RawSpinlock>;

impl RawSpinlock {
    const_fn! {
        pub const fn new() -> Self {
            Self {
                flag: AtomicBool::new(false),
            }
        }
    }
}

/// SAFETY: Only one thread can change `flag` from false to true until
/// [`Self::unlock`] stores false again. Acquiring uses [`Acquire`] and
/// unlocking uses [`Release`].
///
/// [`Acquire`]: Ordering::Acquire
/// [`Release`]: Ordering::Release
unsafe impl Lockable for RawSpinlock {
    type Token = ();

    #[cfg(not(loom))]
    const INIT: Self = Self::new();

    #[cfg(loom)]
    fn init() -> Self {
        Self::new()
    }

    fn try_lock(&self) -> Option<Self::Token> {
        self.flag
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
            .then_some(())
    }

    fn lock(&self) -> Self::Token {
        while self
            .flag
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            while self.flag.load(Ordering::Relaxed) {
                spin_loop();
            }
        }
    }

    unsafe fn unlock(&self, _token: Self::Token) {
        self.flag.store(false, Ordering::Release);
    }
}
