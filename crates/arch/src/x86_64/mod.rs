mod entry;
mod exceptions;
mod gdt;
mod idt;
mod interrupts;
mod lapic;
mod pic;
mod pit;
mod tsc;

use core::sync::atomic::{AtomicU64, Ordering};

use cpu::x86_64::msr;

/// The MSR with the memory types that page table entries select by index.
const MSR_PAT: u32 = 0x277;

/// The PAT of the boot CPU, which all CPUs must have, as page table entries
/// select memory types by their index into it.
static BOOT_PAT: AtomicU64 = AtomicU64::new(0);

/// Sets up the boot CPU: loads its GDT, TSS and IDT, so that exceptions are
/// reported and interrupts dispatched, and disables the legacy PIC.
///
/// # Safety
///
/// The caller ensures that this is called once, on the boot CPU, right after
/// its per-CPU region is set up.
pub unsafe fn init_boot_cpu() {
    // SAFETY: Every x86-64 CPU has the MSR.
    BOOT_PAT.store(unsafe { msr::read(MSR_PAT) }, Ordering::Relaxed);

    pic::disable();
    interrupts::init();

    // SAFETY: Ensured by the caller.
    unsafe {
        idt::init();
        gdt::load();
        idt::load();
    };
}

/// Sets up a CPU other than the boot CPU: loads its GDT, TSS and IDT, and
/// sets up its local APIC and its timer.
///
/// # Safety
///
/// See [`crate::init_this_cpu`].
pub unsafe fn init_this_cpu() {
    // SAFETY: Ensured by the caller.
    unsafe {
        gdt::load();
        idt::load();
    }
    // SAFETY: Every x86-64 CPU has the MSR.
    let pat = unsafe { msr::read(MSR_PAT) };
    // The boot CPU stored its PAT before it started this one.
    assert_eq!(
        pat,
        BOOT_PAT.load(Ordering::Relaxed),
        "the PAT of CPU {} differs from the boot CPU's",
        percpu::index(),
    );
    lapic::init_this_cpu();
}
