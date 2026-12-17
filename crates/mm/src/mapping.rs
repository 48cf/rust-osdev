use core::{alloc::AllocError, ops::Range};

use base::{PhysicalAddress, VirtualAddress};
use cpu::{Arch, Caching, Mmu, PageFlags};
use sync::IrqSpinlock;

use crate::{MapError, VirtualAllocator, direct_map, kernel_tables, shootdown};

/// The 16 TiB that [`Mapping`]s are placed in, above the direct map, which
/// starts at the beginning of the higher half and covers less than that.
const RANGE: Range<VirtualAddress> =
    VirtualAddress::new(0xffff_9000_0000_0000)..VirtualAddress::new(0xffff_a000_0000_0000);

static ADDRESSES: IrqSpinlock<VirtualAllocator> = IrqSpinlock::new(VirtualAllocator::new());

fn init() {
    assert!(
        Arch::is_valid(RANGE.start, Arch::num_levels())
            && Arch::is_valid(RANGE.end - 1, Arch::num_levels()),
        "the range for mappings is not in the address space"
    );
    // SAFETY: The pointer is only used for its address.
    let direct_map =
        VirtualAddress::new(unsafe { direct_map::<u8>(PhysicalAddress::new(0)) }.addr());
    assert!(
        direct_map < RANGE.start && kernel_tables().lock().translate(RANGE.start).is_none(),
        "the direct map at {direct_map} conflicts with the range for mappings"
    );
    ADDRESSES
        .lock()
        .add(RANGE)
        .expect("the range for mappings cannot be added");
}

init::task! {
    name: "mm.init-mappings",
    requires: [&crate::KERNEL_TABLES_READY],
    entails: [&crate::MAPPINGS_READY],
    run: init,
}

/// A range of physical memory that is mapped into the kernel's page tables
/// for as long as this exists.
pub struct Mapping {
    start: VirtualAddress,
    size: usize,
}

impl Mapping {
    /// Maps the `size` bytes at `target` with `flags` and `caching`.
    ///
    /// The mapping is always [`PageFlags::GLOBAL`], as the kernel's mappings
    /// are the same in all address spaces.
    ///
    /// # Panics
    ///
    /// Panics if the size is 0, or if the address or the size is not
    /// aligned to the page size.
    ///
    /// # Safety
    ///
    /// The caller ensures that the mapping does not break memory safety,
    /// e.g. by allowing writes to RAM that is used otherwise, or by mapping
    /// memory with a caching that differs from its other mappings, such as
    /// RAM in the direct map.
    pub unsafe fn new(
        target: PhysicalAddress,
        size: usize,
        flags: PageFlags,
        caching: Caching,
    ) -> Result<Self, MapError> {
        assert!(
            size > 0
                && target.is_aligned(Arch::PAGE_SIZE)
                && size.is_multiple_of(Arch::PAGE_SIZE as usize),
            "the range at {target} of {size:#x} bytes is not aligned to pages"
        );
        let start = ADDRESSES
            .lock()
            .allocate(size, Arch::PAGE_SIZE as usize)
            .map_err(|AllocError| MapError::OutOfAddresses)?;
        let mut tables = kernel_tables().lock();
        // SAFETY: The addresses are ours, and the caller ensures the rest.
        let result =
            unsafe { tables.map_range(start, target, size, flags | PageFlags::GLOBAL, caching) };
        if let Err(error) = result {
            // SAFETY: Nothing has used the leaves that were mapped.
            unsafe { tables.unmap_range(start, size) };
            // The addresses are not freed, as CPUs may have cached
            // translations of the leaves, which only a flush on all of them
            // would remove.
            return Err(error);
        }
        Ok(Self { start, size })
    }

    /// Maps the `size` bytes of device memory at `target`, readable,
    /// writable and uncached, see [`Self::new`].
    ///
    /// # Panics
    ///
    /// See [`Self::new`].
    ///
    /// # Safety
    ///
    /// The caller ensures that the range is device memory, e.g. registers,
    /// and not RAM, and that it is not mapped with another caching
    /// elsewhere.
    pub unsafe fn new_mmio(target: PhysicalAddress, size: usize) -> Result<Self, MapError> {
        // SAFETY: Ensured by the caller.
        unsafe {
            Self::new(
                target,
                size,
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Uncached,
            )
        }
    }

    /// Returns a pointer to the start of the range.
    pub fn as_ptr(&self) -> *mut u8 {
        core::ptr::with_exposed_provenance_mut(self.start.get())
    }

    /// Returns the size of the range in bytes.
    pub fn size(&self) -> usize {
        self.size
    }
}

impl Drop for Mapping {
    /// Unmaps the range, and waits until no CPU has cached translations of
    /// it, so that its addresses can be reused.
    ///
    /// Waits for the other CPUs, see [`shootdown`].
    fn drop(&mut self) {
        // SAFETY: Nothing uses the mapping anymore, as it is dropped.
        unsafe { kernel_tables().lock().unmap_range(self.start, self.size) };
        shootdown(self.start, self.size);
        // A failure only leaks the addresses.
        if ADDRESSES
            .lock()
            .add(self.start..self.start + self.size)
            .is_err()
        {
            klog::warn!(
                "Leaking {:#x} bytes of kernel address space at {}",
                self.size,
                self.start
            );
        }
    }
}
