use base::{PhysicalAddress, VirtualAddress};
#[cfg(target_arch = "x86_64")]
use cpu::x86_64::regs::{Cr4, Efer};
use cpu::{Arch, Caching, Mmu, PageFlags};
use limine::memmap::{
    MEMMAP_ACPI_NVS, MEMMAP_ACPI_RECLAIMABLE, MEMMAP_BOOTLOADER_RECLAIMABLE,
    MEMMAP_EXECUTABLE_AND_MODULES, MEMMAP_FRAMEBUFFER, MEMMAP_MAPPED_RESERVED, MEMMAP_USABLE,
};
use mm::PageTable;

use crate::requests::{EXECUTABLE_ADDRESS, MEMMAP};

unsafe extern "C" {
    // The boundaries of the segments of the kernel image, defined by the
    // linker script. Only their addresses are used.
    static __text_start: u8;
    static __text_end: u8;
    static __rodata_start: u8;
    static __rodata_end: u8;
    static __data_start: u8;
    static __data_end: u8;
    static __percpu_start: u8;
    static __percpu_end: u8;
}

/// Builds page tables with the same mappings as the bootloader's, but with
/// the permissions of each segment of the kernel image and a direct map that
/// is not executable, and switches to them.
fn init_kernel_tables() {
    #[cfg(target_arch = "x86_64")]
    {
        // Limine enables the no-execute bit if the CPU supports it, and
        // without it, the bit is reserved and faults.
        assert!(
            Efer::read().contains(Efer::NXE),
            "the CPU does not support no-execute"
        );
    }

    let mut tables =
        PageTable::new(Arch::num_levels()).expect("no page is left for the kernel's page tables");

    // The direct map covers the same entries as the bootloader's, see the
    // base revision.
    let memmap = MEMMAP
        .response()
        .expect("the bootloader did not report the memory map");

    let mut mapped_end = PhysicalAddress::new(0);
    for entry in memmap.entries() {
        let caching = match entry.type_ {
            MEMMAP_USABLE
            | MEMMAP_BOOTLOADER_RECLAIMABLE
            | MEMMAP_EXECUTABLE_AND_MODULES
            | MEMMAP_ACPI_RECLAIMABLE
            | MEMMAP_ACPI_NVS
            | MEMMAP_MAPPED_RESERVED => Caching::Default,
            MEMMAP_FRAMEBUFFER => Caching::WriteCombining,
            _ => continue,
        };
        // Entries are sorted and do not overlap, but neighbours may share a
        // page, which is only mapped once.
        let start = PhysicalAddress::new(entry.base)
            .align_down(Arch::PAGE_SIZE)
            .max(mapped_end);
        let end = PhysicalAddress::new(entry.base + entry.length).align_up(Arch::PAGE_SIZE);
        if start >= end {
            continue;
        }
        // SAFETY: The direct map covers the entry, and the pointer is only
        // used for its address.
        let address = VirtualAddress::new(unsafe { mm::direct_map::<u8>(start) }.addr());
        // SAFETY: The tables are not in use yet.
        unsafe {
            tables.map_range(
                address,
                start,
                (end - start) as usize,
                PageFlags::READABLE | PageFlags::WRITABLE | PageFlags::GLOBAL,
                caching,
            )
        }
        .expect("the direct map cannot be mapped");
        mapped_end = end;
    }

    let executable = EXECUTABLE_ADDRESS
        .response()
        .expect("the bootloader did not report where the kernel is");
    let segments = [
        (
            &raw const __text_start,
            &raw const __text_end,
            PageFlags::READABLE | PageFlags::EXECUTABLE,
        ),
        (
            &raw const __rodata_start,
            &raw const __rodata_end,
            PageFlags::READABLE,
        ),
        (
            &raw const __data_start,
            &raw const __data_end,
            PageFlags::READABLE | PageFlags::WRITABLE,
        ),
        (
            &raw const __percpu_start,
            &raw const __percpu_end,
            PageFlags::READABLE | PageFlags::WRITABLE,
        ),
    ];
    for (start, end, flags) in segments {
        let start = VirtualAddress::new(start.addr());
        let end = VirtualAddress::new(end.addr()).align_up(Arch::PAGE_SIZE as usize);
        // The kernel is loaded physically contiguous.
        let target = PhysicalAddress::new(
            executable.physical_base + (start.get() as u64 - executable.virtual_base),
        );
        // SAFETY: The tables are not in use yet.
        unsafe {
            tables.map_range(
                start,
                target,
                end - start,
                flags | PageFlags::GLOBAL,
                Caching::Default,
            )
        }
        .expect("the kernel image cannot be mapped");
    }

    // SAFETY: The tables map the kernel image and the direct map to the
    // same memory as the bootloader's, which covers everything in use: the
    // stack and the bootloader's responses are in bootloader-reclaimable
    // memory, and the direct map covers it.
    unsafe { activate(tables.root()) };

    // SAFETY: The tables are active, and nothing else has them.
    unsafe { mm::set_kernel_tables(tables) };

    klog::info!("Switched to the kernel's page tables");
}

/// Switches the current CPU from the bootloader's page tables to the ones at
/// `root`, with global pages enabled.
///
/// # Safety
///
/// The caller ensures that the tables map everything that is in use to the
/// same memory as the current ones, e.g. the running code, its stack and all
/// referenced data.
pub unsafe fn activate(root: PhysicalAddress) {
    // SAFETY: Ensured by the caller.
    unsafe { Arch::activate(root) };

    // Global pages stay cached when switching page tables. Enabling them
    // flushes all cached translations, also any global ones of the
    // bootloader's tables, which would keep their permissions.
    //
    // SAFETY: All x86-64 CPUs support global pages.
    #[cfg(target_arch = "x86_64")]
    unsafe {
        Cr4::update(|cr4| cr4.insert(Cr4::PGE))
    };
}

init::task! {
    name: "limine.init-kernel-tables",
    requires: [&mm::PAGE_ALLOCATOR_READY],
    entails: [&mm::KERNEL_TABLES_READY],
    run: init_kernel_tables,
}
