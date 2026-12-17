//! Exhaustive interleaving tests, run with:
//!
//! ```sh
//! RUSTFLAGS="--cfg loom" cargo test -p sync --profile loom --lib
//! ```
//!
//! The preemption bound can be raised with `LOOM_MAX_PREEMPTIONS`.

use core::sync::atomic::Ordering;

use loom::{
    cell::UnsafeCell,
    sync::{Arc, Condvar, Mutex as LoomMutex, atomic::AtomicBool},
    thread,
};

use cpu::{Arch, Cpu};

use crate::{Lockable, Locked, Once, Park, RawIrqSpinlock, RawMutex, RawSpinlock, WaitQueue};

/// Runs `f` under every interleaving with at most a few preemptions.
///
/// Without a bound, spin loops make the number of interleavings explode,
/// while most concurrency bugs already show up with two or three preemptions.
fn model(f: impl Fn() + Send + Sync + 'static) {
    let mut builder = loom::model::Builder::new();
    builder.preemption_bound.get_or_insert(3);
    builder.check(f);
}

/// Parks on a fresh "notified" flag per [`Park::prepare_park`].
///
/// This does not use `loom::thread::park`, as loom shares its state with
/// the blocking of its own mutex, which drops a pending unpark when a thread
/// that was blocked on [`LoomLock`] is woken up.
struct LoomPark;

struct Parker {
    notified: LoomMutex<bool>,
    unparked: Condvar,
}

/// SAFETY: Each token has its own [`Parker::notified`] flag. [`Self::unpark`]
/// sets it under the mutex and [`Self::park`] waits until it is set, so an
/// early unpark is not lost.
unsafe impl Park for LoomPark {
    type Token = Arc<Parker>;

    fn prepare_park() -> Self::Token {
        Arc::new(Parker {
            notified: LoomMutex::new(false),
            unparked: Condvar::new(),
        })
    }

    fn park(token: Self::Token) {
        let mut notified = token.notified.lock().unwrap();
        while !*notified {
            notified = token.unparked.wait(notified).unwrap();
        }
    }

    fn unpark(token: &Self::Token) {
        *token.notified.lock().unwrap() = true;
        token.unparked.notify_one();
    }
}

/// A blocking lock built on the loom primitives.
///
/// Loom can switch back and forth between two spinning threads forever,
/// without ever running the thread that holds the lock, so a spinlock
/// cannot be contended by more than two threads in a model. This lock is
/// used instead to protect the wait queues where more threads are needed.
struct LoomLock {
    locked: LoomMutex<bool>,
    unlocked: Condvar,
}

/// SAFETY: [`Self::locked`] only changes under the loom mutex, which provides
/// the ordering. Acquiring succeeds only by changing it from false to true,
/// and [`Self::unlock`] sets it back to false.
unsafe impl Lockable for LoomLock {
    type Token = ();

    fn init() -> Self {
        Self {
            locked: LoomMutex::new(false),
            unlocked: Condvar::new(),
        }
    }

    fn try_lock(&self) -> Option<Self::Token> {
        let mut locked = self.locked.lock().unwrap();
        (!core::mem::replace(&mut *locked, true)).then_some(())
    }

    fn lock(&self) -> Self::Token {
        let mut locked = self.locked.lock().unwrap();
        while *locked {
            locked = self.unlocked.wait(locked).unwrap();
        }
        *locked = true;
    }

    unsafe fn unlock(&self, _token: Self::Token) {
        *self.locked.lock().unwrap() = false;
        self.unlocked.notify_one();
    }
}

type Mutex = RawMutex<LoomPark, LoomLock>;
type Queue = WaitQueue<LoomPark, LoomLock>;

/// A counter whose value lives in a loom cell next to the lock,
/// so loom reports any access that the lock does not order.
struct Counter<L: Lockable> {
    lock: Locked<(), L>,
    value: UnsafeCell<usize>,
}

/// SAFETY: `value` is only accessed while holding `lock`.
unsafe impl<L: Lockable + Sync> Sync for Counter<L> {}

impl<L: Lockable> Counter<L> {
    fn new() -> Self {
        Self {
            lock: Locked::new(()),
            value: UnsafeCell::new(0),
        }
    }

    fn increment(&self) {
        let _guard = self.lock.lock();
        // SAFETY: We hold the lock.
        self.value.with_mut(|value| unsafe { *value += 1 });
    }

    fn get(&self) -> usize {
        let _guard = self.lock.lock();
        // SAFETY: We hold the lock.
        self.value.with(|value| unsafe { *value })
    }
}

/// Increments the counter from `threads` threads plus the main thread.
fn contend<L: Lockable + Send + Sync + 'static>(threads: usize) {
    model(move || {
        let counter = Arc::new(Counter::<L>::new());

        let handles: std::vec::Vec<_> = (0..threads)
            .map(|_| {
                let counter = counter.clone();
                thread::spawn(move || counter.increment())
            })
            .collect();

        counter.increment();
        for handle in handles {
            handle.join().unwrap();
        }

        assert_eq!(counter.get(), threads + 1);
    });
}

#[test]
fn spinlock_mutual_exclusion() {
    // See `LoomLock` for why there is only one other thread.
    contend::<RawSpinlock>(1);
}

#[test]
fn irq_spinlock_mutual_exclusion() {
    // See `LoomLock` for why there is only one other thread.
    contend::<RawIrqSpinlock>(1);
}

#[test]
fn irq_spinlock_restores_interrupts() {
    model(|| {
        let lock = Arc::new(Locked::<(), RawIrqSpinlock>::new(()));

        let handle = {
            let lock = lock.clone();
            thread::spawn(move || {
                if let Some(guard) = lock.try_lock() {
                    assert!(!Arch::interrupts_enabled());
                    drop(guard);
                }
                assert!(Arch::interrupts_enabled());
            })
        };

        drop(lock.lock());
        assert!(Arch::interrupts_enabled());
        handle.join().unwrap();
    });
}

#[test]
fn mutex_mutual_exclusion() {
    // Loom reports a deadlock if a wakeup is lost and a thread parks forever.
    contend::<Mutex>(2);
}

#[test]
fn mutex_with_spinlock_queue() {
    // The default queue lock, with as many threads as loom can handle,
    // see `LoomLock`. More threads are covered by the std stress tests,
    // also under Miri, though without exploring every interleaving.
    contend::<RawMutex<LoomPark>>(1);
}

#[test]
fn mutex_try_lock() {
    model(|| {
        let mutex = Arc::new(Locked::<(), Mutex>::new(()));

        let handle = {
            let mutex = mutex.clone();
            thread::spawn(move || drop(mutex.lock()))
        };

        if let Some(guard) = mutex.try_lock() {
            drop(guard);
        }
        handle.join().unwrap();

        assert!(mutex.try_lock().is_some());
    });
}

#[test]
fn wait_queue_wake_one() {
    model(|| {
        let queue = Arc::new(Queue::new());
        let ready = Arc::new(AtomicBool::new(false));

        let handle = {
            let (queue, ready) = (queue.clone(), ready.clone());
            thread::spawn(move || queue.wait_until(|| ready.load(Ordering::Acquire)))
        };

        ready.store(true, Ordering::Release);
        queue.wake_one();
        handle.join().unwrap();
    });
}

#[test]
fn wait_queue_default_lock() {
    model(|| {
        let queue = Arc::new(WaitQueue::<LoomPark>::new());
        let ready = Arc::new(AtomicBool::new(false));

        let handle = {
            let (queue, ready) = (queue.clone(), ready.clone());
            thread::spawn(move || {
                queue.wait_until(|| ready.load(Ordering::Acquire));
                assert!(Arch::interrupts_enabled());
            })
        };

        ready.store(true, Ordering::Release);
        queue.wake_one();
        assert!(Arch::interrupts_enabled());
        handle.join().unwrap();
    });
}

#[test]
fn wait_queue_wake_all() {
    model(|| {
        let queue = Arc::new(Queue::new());
        let ready = Arc::new(AtomicBool::new(false));

        let handles: std::vec::Vec<_> = (0..2)
            .map(|_| {
                let (queue, ready) = (queue.clone(), ready.clone());
                thread::spawn(move || queue.wait_until(|| ready.load(Ordering::Acquire)))
            })
            .collect();

        ready.store(true, Ordering::Release);
        queue.wake_all();
        for handle in handles {
            handle.join().unwrap();
        }
    });
}

/// A [`Once`] with data in a loom cell next to it, which is written before
/// the cell is set, so loom reports a read of it that `set` and `try_get`
/// do not order.
struct Published {
    once: Once<u32>,
    data: UnsafeCell<usize>,
}

/// SAFETY: `data` is only written before `once` is set, and only read after
/// it is.
unsafe impl Sync for Published {}

#[test]
fn once_publishes_its_value() {
    model(|| {
        let published = Arc::new(Published {
            once: Once::new(),
            data: UnsafeCell::new(0),
        });

        let handle = {
            let published = published.clone();
            thread::spawn(move || {
                // SAFETY: Nothing reads `data` before `once` is set.
                published.data.with_mut(|data| unsafe { *data = 1 });
                published.once.set(2);
            })
        };

        if let Some(&value) = published.once.try_get() {
            assert_eq!(value, 2);
            // SAFETY: `once` is set, so `data` is no longer written.
            published.data.with(|data| assert_eq!(unsafe { *data }, 1));
        }
        handle.join().unwrap();
    });
}
