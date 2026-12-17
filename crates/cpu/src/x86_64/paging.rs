use core::{
    arch::asm,
    sync::atomic::{AtomicU8, Ordering},
};

use base::{PhysicalAddress, VirtualAddress};

use crate::{
    Mmu,
    paging::{Caching, PageFlags, PageTableEntry},
    x86_64::{
        Arch,
        regs::{Cr3, Cr4},
    },
};

/// The bits of the physical address.
const ADDRESS: u64 = 0x000f_ffff_ffff_f000;

const PRESENT: u32 = 0;
const WRITABLE: u32 = 1;
const USER: u32 = 2;
/// The low bit of the PAT index.
const PWT: u32 = 3;
/// The middle bit of the PAT index.
const PCD: u32 = 4;
/// Marks a leaf above the lowest level, where the high bit of the PAT index
/// moves to [`PAT_HUGE`].
const HUGE: u32 = 7;
/// The high bit of the PAT index at the lowest level.
const PAT: u32 = 7;
/// The high bit of the PAT index in leaves above the lowest level.
const PAT_HUGE: u32 = 12;
const GLOBAL: u32 = 8;
const NO_EXECUTE: u32 = 63;

// The PAT entries that Limine sets up.
const PAT_WRITE_BACK: u64 = 0;
const PAT_UNCACHED: u64 = 3;
const PAT_WRITE_COMBINING: u64 = 5;

/// Whether 1 GiB pages are supported, in EDX of CPUID leaf 0x8000_0001.
const CPUID_1GB_PAGES: u32 = 1 << 26;

impl Mmu for Arch {
    const PAGE_SHIFT: u32 = 12;
    const LEVEL_SHIFT: u32 = 9;

    fn num_levels() -> u32 {
        if Cr4::read().contains(Cr4::LA57) {
            5
        } else {
            4
        }
    }

    fn leaf_allowed(level: u32) -> bool {
        level < 2 || level == 2 && has_1gb_pages()
    }

    /// Addresses are canonical, i.e. their bits above those that the page
    /// tables translate are copies of the highest translated bit.
    fn is_valid(address: VirtualAddress, levels: u32) -> bool {
        let unused = u64::BITS - (Self::PAGE_SHIFT + levels * Self::LEVEL_SHIFT);
        let address = address.get() as i64;
        (address << unused) >> unused == address
    }

    fn decode(entry: u64, level: u32) -> PageTableEntry {
        if !entry.bit(PRESENT) {
            return PageTableEntry::Empty;
        }
        if level > 0 && !entry.bit(HUGE) {
            return PageTableEntry::Table(PhysicalAddress::new(entry & ADDRESS));
        }

        let (pat, address) = if level == 0 {
            (entry.bit(PAT), entry & ADDRESS)
        } else {
            (entry.bit(PAT_HUGE), entry & ADDRESS & !(1 << PAT_HUGE))
        };
        let pat_index =
            u64::from(pat) << 2 | u64::from(entry.bit(PCD)) << 1 | u64::from(entry.bit(PWT));

        let mut flags = PageFlags::READABLE;
        flags.set(PageFlags::WRITABLE, entry.bit(WRITABLE));
        flags.set(PageFlags::EXECUTABLE, !entry.bit(NO_EXECUTE));
        flags.set(PageFlags::USER, entry.bit(USER));
        flags.set(PageFlags::GLOBAL, entry.bit(GLOBAL));
        let caching = match pat_index {
            PAT_UNCACHED => Caching::Uncached,
            PAT_WRITE_COMBINING => Caching::WriteCombining,
            _ => Caching::Default,
        };
        PageTableEntry::Leaf(PhysicalAddress::new(address), flags, caching)
    }

    fn encode_table(table: PhysicalAddress) -> u64 {
        debug_assert!(table.get() & !ADDRESS == 0, "the table is not a page");
        // The leaves decide what is allowed.
        table
            .get()
            .set_bit(PRESENT, true)
            .set_bit(WRITABLE, true)
            .set_bit(USER, true)
    }

    fn encode_leaf(
        level: u32,
        address: PhysicalAddress,
        flags: PageFlags,
        caching: Caching,
    ) -> u64 {
        debug_assert!(
            address.get() & !ADDRESS == 0
                && address.is_aligned(1 << (Self::PAGE_SHIFT + level * Self::LEVEL_SHIFT)),
            "the address is not aligned to the leaf"
        );
        let index = match caching {
            Caching::Default => PAT_WRITE_BACK,
            Caching::WriteCombining => PAT_WRITE_COMBINING,
            Caching::Uncached => PAT_UNCACHED,
        };
        address
            .get()
            .set_bit(PRESENT, true)
            .set_bit(WRITABLE, flags.contains(PageFlags::WRITABLE))
            .set_bit(NO_EXECUTE, !flags.contains(PageFlags::EXECUTABLE))
            .set_bit(USER, flags.contains(PageFlags::USER))
            .set_bit(GLOBAL, flags.contains(PageFlags::GLOBAL))
            .set_bit(PWT, index & 1 != 0)
            .set_bit(PCD, index & 2 != 0)
            .set_bit(HUGE, level > 0)
            .set_bit(if level == 0 { PAT } else { PAT_HUGE }, index & 4 != 0)
    }

    unsafe fn activate(root: PhysicalAddress) {
        // SAFETY: Ensured by the caller.
        unsafe { Cr3::new(root).write() };
    }

    fn flush(address: VirtualAddress) {
        // Not marked `nomem`, so that the compiler does not move the writes
        // to the page tables after it.
        //
        // SAFETY: Removing a cached translation cannot violate memory
        // safety, the next access only walks the page tables again.
        unsafe { asm!("invlpg [{}]", in(reg) address.get(), options(nostack, preserves_flags)) };
    }

    fn flush_all() {
        let cr4 = Cr4::read();
        if cr4.contains(Cr4::PGE) {
            // Changing whether global pages are enabled flushes all cached
            // translations, including global ones.
            //
            // SAFETY: CR4 is written back as it was, with global pages off
            // in between, which only stops caching translations as global.
            unsafe {
                (cr4 - Cr4::PGE).write();
                cr4.write();
            }
        } else {
            // Without global pages, writing CR3 flushes all cached
            // translations.
            //
            // SAFETY: CR3 is written back as it was.
            unsafe { Cr3::read().write() };
        }
    }
}

/// Returns whether the CPU supports 1 GiB pages, which CPUID is only asked
/// once for, as it is slow, especially in a VM.
fn has_1gb_pages() -> bool {
    const UNKNOWN: u8 = 0;
    const NO: u8 = 1;
    const YES: u8 = 2;

    // Racing callers store the same answer, so it needs no ordering.
    static CACHE: AtomicU8 = AtomicU8::new(UNKNOWN);

    match CACHE.load(Ordering::Relaxed) {
        NO => false,
        YES => true,
        _ => {
            let supported = core::arch::x86_64::__cpuid(0x8000_0001).edx & CPUID_1GB_PAGES != 0;
            CACHE.store(if supported { YES } else { NO }, Ordering::Relaxed);
            supported
        }
    }
}
