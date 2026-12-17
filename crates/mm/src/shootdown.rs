use core::sync::atomic::{AtomicUsize, Ordering};

use base::VirtualAddress;
use cpu::{Arch, Mmu};
use percpu::AtomicCpuSet;
use smp::{Ipi, Target};
use sync::IrqSpinlock;

// One shootdown runs at a time, described by the statics below. The CPUs that
// still have to remove their cached translations are pending, and each one
// removes itself once it did, either as it receives the IPI, or while it
// waits to start a shootdown itself, as it may have interrupts disabled.

/// Held while a shootdown runs.
static LOCK: IrqSpinlock<()> = IrqSpinlock::new(());
/// The start of the range of the running shootdown.
static START: AtomicUsize = AtomicUsize::new(0);
/// The size of the range of the running shootdown.
static SIZE: AtomicUsize = AtomicUsize::new(0);
/// The CPUs that have not removed their cached translations of the range
/// yet. Adding them publishes the range.
static PENDING: AtomicCpuSet = AtomicCpuSet::new();

/// Removes the cached translations of the `size` bytes at `start` on all
/// online CPUs, e.g. after unmapping them, and waits until they did.
///
/// CPUs that come online later only cache translations of memory that is
/// never unmapped, e.g. the kernel image, before they do, as they start
/// without cached translations.
///
/// Waits for the other CPUs, so this must not be called while holding a lock
/// that they may wait for with interrupts disabled, which would deadlock.
pub fn shootdown(start: VirtualAddress, size: usize) {
    let _guard = loop {
        if let Some(guard) = LOCK.try_lock() {
            break guard;
        }
        // The CPU that holds the lock may wait for this one.
        handle();
        core::hint::spin_loop();
    };

    START.store(start.get(), Ordering::Relaxed);
    SIZE.store(size, Ordering::Relaxed);
    PENDING.insert_all(&smp::others());
    // The set itself, so that CPUs that remove themselves meanwhile, as they
    // wait to start a shootdown, may be skipped.
    smp::send_ipi(Target::Set(&PENDING), Ipi::Shootdown);

    flush(start, size);
    while !PENDING.is_empty() {
        core::hint::spin_loop();
    }
}

/// Removes the current CPU's cached translations of the running shootdown,
/// unless it did already, or none is running.
fn handle() {
    // Interrupts are disabled, so that a handler on this CPU does not remove
    // it from the pending CPUs in between, which could end this shootdown
    // and start another one.
    cpu::without_interrupts(|| {
        let index = percpu::index();
        if PENDING.contains(index) {
            flush(
                VirtualAddress::new(START.load(Ordering::Relaxed)),
                SIZE.load(Ordering::Relaxed),
            );
            PENDING.remove(index);
        }
    });
}

/// Removes the current CPU's cached translations of the `size` bytes at
/// `start`.
fn flush(start: VirtualAddress, size: usize) {
    for offset in (0..size).step_by(Arch::PAGE_SIZE as usize) {
        Arch::flush(start + offset);
    }
}

fn init() {
    smp::set_handler(Ipi::Shootdown, handle);
}

init::task! {
    name: "mm.init-shootdowns",
    entails: [&crate::MAPPINGS_READY],
    run: init,
}
