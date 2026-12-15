use core::cell::UnsafeCell;

use cpu::x86_64::gdt::{Descriptor, Selector, Tss};

/// The kernel's code segment.
pub const KERNEL_CODE: Selector = Selector::new(1, 0);
/// The kernel's data segment.
pub const KERNEL_DATA: Selector = Selector::new(2, 0);
/// The CPU's TSS, which takes two entries.
pub const TSS: Selector = Selector::new(3, 0);

/// The GDT and the TSS of a CPU.
struct Tables {
    gdt: UnsafeCell<[Descriptor; 5]>,
    tss: UnsafeCell<Tss>,
}

// SAFETY: Only the CPU the tables belong to accesses them, in `load`.
unsafe impl Sync for Tables {}

percpu::percpu! {
    static TABLES: Tables = Tables {
        gdt: UnsafeCell::new([
            Descriptor::NULL,
            Descriptor::KERNEL_CODE,
            Descriptor::KERNEL_DATA,
            // Filled in by `load`, as the TSS's address is only known then.
            Descriptor::NULL,
            Descriptor::NULL,
        ]),
        tss: UnsafeCell::new(Tss::new()),
    };
}

/// Loads the current CPU's GDT and TSS.
///
/// # Safety
///
/// The caller ensures that this is called once on each CPU, after its
/// per-CPU region is set up, and that it does not move to another CPU
/// meanwhile.
pub unsafe fn load() {
    let tables = TABLES.get();
    let gdt = tables.gdt.get();
    let [low, high] = Descriptor::tss(tables.tss.get());
    // SAFETY: Nothing else accesses the CPU's GDT before it is loaded,
    // ensured by the caller, and it stays in place in the per-CPU region.
    // The selectors select the descriptors written above.
    unsafe {
        (*gdt)[usize::from(TSS.bits() >> 3)] = low;
        (*gdt)[usize::from(TSS.bits() >> 3) + 1] = high;
        cpu::x86_64::gdt::load(gdt, KERNEL_CODE, KERNEL_DATA);
        cpu::x86_64::gdt::load_tss(TSS);
    }
}
