use core::{
    cell::UnsafeCell,
    fmt::{Debug, Formatter},
    marker::PhantomData,
    mem::ManuallyDrop,
    ops::{Deref, DerefMut},
};

use crate::shim::const_fn;

/// A raw lock without any data attached to it.
///
/// # Safety
///
/// The implementor ensures mutual exclusion: while a token returned by
/// [`Self::try_lock`] or [`Self::lock`] has not been passed to
/// [`Self::unlock`], no other call to either of them succeeds.
///
/// Acquiring the lock must synchronize with the previous [`Self::unlock`],
/// i.e. use at least [`Acquire`] and [`Release`] ordering respectively.
///
/// [`Acquire`]: core::sync::atomic::Ordering::Acquire
/// [`Release`]: core::sync::atomic::Ordering::Release
pub unsafe trait Lockable {
    /// Proof of holding the lock, carrying any state needed to release it,
    /// e.g. the saved interrupt state.
    type Token;

    /// Unlocked initial state.
    #[cfg(not(loom))]
    const INIT: Self;

    /// Unlocked initial state.
    #[cfg(loom)]
    fn init() -> Self;

    /// Attempts to acquire the lock without blocking.
    ///
    /// Returns [`None`] if the lock is already held.
    fn try_lock(&self) -> Option<Self::Token>;

    /// Acquires the lock, blocking until it is available.
    fn lock(&self) -> Self::Token;

    /// Releases the lock.
    ///
    /// # Safety
    ///
    /// The caller ensures that the lock is currently held and that the token
    /// comes from the [`Self::try_lock`] or [`Self::lock`] call on this lock
    /// that acquired it.
    unsafe fn unlock(&self, token: Self::Token);
}

pub struct Locked<T, L: Lockable> {
    lock: L,
    inner: UnsafeCell<T>,
}

impl<T, L: Lockable> Locked<T, L> {
    const_fn! {
        pub const fn new(value: T) -> Self {
            Self {
                #[cfg(not(loom))]
                lock: L::INIT,
                #[cfg(loom)]
                lock: L::init(),
                inner: UnsafeCell::new(value),
            }
        }
    }

    pub fn lock(&self) -> LockGuard<'_, T, L> {
        let token = self.lock.lock();
        // SAFETY: We just acquired the lock.
        unsafe { LockGuard::new(self, token) }
    }

    pub fn try_lock(&self) -> Option<LockGuard<'_, T, L>> {
        self.lock
            .try_lock()
            // SAFETY: See above.
            .map(|token| unsafe { LockGuard::new(self, token) })
    }

    /// Returns a pointer to the data, without locking.
    ///
    /// Accessing the data through it is only sound while no other context
    /// accesses it, e.g. if the holder of the lock never runs again.
    pub fn data_ptr(&self) -> *mut T {
        self.inner.get()
    }

    pub fn get_mut(&mut self) -> &mut T {
        self.inner.get_mut()
    }

    pub fn into_inner(self) -> T {
        self.inner.into_inner()
    }
}

impl<T: Default, L: Lockable> Default for Locked<T, L> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T: Debug, L: Lockable> Debug for Locked<T, L> {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        let mut debug = f.debug_struct("Locked");
        // Never block here, the lock may be held by the caller.
        match self.try_lock() {
            Some(guard) => debug.field("data", &&*guard),
            None => debug.field("data", &format_args!("<locked>")),
        };
        debug.finish_non_exhaustive()
    }
}

/// SAFETY: Access to the underlying data is synchronized
/// by the given implementation of [`Lockable`].
unsafe impl<T: Send, L: Lockable + Sync> Sync for Locked<T, L> {}

pub struct LockGuard<'a, T, L: Lockable> {
    locked: &'a Locked<T, L>,
    token: ManuallyDrop<L::Token>,
    _not_send: PhantomData<*const ()>,
}

/// SAFETY: A shared guard only hands out `&T` through [`Deref`], which may be
/// shared across threads for `T: Sync`. The `*const ()` marker exists only to
/// keep the guard from being [`Send`].
unsafe impl<T: Sync, L: Lockable> Sync for LockGuard<'_, T, L> {}

impl<'a, T, L: Lockable> LockGuard<'a, T, L> {
    /// # Safety
    ///
    /// The caller ensures that the lock of `locked` is currently held and
    /// that the token comes from the [`Lockable::try_lock`] or
    /// [`Lockable::lock`] call that acquired it. Ownership of the token
    /// passes to the guard, which releases the lock on drop.
    unsafe fn new(locked: &'a Locked<T, L>, token: L::Token) -> Self {
        Self {
            locked,
            token: ManuallyDrop::new(token),
            _not_send: PhantomData,
        }
    }
}

impl<T, L: Lockable> Deref for LockGuard<'_, T, L> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: We hold the lock.
        unsafe { &*self.locked.inner.get() }
    }
}

impl<T, L: Lockable> DerefMut for LockGuard<'_, T, L> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: We hold the lock.
        unsafe { &mut *self.locked.inner.get() }
    }
}

impl<T, L: Lockable> Drop for LockGuard<'_, T, L> {
    fn drop(&mut self) {
        // SAFETY: The guard holds the lock, which its token acquired, and
        // `drop` runs at most once, so the token is taken and unlocks once.
        unsafe { self.locked.lock.unlock(ManuallyDrop::take(&mut self.token)) };
    }
}
