use core::sync::atomic::{AtomicUsize, Ordering};
use std::{thread, vec::Vec};

use crate::{
    __percpu_end, __percpu_start, AtomicCpuSet, CpuSet, Cpus, Local, MAX_CPUS, index, init_cpu,
    region, region_size,
};

crate::percpu! {
    static COUNTER: AtomicUsize = AtomicUsize::new(7);

    /// A variable with an initial value computed at runtime.
    static NAME: &'static str = thread::current().name().map_or("unnamed", |_| "named");

    static LOCAL: Local<u32> = Local::new(100);
}

crate::percpu! {
    static POINTER: Local<*const u8> = Local::new(core::ptr::null());
}

/// The CPUs that `tests.ld` has regions for, including the boot CPU.
const CPUS: usize = 32;

/// Runs `f` on a new thread, which acts as a new CPU, and passes it the
/// CPU's index. Each test CPU gets its own index, as the tests run in
/// parallel, and the boot CPU's is left to `the_boot_cpu_uses_the_section`.
fn on_cpu<R: Send + 'static>(f: impl FnOnce(usize) -> R + Send + 'static) -> R {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let index = NEXT.fetch_add(1, Ordering::Relaxed);
    assert!(index < CPUS, "tests.ld has no region for CPU {index}");
    thread::spawn(move || {
        // SAFETY: `tests.ld` reserves the region, no other thread gets the
        // index, and the thread uses no per-CPU variables before this.
        unsafe { init_cpu(index) };
        f(index)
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
    let (cpu, index) = on_cpu(|cpu| (cpu, index()));
    assert_eq!(index, cpu);
}

#[test]
fn copies_are_in_the_region_of_their_cpu() {
    let (cpu, address) = on_cpu(|cpu| (cpu, core::ptr::from_ref(COUNTER.get()).addr()));
    let start = region(cpu).addr();
    assert!((start..start + region_size()).contains(&address));
}

#[test]
fn cpus_have_their_own_initialized_copies() {
    let counts: Vec<_> = (0..4)
        .map(|cpu| {
            on_cpu(move |_| {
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
    assert_eq!(on_cpu(|_| *NAME.get()), "unnamed");
}

#[test]
fn local_values_are_read_and_written_per_cpu() {
    let values: Vec<_> = (0..4)
        .map(|cpu| {
            on_cpu(move |_| {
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
    let value = on_cpu(|_| {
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
        unsafe { init_cpu(0) };
        (index(), core::ptr::from_ref(COUNTER.get()) as usize)
    })
    .join()
    .unwrap();

    assert_eq!(index, 0);
    let start = (&raw const __percpu_start) as usize;
    let end = (&raw const __percpu_end) as usize;
    assert!((start..end).contains(&address));
}

#[test]
fn copies_of_other_cpus_are_found_once_set_up() {
    let cpu = on_cpu(|cpu| {
        COUNTER.get().store(42, Ordering::Relaxed);
        cpu
    });
    let copy = COUNTER.get_on(cpu).expect("the CPU is set up");
    assert_eq!(copy.load(Ordering::Relaxed), 42);
    assert!(COUNTER.get_on(CPUS - 1).is_none());
    assert!(COUNTER.get_on(MAX_CPUS).is_none());
}

#[test]
fn cpu_sets_add_and_remove_cpus() {
    let mut set = CpuSet::new();
    assert!(set.is_empty());
    assert!(set.insert(3) && set.insert(64) && set.insert(MAX_CPUS - 1));
    assert!(!set.insert(3));
    assert!(set.contains(64) && !set.contains(4) && !set.contains(MAX_CPUS));
    assert_eq!(set.into_iter().collect::<Vec<_>>(), [3, 64, MAX_CPUS - 1]);

    let copy = set;
    assert!(set.remove(64) && !set.remove(64));
    assert_eq!(set.into_iter().collect::<Vec<_>>(), [3, MAX_CPUS - 1]);
    assert_eq!(copy.into_iter().collect::<Vec<_>>(), [3, 64, MAX_CPUS - 1]);
}

#[test]
fn atomic_cpu_sets_add_and_remove_cpus() {
    let set = AtomicCpuSet::new();
    assert!(set.is_empty());
    assert!(set.insert(5) && !set.insert(5));

    let mut others = CpuSet::new();
    others.insert(5);
    others.insert(700);
    set.insert_all(&others);
    assert_eq!(set.load(), others);

    assert!(set.remove(700) && !set.remove(700));
    assert!(set.contains(5) && !set.contains(700) && !set.contains(MAX_CPUS));
    assert_eq!(set.load().into_iter().collect::<Vec<_>>(), [5]);
}

#[test]
fn both_sets_are_read_as_cpus() {
    let mut set = CpuSet::new();
    set.insert(9);
    let atomic = AtomicCpuSet::new();
    atomic.insert(9);
    for cpus in [&set as &dyn Cpus, &atomic] {
        assert!(cpus.contains(9) && !cpus.contains(10));
        assert_eq!(cpus.load(), set);
    }
}
