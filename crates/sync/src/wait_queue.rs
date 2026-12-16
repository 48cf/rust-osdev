use core::ptr::NonNull;

use intrusive::{Links, List, Node};

use crate::{Lockable, Locked, Park, RawIrqSpinlock, shim::const_fn};

/// A FIFO queue of parked threads.
///
/// The queue is intrusive and does not allocate: each waiter lives on the
/// stack of its thread, which stays alive while the thread is parked.
///
/// The queue is protected by `L`, which must be safe to take from every
/// context the queue is woken from. By default, it is a [`RawIrqSpinlock`],
/// so that interrupt handlers can wake up threads.
pub struct WaitQueue<P: Park, L: Lockable = RawIrqSpinlock> {
    list: Locked<Waiters<P>, L>,
}

impl<P: Park, L: Lockable> WaitQueue<P, L> {
    const_fn! {
        pub const fn new() -> Self {
            Self {
                list: Locked::new(Waiters(List::new())),
            }
        }
    }

    /// Blocks the current thread until `cond` returns `true`.
    ///
    /// Any change that may make `cond` return `true` must be made visible
    /// before calling [`Self::wake_one`] or [`Self::wake_all`].
    pub fn wait_until(&self, mut cond: impl FnMut() -> bool) {
        while !cond() {
            let token = P::prepare_park();
            let waiter = Waiter::new(token.clone());
            // SAFETY: `waiter` is declared before the registration,
            // so it is dropped after it.
            let _registration = unsafe { Registration::new(self, &waiter) };

            // Check again now that we are visible to wakers: a wakeup that
            // happened before we were enqueued has already made `cond` true,
            // and one that happens after will unpark us.
            if cond() {
                return;
            }

            P::park(token);
        }
    }

    /// Wakes up the longest waiting thread, returns whether a thread was woken up.
    pub fn wake_one(&self) -> bool {
        let mut list = self.list.lock();
        match list.0.pop_front() {
            Some(waiter) => {
                // SAFETY: Waiters unlink themselves under the lock before they
                // are dropped, so the waiter is alive while we hold it.
                P::unpark(unsafe { &waiter.as_ref().token });
                true
            }
            None => false,
        }
    }

    /// Wakes up all waiting threads.
    pub fn wake_all(&self) {
        let mut list = self.list.lock();
        // Woken threads cannot enqueue themselves again while we hold the lock,
        // so this terminates.
        while let Some(waiter) = list.0.pop_front() {
            // SAFETY: See `wake_one`.
            P::unpark(unsafe { &waiter.as_ref().token });
        }
    }
}

impl<P: Park, L: Lockable> Default for WaitQueue<P, L> {
    fn default() -> Self {
        Self::new()
    }
}

/// A node of the queue, living on the stack of the waiting thread.
/// The links are only accessed while holding the lock of the queue.
struct Waiter<P: Park> {
    token: P::Token,
    links: Links<Self>,
}

impl<P: Park> Waiter<P> {
    fn new(token: P::Token) -> Self {
        Self {
            token,
            links: Links::new(),
        }
    }
}

/// SAFETY: [`Self::links`] always returns the waiter's only [`Links`],
/// which are used for nothing else.
unsafe impl<P: Park> Node for Waiter<P> {
    fn links(&self) -> &Links<Self> {
        &self.links
    }
}

/// The list of waiters, protected by the lock of the queue.
struct Waiters<P: Park>(List<Waiter<P>>);

/// SAFETY: The waiters are only accessed while holding the lock that
/// protects the list, and their tokens are [`Sync`].
unsafe impl<P: Park> Send for Waiters<P> {}

/// Keeps a waiter enqueued and unlinks it on drop.
struct Registration<'a, P: Park, L: Lockable> {
    queue: &'a WaitQueue<P, L>,
    waiter: &'a Waiter<P>,
}

impl<'a, P: Park, L: Lockable> Registration<'a, P, L> {
    /// Enqueues the waiter.
    ///
    /// # Safety
    ///
    /// The caller ensures that the registration is dropped before
    /// the waiter goes out of scope, i.e. it is not leaked.
    unsafe fn new(queue: &'a WaitQueue<P, L>, waiter: &'a Waiter<P>) -> Self {
        // SAFETY: The waiter outlives the registration, which unlinks it.
        unsafe { queue.list.lock().0.push_back(NonNull::from(waiter)) };
        Self { queue, waiter }
    }
}

impl<P: Park, L: Lockable> Drop for Registration<'_, P, L> {
    fn drop(&mut self) {
        // A waker may have unlinked us already, in which case this does nothing.
        // SAFETY: The waiter is only ever linked into this queue.
        unsafe { self.queue.list.lock().0.unlink(self.waiter) };
    }
}
