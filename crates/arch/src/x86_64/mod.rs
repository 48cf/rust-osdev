mod exceptions;
mod gdt;
mod pit;
mod tsc;

/// Sets up the boot CPU: loads its GDT, TSS and IDT, so that exceptions are
/// reported.
///
/// # Safety
///
/// The caller ensures that this is called once, on the boot CPU, right after
/// its per-CPU region is set up.
pub unsafe fn init_boot_cpu() {
    // SAFETY: Ensured by the caller.
    unsafe {
        exceptions::init();
        gdt::load();
        exceptions::load();
    };
}
