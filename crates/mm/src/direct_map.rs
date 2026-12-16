use core::sync::atomic::{AtomicUsize, Ordering};

use base::PhysicalAddress;
use cpu::{Arch, Mmu};

use crate::pages::MAX_ROOT_ORDER;

/// The alignment of the direct map, that of the largest block of pages, so
/// that blocks of pages are aligned to their size in the direct map too.
const ALIGNMENT: u64 = Arch::PAGE_SIZE << MAX_ROOT_ORDER;

/// The virtual address of physical address 0 in the direct map.
static OFFSET: AtomicUsize = AtomicUsize::new(0);

/// Returns the virtual address of physical address 0 in the direct map.
fn offset() -> usize {
    // Set before other CPUs run, so it needs no ordering.
    OFFSET.load(Ordering::Relaxed)
}

/// Sets where the direct map starts.
///
/// # Panics
///
/// Panics if `offset` is not aligned to the largest block of pages, 4 MiB
/// with 4 KiB pages, as allocations rely on blocks being aligned to their
/// size.
///
/// # Safety
///
/// The caller ensures that `offset` is the virtual address of physical
/// address 0 in a direct map of all RAM, and that this is called before any
/// code uses the direct map and before other CPUs run.
pub unsafe fn set_direct_map(offset: usize) {
    assert!(
        (offset as u64).is_multiple_of(ALIGNMENT),
        "the direct map at {offset:#x} is not aligned to {ALIGNMENT:#x}"
    );
    OFFSET.store(offset, Ordering::Relaxed);
}

/// Returns a pointer to `address` in the direct map.
///
/// # Safety
///
/// The caller ensures that `address` lies in RAM, which the direct map
/// covers. Accesses through the pointer need the usual guarantees on top.
///
/// # Panics
///
/// Panics if the address is beyond the end of the address space.
pub unsafe fn direct_map<T>(address: PhysicalAddress) -> *mut T {
    let address = usize::try_from(address.get())
        .ok()
        .and_then(|address| offset().checked_add(address))
        .expect("the address is beyond the direct map");
    core::ptr::with_exposed_provenance_mut(address)
}

/// Returns the physical address that `pointer` into the direct map points
/// to, e.g. one returned by [`direct_map`].
///
/// # Safety
///
/// The caller ensures that `pointer` points into the direct map, and not
/// e.g. into the kernel image, as the result would be another address that
/// code relying on it might then corrupt.
///
/// # Panics
///
/// Panics if the pointer is below the direct map.
pub unsafe fn physical_address<T>(pointer: *const T) -> PhysicalAddress {
    let address = pointer
        .addr()
        .checked_sub(offset())
        .expect("the pointer is below the direct map");
    PhysicalAddress::new(address as u64)
}
