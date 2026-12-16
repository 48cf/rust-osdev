use core::ops::Range;
use std::{
    alloc::{Layout, alloc, dealloc},
    collections::BTreeMap,
    vec::Vec,
};

use base::PhysicalAddress;
use cpu::{Arch, Mmu};

use crate::{
    direct_map,
    pages::{PageAllocator, PageCounts},
};

/// Host memory that tests treat as physical memory, as the direct map is the
/// identity on the host.
///
/// Must outlive the allocators it is added to, so declare it before them.
struct Memory {
    pointer: *mut u8,
    layout: Layout,
}

impl Memory {
    /// Returns `size` bytes aligned to `align`.
    fn new(size: u64, align: u64) -> Self {
        let layout = Layout::from_size_align(size as usize, align as usize).unwrap();
        // SAFETY: The size is not zero.
        let pointer = unsafe { alloc(layout) };
        assert!(!pointer.is_null());
        // The direct map recreates pointers from addresses.
        pointer.expose_provenance();
        Self { pointer, layout }
    }

    /// Returns the range from `start` to `end` bytes into the memory.
    fn range(&self, start: u64, end: u64) -> Range<PhysicalAddress> {
        let base = PhysicalAddress::new(self.pointer.addr() as u64);
        base + start..base + end
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: The memory was allocated with this layout.
        unsafe { dealloc(self.pointer, self.layout) };
    }
}

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;

#[test]
fn small_regions_are_skipped() {
    let memory = Memory::new(MIB, MIB);
    let pages = PageAllocator::new();
    // SAFETY: The memory is not used otherwise and outlives the allocator.
    assert!(!unsafe { pages.add_region(memory.range(0, 60 * KIB)) });
    assert_eq!(pages.counts(), PageCounts { total: 0, free: 0 });
    assert_eq!(pages.allocate(0), None);
}

#[test]
fn pages_come_from_the_region_but_not_its_metadata() {
    let memory = Memory::new(MIB, MIB);
    let region = memory.range(0, MIB);
    let pages = PageAllocator::new();
    // SAFETY: The memory is not used otherwise and outlives the allocator.
    assert!(unsafe { pages.add_region(region.clone()) });

    // 256 pages with roots of order 8 need one page of metadata.
    assert_eq!(pages.counts().total, 255);
    let mut allocated = Vec::new();
    while let Some(page) = pages.allocate(0) {
        assert!(region.start <= page && page + Arch::PAGE_SIZE <= region.end - Arch::PAGE_SIZE);
        allocated.push(page);
    }
    assert_eq!(allocated.len(), 255);
    assert_eq!(pages.counts().free, 0);

    for page in allocated {
        // SAFETY: The page is not used.
        unsafe { pages.free(page, 0) };
    }
    assert_eq!(pages.counts().free, 255);
}

#[test]
fn blocks_are_aligned_in_a_misaligned_region() {
    let memory = Memory::new(2 * MIB, MIB);
    let pages = PageAllocator::new();
    // SAFETY: The memory is not used otherwise and outlives the allocator.
    assert!(unsafe { pages.add_region(memory.range(3 * Arch::PAGE_SIZE, 2 * MIB)) });

    let block = pages.allocate(4).unwrap();
    assert!(block.is_aligned(16 * Arch::PAGE_SIZE));
    assert!(block >= memory.range(3 * Arch::PAGE_SIZE, 2 * MIB).start);
}

#[test]
fn free_pages_are_counted() {
    let memory = Memory::new(MIB, MIB);
    let pages = PageAllocator::new();
    // SAFETY: The memory is not used otherwise and outlives the allocator.
    unsafe { pages.add_region(memory.range(0, MIB)) };

    let block = pages.allocate(3).unwrap();
    assert_eq!(
        pages.counts(),
        PageCounts {
            total: 255,
            free: 255 - 8
        }
    );
    // SAFETY: The block is not used.
    unsafe { pages.free(block, 3) };
    assert_eq!(
        pages.counts(),
        PageCounts {
            total: 255,
            free: 255
        }
    );
}

#[test]
#[should_panic = "not in a region"]
fn freeing_outside_of_the_regions_panics() {
    let memory = Memory::new(MIB, MIB);
    let pages = PageAllocator::new();
    // SAFETY: The memory is not used otherwise and outlives the allocator.
    unsafe { pages.add_region(memory.range(0, MIB / 2)) };
    // SAFETY: Not a block, but the allocator panics before using it.
    unsafe { pages.free(memory.range(MIB / 2, MIB).start, 0) };
}

#[test]
#[should_panic = "not in a region"]
fn freeing_metadata_panics() {
    let memory = Memory::new(MIB, MIB);
    let pages = PageAllocator::new();
    // SAFETY: The memory is not used otherwise and outlives the allocator.
    unsafe { pages.add_region(memory.range(0, MIB)) };
    // SAFETY: Not a block, but the allocator panics before using it.
    unsafe { pages.free(memory.range(MIB - Arch::PAGE_SIZE, MIB).start, 0) };
}

#[test]
fn regions_are_used_one_after_another() {
    let first = Memory::new(MIB, MIB);
    let second = Memory::new(MIB, MIB);
    let pages = PageAllocator::new();
    // SAFETY: The memory is not used otherwise and outlives the allocator.
    unsafe {
        pages.add_region(first.range(0, MIB));
        pages.add_region(second.range(0, MIB / 2));
    }

    assert_eq!(pages.counts().total, 255 + 127);
    let mut count = 0;
    while pages.allocate(0).is_some() {
        count += 1;
    }
    assert_eq!(count, 255 + 127);
}

/// A small xorshift generator, so that the test is reproducible.
struct Random(u64);

impl Random {
    fn next(&mut self, bound: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % bound
    }
}

#[test]
fn random_blocks_do_not_overlap_and_are_all_freed() {
    let steps = if cfg!(miri) { 300 } else { 10_000 };
    let first = Memory::new(2 * MIB, MIB);
    let second = Memory::new(MIB, MIB);
    let pages = PageAllocator::new();
    // SAFETY: The memory is not used otherwise and outlives the allocator.
    unsafe {
        // Misaligned at both ends, and with roots of different orders.
        pages.add_region(first.range(5 * Arch::PAGE_SIZE, 2 * MIB - 3 * Arch::PAGE_SIZE));
        pages.add_region(second.range(Arch::PAGE_SIZE, 700 * KIB));
    }
    let total = pages.counts().total;

    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    // The allocated blocks, by address, with their order.
    let mut blocks = BTreeMap::new();
    for _ in 0..steps {
        if blocks.is_empty() || random.next(3) != 0 {
            let order = random.next(6) as u32;
            let Some(block) = pages.allocate(order) else {
                continue;
            };
            let size = Arch::PAGE_SIZE << order;
            assert!(block.is_aligned(size), "misaligned block");
            if let Some((&before, &order)) = blocks.range(..block).next_back() {
                assert!(
                    before + (Arch::PAGE_SIZE << order) <= block,
                    "overlapping blocks"
                );
            }
            if let Some((&after, _)) = blocks.range(block..).next() {
                assert!(block + size <= after, "overlapping blocks");
            }
            // Writing the block must not corrupt the allocator's metadata.
            // SAFETY: The block is allocated and lies in host memory.
            unsafe {
                direct_map::<u8>(block).write(0xaa);
                direct_map::<u8>(block + (size - 1)).write(0x55);
            }
            blocks.insert(block, order);
        } else {
            let index = random.next(blocks.len() as u64) as usize;
            let (&block, &order) = blocks.iter().nth(index).unwrap();
            blocks.remove(&block);
            // SAFETY: The block is not used anymore.
            unsafe { pages.free(block, order) };
        }
    }

    for (block, order) in blocks {
        // SAFETY: The block is not used anymore.
        unsafe { pages.free(block, order) };
    }
    assert_eq!(pages.counts().free, total);
}
