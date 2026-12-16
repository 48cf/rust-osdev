#[cfg(test)]
mod tests;

use core::{cell::UnsafeCell, mem::MaybeUninit, ops::Range, ptr::NonNull};

use base::{PhysicalAddress, units::Bytes};
use cpu::{Arch, Mmu};
use intrusive::{Links, List};
use sync::IrqSpinlock;

use crate::{
    buddy::{BuddyTree, Node},
    direct_map,
};

/// The largest order of the roots of a region, so that its trees stay small,
/// which is also the largest order of blocks that can be allocated.
pub(crate) const MAX_ROOT_ORDER: u32 = 10;

/// The smallest region that is added, as smaller ones are mostly metadata.
const MIN_REGION_SIZE: u64 = 64 * 1024;

/// A region of RAM that pages are allocated from, stored in its last pages.
struct Region {
    links: Links<Region>,
    /// The page number of the tree's page 0, aligned to the size of a root.
    base: u64,
    /// The page numbers of the pages that are allocated from, excluding the
    /// metadata at the end.
    pages: Range<u64>,
    /// Only accessed while holding the allocator's lock.
    tree: UnsafeCell<BuddyTree<'static>>,
}

// SAFETY: The links are only used for the allocator's list of regions.
unsafe impl intrusive::Node for Region {
    fn links(&self) -> &Links<Self> {
        &self.links
    }
}

/// An allocator of physical pages.
struct PageAllocator {
    inner: IrqSpinlock<Inner>,
}

struct Inner {
    /// The regions, in the order they were added.
    regions: List<Region>,
    /// The number of pages that can be allocated, free or not.
    total: u64,
    /// The number of free pages.
    free: u64,
}

// SAFETY: The regions are only accessed while holding the lock, and are
// never freed.
unsafe impl Send for Inner {}

impl PageAllocator {
    const fn new() -> Self {
        Self {
            inner: IrqSpinlock::new(Inner {
                regions: List::new(),
                total: 0,
                free: 0,
            }),
        }
    }

    /// See [`add_region`].
    ///
    /// # Safety
    ///
    /// See [`add_region`].
    unsafe fn add_region(&self, range: Range<PhysicalAddress>) -> bool {
        let start = range.start.align_up(Arch::PAGE_SIZE);
        let end = range.end.align_down(Arch::PAGE_SIZE);
        if end <= start || end - start < MIN_REGION_SIZE {
            klog::info!(
                "Skipping memory at {}..{}, as it is smaller than {}",
                range.start,
                range.end,
                Bytes(MIN_REGION_SIZE),
            );
            return false;
        }

        let pages = page_number(start)..page_number(end);
        let count = pages.end - pages.start;
        let order = count.ilog2().min(MAX_ROOT_ORDER);
        let root_pages = 1 << order;
        let base = pages.start / root_pages * root_pages;
        let roots = to_usize((pages.end - base).div_ceil(root_pages));

        // The descriptor first, then the nodes, as nodes need no alignment.
        let nodes = BuddyTree::nodes(roots, order);
        let metadata = size_of::<Region>() + nodes * size_of::<Node>();
        let metadata_pages = (metadata as u64).div_ceil(Arch::PAGE_SIZE);
        let usable = pages.start..pages.end - metadata_pages;
        debug_assert!(!usable.is_empty(), "the region is all metadata");

        // SAFETY: The metadata pages are part of the region, which the direct
        // map covers, ensured by the caller.
        let region = unsafe { direct_map::<Region>(page_address(usable.end)) };
        // SAFETY: The nodes follow the descriptor in the metadata pages, which
        // are not used otherwise and stay so, ensured by the caller.
        let nodes = unsafe {
            core::slice::from_raw_parts_mut(region.add(1).cast::<MaybeUninit<Node>>(), nodes)
        };
        let tree = BuddyTree::new(
            nodes,
            order,
            to_usize(usable.start - base)..to_usize(usable.end - base),
        );
        let free = usable.end - usable.start;
        // SAFETY: The metadata pages are writable and aligned to a page, which
        // is enough for the descriptor.
        unsafe {
            region.write(Region {
                links: Links::new(),
                base,
                pages: usable,
                tree: UnsafeCell::new(tree),
            });
        }
        klog::debug!(
            "Added memory at {start}..{end} ({}), with roots of order {order}",
            Bytes(end - start),
        );

        let mut inner = self.inner.lock();
        // SAFETY: The descriptor stays in place and is never freed or mutably
        // borrowed, ensured by the caller.
        unsafe { inner.regions.push_back(NonNull::from(&*region)) };
        inner.total += free;
        inner.free += free;
        true
    }

    /// See [`allocate_pages`].
    fn allocate(&self, order: u32) -> Option<PhysicalAddress> {
        let mut inner = self.inner.lock();
        let page = inner.regions.iter().find_map(|region| {
            // SAFETY: The lock is held.
            let tree = unsafe { &mut *region.tree.get() };
            let page = tree.allocate(order)?;
            Some(region.base + page as u64)
        })?;
        inner.free -= 1 << order;
        Some(page_address(page))
    }

    /// See [`free_pages`].
    ///
    /// # Safety
    ///
    /// See [`free_pages`].
    unsafe fn free(&self, address: PhysicalAddress, order: u32) {
        assert!(
            address.is_aligned(Arch::PAGE_SIZE),
            "the address is not aligned to a page"
        );
        let first = page_number(address);
        let pages = first..first + (1 << order);

        let mut inner = self.inner.lock();
        let region = inner
            .regions
            .iter()
            .find(|region| region.pages.start <= pages.start && pages.end <= region.pages.end)
            .expect("the block is not in a region");
        // SAFETY: The lock is held.
        let tree = unsafe { &mut *region.tree.get() };
        tree.free(to_usize(first - region.base), order);
        inner.free += 1 << order;
    }

    /// See [`page_counts`].
    fn counts(&self) -> PageCounts {
        let inner = self.inner.lock();
        PageCounts {
            total: inner.total,
            free: inner.free,
        }
    }
}

/// How many pages the kernel's allocator has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageCounts {
    /// The number of pages that can be allocated, free or not.
    pub total: u64,
    /// The number of free pages.
    pub free: u64,
}

/// The kernel's allocator of physical pages.
static PAGES: PageAllocator = PageAllocator::new();

/// Reached once the RAM known at boot is added to the page allocator, so
/// that [`allocate_pages`] can succeed.
pub static PAGE_ALLOCATOR_READY: init::Stage = init::Stage::new("mm.page-allocator-ready");

/// Adds the RAM in `range` to allocate pages from and returns whether the
/// region was added. Regions smaller than 64 KiB are skipped, as they
/// would be mostly metadata.
///
/// # Safety
///
/// The caller ensures that `range` is RAM that the direct map covers, which
/// is not used otherwise and stays so, and does not overlap other regions.
pub unsafe fn add_region(range: Range<PhysicalAddress>) -> bool {
    // SAFETY: Ensured by the caller, the allocator is never dropped.
    unsafe { PAGES.add_region(range) }
}

/// Allocates a block of `2^order` pages and returns its address, which is
/// aligned to the block's size.
pub fn allocate_pages(order: u32) -> Option<PhysicalAddress> {
    PAGES.allocate(order)
}

/// Frees the block of `2^order` pages at `address`.
///
/// # Panics
///
/// Panics if the block is not in a region, or was not allocated with this
/// order, e.g. if it is freed twice.
///
/// # Safety
///
/// The caller ensures that the block is not used anymore.
pub unsafe fn free_pages(address: PhysicalAddress, order: u32) {
    // SAFETY: Ensured by the caller.
    unsafe { PAGES.free(address, order) };
}

/// Returns how many pages there are, read at once so that they match.
pub fn page_counts() -> PageCounts {
    PAGES.counts()
}

/// Returns the number of the page that `address` lies in.
fn page_number(address: PhysicalAddress) -> u64 {
    address.get() >> Arch::PAGE_SHIFT
}

/// Returns the address of the page with number `page`.
fn page_address(page: u64) -> PhysicalAddress {
    PhysicalAddress::new(page << Arch::PAGE_SHIFT)
}

/// Converts a number of pages within a region, which fits into a `usize` as
/// the region is mapped.
fn to_usize(pages: u64) -> usize {
    usize::try_from(pages).expect("the region is larger than the address space")
}
