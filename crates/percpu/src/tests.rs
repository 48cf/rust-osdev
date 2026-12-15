use core::sync::atomic::{AtomicUsize, Ordering};
use std::{alloc::Layout, thread, vec::Vec};

use crate::{__percpu_end, __percpu_start, Local, index, init_boot_cpu, init_cpu, region_size};

crate::percpu! {
    static COUNTER: AtomicUsize = AtomicUsize::new(7);
}

crate::percpu! {
    /// A variable with an initial value computed at runtime.
    static NAME: &'static str = thread::current().name().map_or("unnamed", |_| "named");
}

crate::percpu! {
    static LOCAL: Local<u32> = Local::new(100);
}

crate::percpu! {
    static POINTER: Local<*const u8> = Local::new(core::ptr::null());
}

/// Returns a new region that is never freed.
fn new_region() -> *mut u8 {
    let layout = Layout::from_size_align(region_size(), 4096).unwrap();
    // SAFETY: The size is not 0.
    let region = unsafe { std::alloc::alloc(layout) };
    assert!(!region.is_null());
    region
}

/// Runs `f` on a new thread, which acts as the CPU with `index`.
fn on_cpu<R: Send + 'static>(index: usize, f: impl FnOnce() -> R + Send + 'static) -> R {
    thread::spawn(move || {
        // SAFETY: The region is new and never freed, and the thread uses no
        // per-CPU variables before this.
        unsafe { init_cpu(new_region(), index) };
        f()
    })
    .join()
    .unwrap()
}

#[test]
fn regions_are_whole_pages() {
    assert!(region_size() > 0);
    assert_eq!(region_size() % 4096, 0);
}

#[test]
fn cpus_know_their_index() {
    assert_eq!(on_cpu(3, index), 3);
    assert_eq!(on_cpu(5, index), 5);
}

#[test]
fn cpus_have_their_own_initialized_copies() {
    let counts: Vec<_> = (0..4)
        .map(|cpu| {
            on_cpu(cpu, move || {
                assert_eq!(COUNTER.get().load(Ordering::Relaxed), 7);
                for _ in 0..cpu {
                    COUNTER.get().fetch_add(1, Ordering::Relaxed);
                }
                COUNTER.get().load(Ordering::Relaxed)
            })
        })
        .collect();
    assert_eq!(counts, [7, 8, 9, 10]);
}

#[test]
fn initial_values_are_computed_for_each_cpu() {
    assert_eq!(on_cpu(1, || *NAME.get()), "unnamed");
}

#[test]
fn local_values_are_read_and_written_per_cpu() {
    let values: Vec<_> = (0..4)
        .map(|cpu| {
            on_cpu(cpu, move || {
                assert_eq!(LOCAL.read(), 100);
                LOCAL.write(LOCAL.read() + cpu as u32);
                LOCAL.read()
            })
        })
        .collect();
    assert_eq!(values, [100, 101, 102, 103]);
}

#[test]
fn local_pointers_keep_their_value() {
    static TARGET: u8 = 42;
    let value = on_cpu(2, || {
        assert!(POINTER.read().is_null());
        POINTER.write(&TARGET);
        // SAFETY: The pointer was just set to a static.
        unsafe { *POINTER.read() }
    });
    assert_eq!(value, 42);
}

#[test]
fn the_boot_cpu_uses_the_section() {
    let (index, address) = thread::spawn(|| {
        // SAFETY: No other test sets up the section, and the thread uses no
        // per-CPU variables before this.
        unsafe { init_boot_cpu() };
        (index(), core::ptr::from_ref(COUNTER.get()) as usize)
    })
    .join()
    .unwrap();

    assert_eq!(index, 0);
    let start = (&raw const __percpu_start) as usize;
    let end = (&raw const __percpu_end) as usize;
    assert!((start..end).contains(&address));
}
