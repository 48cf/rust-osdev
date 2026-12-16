use base::PhysicalAddress;

bitflags::bitflags! {
    /// What a mapping allows, independent of the architecture.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct PageFlags: u8 {
        const READABLE = 1 << 0;
        const WRITABLE = 1 << 1;
        const EXECUTABLE = 1 << 2;
        /// User mode can access the mapping.
        const USER = 1 << 3;
        /// The mapping is the same in all address spaces, so that it can stay
        /// cached when switching between them.
        const GLOBAL = 1 << 4;
    }
}

/// How accesses through a mapping are cached.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Caching {
    /// Normal memory, as the platform sets it up for the address, which is
    /// write-back for RAM.
    ///
    /// Meant for RAM: some architectures, e.g. AArch64, have no platform
    /// setup, so devices need [`Self::Uncached`] to be portable.
    #[default]
    Default,
    /// Writes may be buffered and combined, e.g. for framebuffers.
    WriteCombining,
    /// Every access goes to the device, in order, e.g. for MMIO.
    Uncached,
}

/// A page table entry, decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageTableEntry {
    Empty,
    /// The entry points to the next page table down.
    Table(PhysicalAddress),
    /// The entry maps a page, or a larger block above the lowest level.
    Leaf(PhysicalAddress, PageFlags, Caching),
}
