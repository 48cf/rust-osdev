use base::{PhysicalAddress, units::Bytes};
use cpu::{Arch, Mmu};
use limine::memmap::MEMMAP_USABLE;

use crate::requests::MEMMAP;

/// Adds the usable RAM from the memory map to the page allocator.
fn init_page_allocator() {
    let memmap = MEMMAP
        .response()
        .expect("the bootloader did not report the memory map");
    for entry in memmap
        .entries()
        .iter()
        .filter(|entry| entry.type_ == MEMMAP_USABLE)
    {
        let start = PhysicalAddress::new(entry.base);
        // SAFETY: Usable entries hold nothing of value and do not overlap
        // other entries, see the memory map feature, and the direct map
        // covers them, see the base revision. The bootloader's own data,
        // e.g. its page tables and our stack, is in reclaimable entries.
        unsafe { mm::add_region(start..start + entry.length) };
    }

    let counts = mm::page_counts();
    klog::info!(
        "Usable memory: {} ({} pages), {} free",
        Bytes(counts.total * Arch::PAGE_SIZE),
        counts.total,
        Bytes(counts.free * Arch::PAGE_SIZE),
    );
}

init::task! {
    name: "limine.init-page-allocator",
    entails: [&mm::PAGE_ALLOCATOR_READY],
    run: init_page_allocator,
}
