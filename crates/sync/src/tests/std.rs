use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::{sync::Arc, thread};

use cpu::{Arch, Cpu};

use crate::{IrqSpinlock, Mutex, Once, Park, Spinlock, WaitQueue};

const THREADS: usize = 8;
const ITERATIONS: usize = if cfg!(miri) { 50 } else { 10_000 };

/// Parks using the standard library, which already guarantees
/// that an early unpark is not lost.
struct StdPark;

/// SAFETY: An [`unpark`] before [`thread::park`] makes that park return.
/// The token is per thread rather than per wait, so a stale unpark can cause
/// a spurious return, which [`Park`] allows.
///
/// [`unpark`]: thread::Thread::unpark
unsafe impl Park for StdPark {
    type Token = thread::Thread;

    fn prepare_park() -> Self::Token {
        thread::current()
    }

    fn park(_token: Self::Token) {
        thread::park();
    }

    fn unpark(token: &Self::Token) {
        token.unpark();
    }
}

#[test]
fn spinlock_counter() {
    let counter = Spinlock::new(0);

    thread::scope(|s| {
        for _ in 0..THREADS {
            s.spawn(|| {
                for _ in 0..ITERATIONS {
                    *counter.lock() += 1;
                }
            });
        }
    });

    assert_eq!(*counter.lock(), THREADS * ITERATIONS);
}

#[test]
fn mutex_counter() {
    let counter = Mutex::<_, StdPark>::new(0);

    thread::scope(|s| {
        for _ in 0..THREADS {
            s.spawn(|| {
                for _ in 0..ITERATIONS {
                    let mut guard = counter.lock();
                    let value = *guard;
                    // Make contention, and with it parking, more likely.
                    thread::yield_now();
                    *guard = value + 1;
                }
            });
        }
    });

    assert_eq!(*counter.lock(), THREADS * ITERATIONS);
}

#[test]
fn mutex_try_lock() {
    let mutex = Mutex::<_, StdPark>::new(());

    let guard = mutex.lock();
    assert!(mutex.try_lock().is_none());
    drop(guard);
    assert!(mutex.try_lock().is_some());
}

#[test]
fn wake_one_without_waiters() {
    let queue = WaitQueue::<StdPark>::new();
    assert!(!queue.wake_one());
}

#[test]
fn wake_all() {
    let queue = WaitQueue::<StdPark>::new();
    let ready = AtomicBool::new(false);
    let woken = AtomicUsize::new(0);

    thread::scope(|s| {
        for _ in 0..THREADS {
            s.spawn(|| {
                queue.wait_until(|| ready.load(Ordering::Acquire));
                woken.fetch_add(1, Ordering::Relaxed);
            });
        }

        thread::sleep(std::time::Duration::from_millis(50));
        ready.store(true, Ordering::Release);
        queue.wake_all();
    });

    assert_eq!(woken.load(Ordering::Relaxed), THREADS);
}

#[test]
fn irq_spinlock_counter() {
    let counter = IrqSpinlock::new(0);

    thread::scope(|s| {
        for _ in 0..THREADS {
            s.spawn(|| {
                for _ in 0..ITERATIONS {
                    *counter.lock() += 1;
                    assert!(Arch::interrupts_enabled());
                }
            });
        }
    });

    assert_eq!(*counter.lock(), THREADS * ITERATIONS);
}

#[test]
fn irq_spinlock_disables_interrupts() {
    let lock = IrqSpinlock::new(());

    assert!(Arch::interrupts_enabled());
    let guard = lock.lock();
    assert!(!Arch::interrupts_enabled());
    drop(guard);
    assert!(Arch::interrupts_enabled());
}

#[test]
fn irq_spinlock_nested() {
    let (outer, inner) = (IrqSpinlock::new(()), IrqSpinlock::new(()));

    let outer_guard = outer.lock();
    let inner_guard = inner.lock();
    drop(inner_guard);
    // The inner lock must restore the state of the outer lock, not enable.
    assert!(!Arch::interrupts_enabled());
    drop(outer_guard);
    assert!(Arch::interrupts_enabled());
}

#[test]
fn irq_spinlock_keeps_interrupts_disabled() {
    let lock = IrqSpinlock::new(());

    let state = Arch::disable_interrupts();
    drop(lock.lock());
    assert!(!Arch::interrupts_enabled());

    // SAFETY: There are no interrupt handlers on the host.
    unsafe { Arch::restore_interrupts(state) };
    assert!(Arch::interrupts_enabled());
}

#[test]
fn irq_spinlock_failed_try_lock() {
    let lock = IrqSpinlock::new(());

    let guard = lock.lock();
    thread::scope(|s| {
        s.spawn(|| {
            assert!(lock.try_lock().is_none());
            // A failed attempt must restore the state it saved.
            assert!(Arch::interrupts_enabled());
        });
    });
    drop(guard);
}

#[test]
fn locked_extras() {
    let mut lock = Spinlock::<u32>::default();
    *lock.get_mut() = 7;
    assert_eq!(std::format!("{lock:?}"), "Locked { data: 7, .. }");

    let guard = lock.lock();
    assert_eq!(std::format!("{lock:?}"), "Locked { data: <locked>, .. }");
    drop(guard);

    assert_eq!(lock.into_inner(), 7);
}

#[test]
fn once_has_no_value_at_first() {
    let once = Once::<u32>::new();
    assert_eq!(once.try_get(), None);
}

#[test]
fn once_returns_its_value() {
    let once = Once::new();
    once.set(5);
    assert_eq!(once.try_get(), Some(&5));
    assert_eq!(*once.get(), 5);
}

#[test]
#[should_panic = "the value is already set"]
fn once_cannot_be_set_twice() {
    let once = Once::new();
    once.set(1);
    once.set(2);
}

#[test]
#[should_panic = "the value is not set yet"]
fn once_cannot_be_read_before_it_is_set() {
    Once::<u32>::new().get();
}

#[test]
fn once_drops_its_value() {
    let value = Arc::new(());
    let once = Once::new();
    once.set(value.clone());
    assert_eq!(Arc::strong_count(&value), 2);
    drop(once);
    assert_eq!(Arc::strong_count(&value), 1);
}

#[test]
fn once_is_shared_between_threads() {
    let once = Once::new();
    thread::scope(|s| {
        s.spawn(|| once.set(7));
    });
    thread::scope(|s| {
        for _ in 0..THREADS {
            s.spawn(|| assert_eq!(*once.get(), 7));
        }
    });
}
