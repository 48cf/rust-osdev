use core::{cell::UnsafeCell, mem::MaybeUninit, sync::atomic::Ordering};

use crate::shim::{AtomicU8, const_fn};

/// The cell has no value.
const EMPTY: u8 = 0;
/// A thread claimed the cell and is writing the value.
const SETTING: u8 = 1;
/// The value is written, and only read from now on.
const SET: u8 = 2;

/// A cell whose value is set once and then only read, e.g. a global that is
/// only known at boot.
pub struct Once<T> {
    state: AtomicU8,
    value: UnsafeCell<MaybeUninit<T>>,
}

/// SAFETY: Only the thread that claims the cell writes the value, and other
/// threads only read it once `SET` is published, so they share `&T`,
/// which needs `T: Sync`. The value may be set on one thread and dropped on
/// another, which needs `T: Send`.
unsafe impl<T: Send + Sync> Sync for Once<T> {}

impl<T> Once<T> {
    const_fn! {
        /// Returns a cell without a value.
        pub const fn new() -> Self {
            Self {
                state: AtomicU8::new(EMPTY),
                value: UnsafeCell::new(MaybeUninit::uninit()),
            }
        }
    }

    /// Sets the value.
    ///
    /// # Panics
    ///
    /// Panics if the value is already set, or being set by another thread.
    pub fn set(&self, value: T) {
        let claimed = self
            .state
            .compare_exchange(EMPTY, SETTING, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok();
        assert!(claimed, "the value is already set");
        // SAFETY: Only the thread that claimed the cell writes the value, and
        // no thread reads it before the state is `SET`.
        unsafe { (*self.value.get()).write(value) };
        // Pairs with the `Acquire` load in `try_get`, which then sees the
        // value.
        self.state.store(SET, Ordering::Release);
    }

    /// Returns the value, or [`None`] if it is not set yet, which includes
    /// while another thread is setting it.
    pub fn try_get(&self) -> Option<&T> {
        // Pairs with the `Release` store in `set`.
        let set = self.state.load(Ordering::Acquire) == SET;
        // SAFETY: The value is written before the state is `SET`, and never
        // written again.
        set.then(|| unsafe { (*self.value.get()).assume_init_ref() })
    }

    /// Returns the value.
    ///
    /// # Panics
    ///
    /// Panics if the value is not set yet, which includes while another
    /// thread is setting it.
    pub fn get(&self) -> &T {
        self.try_get().expect("the value is not set yet")
    }
}

impl<T> Default for Once<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Drop for Once<T> {
    fn drop(&mut self) {
        // `&mut self` orders this after `set`, so it needs no ordering.
        if self.state.load(Ordering::Relaxed) == SET {
            // SAFETY: The value is set, and dropped only here.
            unsafe { self.value.get_mut().assume_init_drop() };
        }
    }
}
