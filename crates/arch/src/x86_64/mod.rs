mod entry;
mod exceptions;
mod gdt;
mod idt;
mod interrupts;
mod lapic;
mod pic;
mod pit;
mod tsc;

/// Sets up the boot CPU: loads its GDT, TSS and IDT, so that exceptions are
/// reported and interrupts dispatched, and disables the legacy PIC.
///
/// # Safety
///
/// The caller ensures that this is called once, on the boot CPU, right after
/// its per-CPU region is set up.
pub unsafe fn init_boot_cpu() {
    pic::disable();
    interrupts::init();

    // SAFETY: Ensured by the caller.
    unsafe {
        idt::init();
        gdt::load();
        idt::load();
    };
}
