#[cfg(test)]
mod tests;

use core::sync::atomic::{AtomicU64, Ordering};

use base::{PhysicalAddress, VirtualAddress};
use cpu::{Arch, Caching, Mmu, PageFlags, PageTableEntry};
use sync::{IrqSpinlock, Once};

use crate::{allocate_pages, direct_map};

/// The kernel's page tables, see [`set_kernel_tables`].
static KERNEL_TABLES: Once<IrqSpinlock<PageTable>> = Once::new();

/// Makes `tables` the kernel's page tables, which [`kernel_tables`] returns.
///
/// # Panics
///
/// Panics if the kernel's page tables are already set.
///
/// # Safety
///
/// The caller ensures that `tables` are the active page tables, and that
/// they are only changed through [`kernel_tables`] from now on.
pub unsafe fn set_kernel_tables(tables: PageTable) {
    KERNEL_TABLES.set(IrqSpinlock::new(tables));
}

/// Returns the kernel's page tables.
///
/// # Panics
///
/// Panics if they are not set yet, see [`crate::KERNEL_TABLES_READY`].
pub fn kernel_tables() -> &'static IrqSpinlock<PageTable> {
    KERNEL_TABLES.get()
}

/// Radix page tables, for any [`Mmu`], with a number of levels that is
/// chosen at runtime.
///
/// It only knows one root, so architectures with a root per half of the
/// address space use one of these per half. Intermediate tables are
/// allocated from the page allocator as needed, and never freed.
pub struct PageTable {
    root: PhysicalAddress,
    levels: u32,
}

/// Why [`PageTable::map`] failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapError {
    /// The page tables cannot translate the virtual address.
    InvalidAddress,
    /// The CPU does not support leaves at the given level.
    UnsupportedLevel,
    /// An address is not aligned to the size of the leaf.
    UnalignedAddress,
    /// The address is already mapped.
    AlreadyMapped,
    /// A leaf above the level already maps the address.
    BlockedByLeaf,
    /// No page was left for an intermediate table.
    OutOfMemory,
    /// No virtual addresses were left for a [`crate::Mapping`].
    OutOfAddresses,
}

impl PageTable {
    /// Returns empty page tables with `levels` levels, or [`None`] if no page
    /// can be allocated for the root.
    pub fn new(levels: u32) -> Option<Self> {
        Some(Self {
            root: allocate_table()?,
            levels,
        })
    }

    /// Returns the page tables at `root`, with `levels` levels.
    ///
    /// # Safety
    ///
    /// The caller ensures that `root` and all tables below it are valid page
    /// tables with `levels` levels in RAM, and that nothing else changes them
    /// while this exists.
    pub unsafe fn from_root(root: PhysicalAddress, levels: u32) -> Self {
        Self { root, levels }
    }

    /// Returns the address of the root table.
    pub fn root(&self) -> PhysicalAddress {
        self.root
    }

    /// Returns the number of levels.
    pub fn levels(&self) -> u32 {
        self.levels
    }

    /// Returns the physical address that `address` maps to, and the flags and
    /// caching of its mapping, or [`None`] if it is not mapped.
    pub fn translate(
        &self,
        address: VirtualAddress,
    ) -> Option<(PhysicalAddress, PageFlags, Caching)> {
        if !Arch::is_valid(address, self.levels) {
            return None;
        }
        let mut table = self.root;
        for level in (0..self.levels).rev() {
            let raw = entry(table, address, level).load(Ordering::Relaxed);
            match Arch::decode(raw, level) {
                PageTableEntry::Empty => return None,
                PageTableEntry::Table(next) => table = next,
                PageTableEntry::Leaf(target, flags, caching) => {
                    let offset = address.get() & (leaf_size(level) - 1);
                    return Some((target + offset as u64, flags, caching));
                }
            }
        }
        unreachable!("the lowest level has a table entry");
    }

    /// Maps the leaf at `address` on `level` to `target`, allocating the
    /// tables above it as needed. Both addresses must be aligned to the size
    /// of the leaf.
    ///
    /// # Safety
    ///
    /// The caller ensures that the mapping does not break memory safety if
    /// the tables are in use, e.g. by mapping memory that is used otherwise.
    pub unsafe fn map(
        &mut self,
        address: VirtualAddress,
        target: PhysicalAddress,
        level: u32,
        flags: PageFlags,
        caching: Caching,
    ) -> Result<(), MapError> {
        if !Arch::is_valid(address, self.levels) {
            return Err(MapError::InvalidAddress);
        }
        if level >= self.levels || !Arch::leaf_allowed(level) {
            return Err(MapError::UnsupportedLevel);
        }
        let size = leaf_size(level);
        if !address.is_aligned(size) || !target.is_aligned(size as u64) {
            return Err(MapError::UnalignedAddress);
        }

        let mut table = self.root;
        for above in (level + 1..self.levels).rev() {
            let entry = entry(table, address, above);
            table = match Arch::decode(entry.load(Ordering::Relaxed), above) {
                PageTableEntry::Empty => {
                    let next = allocate_table().ok_or(MapError::OutOfMemory)?;
                    // Release, so that the zeroed table is visible before it
                    // is linked.
                    entry.store(Arch::encode_table(next), Ordering::Release);
                    next
                }
                PageTableEntry::Table(next) => next,
                PageTableEntry::Leaf(..) => return Err(MapError::BlockedByLeaf),
            };
        }

        let entry = entry(table, address, level);
        if Arch::decode(entry.load(Ordering::Relaxed), level) != PageTableEntry::Empty {
            return Err(MapError::AlreadyMapped);
        }
        entry.store(
            Arch::encode_leaf(level, target, flags, caching),
            Ordering::Relaxed,
        );
        Ok(())
    }

    /// Maps `size` bytes at `address` to `target` with the largest leaves
    /// that fit, allocating tables as needed. Both addresses and the size
    /// must be aligned to pages.
    ///
    /// If mapping a leaf fails, the leaves before it stay mapped.
    ///
    /// # Safety
    ///
    /// See [`Self::map`].
    pub unsafe fn map_range(
        &mut self,
        address: VirtualAddress,
        target: PhysicalAddress,
        size: usize,
        flags: PageFlags,
        caching: Caching,
    ) -> Result<(), MapError> {
        if !address.is_aligned(Arch::PAGE_SIZE as usize)
            || !target.is_aligned(Arch::PAGE_SIZE)
            || !size.is_multiple_of(Arch::PAGE_SIZE as usize)
        {
            return Err(MapError::UnalignedAddress);
        }

        let mut offset = 0;
        while offset < size {
            let (address, target) = (address + offset, target + offset as u64);
            let level = (0..self.levels)
                .rev()
                .find(|&level| {
                    let leaf = leaf_size(level);
                    Arch::leaf_allowed(level)
                        && address.is_aligned(leaf)
                        && target.is_aligned(leaf as u64)
                        && size - offset >= leaf
                })
                .expect("a page always fits");
            // SAFETY: Ensured by the caller.
            unsafe { self.map(address, target, level, flags, caching)? };
            offset += leaf_size(level);
        }
        Ok(())
    }

    /// Unmaps the leaf at `address`, and returns what it mapped to and its
    /// level, or [`None`] if nothing is mapped there.
    ///
    /// # Panics
    ///
    /// Panics if `address` is inside a larger leaf, but not at its start.
    ///
    /// # Safety
    ///
    /// The caller ensures that the mapping is no longer used if the tables
    /// are in use.
    pub unsafe fn unmap(&mut self, address: VirtualAddress) -> Option<(PhysicalAddress, u32)> {
        if !Arch::is_valid(address, self.levels) {
            return None;
        }
        let mut table = self.root;
        for level in (0..self.levels).rev() {
            let entry = entry(table, address, level);
            match Arch::decode(entry.load(Ordering::Relaxed), level) {
                PageTableEntry::Empty => return None,
                PageTableEntry::Table(next) => table = next,
                PageTableEntry::Leaf(target, ..) => {
                    assert!(
                        address.is_aligned(leaf_size(level)),
                        "the address is inside a larger leaf"
                    );
                    entry.store(0, Ordering::Relaxed);
                    return Some((target, level));
                }
            }
        }
        unreachable!("the lowest level has a table entry");
    }

    /// Unmaps all leaves in the `size` bytes at `address`, e.g. a range that
    /// [`Self::map_range`] mapped.
    ///
    /// # Panics
    ///
    /// Panics if the address or the size is not aligned to pages, or if a
    /// leaf crosses either end of the range.
    ///
    /// # Safety
    ///
    /// See [`Self::unmap`].
    pub unsafe fn unmap_range(&mut self, address: VirtualAddress, size: usize) {
        assert!(
            address.is_aligned(Arch::PAGE_SIZE as usize)
                && size.is_multiple_of(Arch::PAGE_SIZE as usize),
            "the range is not aligned to pages"
        );
        let mut offset = 0;
        while offset < size {
            // SAFETY: Ensured by the caller.
            offset += match unsafe { self.unmap(address + offset) } {
                Some((_, level)) => leaf_size(level),
                None => Arch::PAGE_SIZE as usize,
            };
        }
        assert!(offset == size, "a leaf crosses the end of the range");
    }
}

/// Returns the number of bytes a leaf at `level` maps.
fn leaf_size(level: u32) -> usize {
    1 << (Arch::PAGE_SHIFT + level * Arch::LEVEL_SHIFT)
}

/// Returns the entry for `address` in the table at `table` on `level`.
fn entry<'a>(table: PhysicalAddress, address: VirtualAddress, level: u32) -> &'a AtomicU64 {
    let shift = Arch::PAGE_SHIFT + level * Arch::LEVEL_SHIFT;
    let index = (address.get() >> shift) & ((1 << Arch::LEVEL_SHIFT) - 1);
    // SAFETY: Tables are pages of RAM, which the direct map covers, and are
    // only accessed atomically, as the CPU may update entries at any time.
    unsafe { &*direct_map::<AtomicU64>(table).add(index) }
}

/// Returns a new table with all entries empty.
fn allocate_table() -> Option<PhysicalAddress> {
    let table = allocate_pages(0)?;
    // SAFETY: The page is RAM, which is now the table's, and an entry of 0
    // is empty.
    unsafe { direct_map::<u8>(table).write_bytes(0, Arch::PAGE_SIZE as usize) };
    Some(table)
}
