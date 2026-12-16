use core::alloc::AllocError;
use std::{alloc::Global, vec, vec::Vec};

use base::VirtualAddress;
use cpu::{Arch, Mmu};
use intrusive::Cursor;

use crate::virtual_allocator::{Hole, VirtualAllocator};

const MIB: usize = 1024 * 1024;

/// Checks the invariants of the allocator, with `nodes` allocations plus
/// added ranges, and returns its holes as start and size.
fn check(allocator: &VirtualAllocator<Global>, nodes: usize) -> Vec<(usize, usize)> {
    /// Checks the largest hole of the subtree, and returns it.
    fn largest<B>(cursor: Option<Cursor<'_, Hole, B>>) -> usize {
        let Some(cursor) = cursor else {
            return 0;
        };
        let hole = cursor.get();
        let largest = hole
            .size
            .get()
            .max(largest(cursor.left()))
            .max(largest(cursor.right()));
        assert_eq!(hole.largest.get(), largest, "stale largest hole");
        largest
    }

    let holes: Vec<_> = allocator
        .holes
        .iter()
        .map(|hole| (hole.start.get().get(), hole.size.get()))
        .collect();
    for &(start, size) in &holes {
        assert!(
            size > 0
                && start.is_multiple_of(Arch::PAGE_SIZE as usize)
                && size.is_multiple_of(Arch::PAGE_SIZE as usize)
        );
    }
    for pair in holes.windows(2) {
        let ((start, size), (next, _)) = (pair[0], pair[1]);
        // Holes that touch would have been merged.
        assert!(start + size < next, "holes overlap or touch");
    }
    largest(allocator.holes.root());

    let spares = allocator.spares.iter().count();
    assert_eq!(holes.len() + spares, nodes, "wrong number of nodes");
    holes
}

#[test]
fn an_empty_allocator_fails() {
    let mut allocator = VirtualAllocator::new_in(Global);
    assert_eq!(
        allocator.allocate(Arch::PAGE_SIZE as usize, Arch::PAGE_SIZE as usize),
        Err(AllocError)
    );
    assert_eq!(check(&allocator, 0), []);
}

#[test]
fn allocations_come_from_the_lowest_hole() {
    let mut allocator = VirtualAllocator::new_in(Global);
    allocator
        .add(VirtualAddress::new(0x10_0000)..VirtualAddress::new(0x10_4000))
        .unwrap();
    allocator
        .add(VirtualAddress::new(0x20_0000)..VirtualAddress::new(0x30_0000))
        .unwrap();

    assert_eq!(
        allocator.allocate(Arch::PAGE_SIZE as usize, Arch::PAGE_SIZE as usize),
        Ok(VirtualAddress::new(0x10_0000))
    );
    assert_eq!(
        allocator.allocate(2 * Arch::PAGE_SIZE as usize, Arch::PAGE_SIZE as usize),
        Ok(VirtualAddress::new(0x10_1000))
    );
    // Too large for the rest of the first range.
    assert_eq!(
        allocator.allocate(2 * Arch::PAGE_SIZE as usize, Arch::PAGE_SIZE as usize),
        Ok(VirtualAddress::new(0x20_0000))
    );
    assert_eq!(
        allocator.allocate(Arch::PAGE_SIZE as usize, Arch::PAGE_SIZE as usize),
        Ok(VirtualAddress::new(0x10_3000))
    );
    assert_eq!(
        check(&allocator, 6),
        [(0x20_2000, 0x10_0000 - 2 * Arch::PAGE_SIZE as usize)]
    );
}

#[test]
fn freed_ranges_merge_with_their_neighbours() {
    let mut allocator = VirtualAllocator::new_in(Global);
    allocator
        .add(VirtualAddress::new(0)..VirtualAddress::new(8 * Arch::PAGE_SIZE as usize))
        .unwrap();
    let first = allocator
        .allocate(2 * Arch::PAGE_SIZE as usize, Arch::PAGE_SIZE as usize)
        .unwrap();
    let second = allocator
        .allocate(2 * Arch::PAGE_SIZE as usize, Arch::PAGE_SIZE as usize)
        .unwrap();
    let third = allocator
        .allocate(2 * Arch::PAGE_SIZE as usize, Arch::PAGE_SIZE as usize)
        .unwrap();
    assert_eq!(
        check(&allocator, 4),
        [(6 * Arch::PAGE_SIZE as usize, 2 * Arch::PAGE_SIZE as usize)]
    );

    // SAFETY: The ranges were allocated here with these sizes.
    unsafe {
        allocator.free(second, 2 * Arch::PAGE_SIZE as usize);
        assert_eq!(
            check(&allocator, 3),
            [
                (2 * Arch::PAGE_SIZE as usize, 2 * Arch::PAGE_SIZE as usize),
                (6 * Arch::PAGE_SIZE as usize, 2 * Arch::PAGE_SIZE as usize)
            ]
        );
        allocator.free(first, 2 * Arch::PAGE_SIZE as usize);
        assert_eq!(
            check(&allocator, 2),
            [
                (0, 4 * Arch::PAGE_SIZE as usize),
                (6 * Arch::PAGE_SIZE as usize, 2 * Arch::PAGE_SIZE as usize)
            ]
        );
        allocator.free(third, 2 * Arch::PAGE_SIZE as usize);
    }
    assert_eq!(check(&allocator, 1), [(0, 8 * Arch::PAGE_SIZE as usize)]);
}

#[test]
fn added_ranges_merge_with_their_neighbours() {
    let mut allocator = VirtualAllocator::new_in(Global);
    allocator
        .add(VirtualAddress::new(0)..VirtualAddress::new(Arch::PAGE_SIZE as usize))
        .unwrap();
    allocator
        .add(
            VirtualAddress::new(2 * Arch::PAGE_SIZE as usize)
                ..VirtualAddress::new(3 * Arch::PAGE_SIZE as usize),
        )
        .unwrap();
    allocator
        .add(
            VirtualAddress::new(Arch::PAGE_SIZE as usize)
                ..VirtualAddress::new(2 * Arch::PAGE_SIZE as usize),
        )
        .unwrap();
    assert_eq!(check(&allocator, 3), [(0, 3 * Arch::PAGE_SIZE as usize)]);
    assert_eq!(
        allocator.allocate(3 * Arch::PAGE_SIZE as usize, Arch::PAGE_SIZE as usize),
        Ok(VirtualAddress::new(0))
    );
}

#[test]
fn exact_fits_use_up_the_hole() {
    let mut allocator = VirtualAllocator::new_in(Global);
    allocator
        .add(VirtualAddress::new(0)..VirtualAddress::new(Arch::PAGE_SIZE as usize))
        .unwrap();
    allocator
        .add(
            VirtualAddress::new(4 * Arch::PAGE_SIZE as usize)
                ..VirtualAddress::new(8 * Arch::PAGE_SIZE as usize),
        )
        .unwrap();
    assert_eq!(
        allocator.allocate(4 * Arch::PAGE_SIZE as usize, Arch::PAGE_SIZE as usize),
        Ok(VirtualAddress::new(4 * Arch::PAGE_SIZE as usize))
    );
    assert_eq!(check(&allocator, 3), [(0, Arch::PAGE_SIZE as usize)]);
}

#[test]
fn aligned_allocations_split_the_hole() {
    let mut allocator = VirtualAllocator::new_in(Global);
    allocator
        .add(VirtualAddress::new(MIB)..VirtualAddress::new(8 * MIB))
        .unwrap();

    let start = allocator.allocate(MIB, 2 * MIB).unwrap();
    assert_eq!(start, VirtualAddress::new(2 * MIB));
    assert_eq!(check(&allocator, 2), [(MIB, MIB), (3 * MIB, 5 * MIB)]);

    // SAFETY: The range was allocated here with this size.
    unsafe { allocator.free(start, MIB) };
    assert_eq!(check(&allocator, 1), [(MIB, 7 * MIB)]);
}

#[test]
fn large_alignments_are_conservative() {
    let mut allocator = VirtualAllocator::new_in(Global);
    // Exactly one aligned 2 MiB range, which a hole of 4 MiB minus a page
    // would be needed for.
    allocator
        .add(VirtualAddress::new(2 * MIB)..VirtualAddress::new(4 * MIB))
        .unwrap();
    assert_eq!(allocator.allocate(2 * MIB, 2 * MIB), Err(AllocError));
    assert_eq!(check(&allocator, 1), [(2 * MIB, 2 * MIB)]);
}

#[test]
fn the_highest_addresses_can_be_used() {
    let mut allocator = VirtualAllocator::new_in(Global);
    let start = usize::MAX - 4 * Arch::PAGE_SIZE as usize + 1;
    allocator
        .add(
            VirtualAddress::new(start)
                ..VirtualAddress::new(usize::MAX - Arch::PAGE_SIZE as usize + 1),
        )
        .unwrap();
    assert_eq!(
        allocator.allocate(3 * Arch::PAGE_SIZE as usize, Arch::PAGE_SIZE as usize),
        Ok(VirtualAddress::new(start))
    );
    assert_eq!(
        allocator.allocate(Arch::PAGE_SIZE as usize, Arch::PAGE_SIZE as usize),
        Err(AllocError)
    );
}

#[test]
#[should_panic = "not a multiple of the page size"]
fn sizes_must_be_pages() {
    let mut allocator = VirtualAllocator::new_in(Global);
    let _ = allocator.allocate(Arch::PAGE_SIZE as usize + 1, Arch::PAGE_SIZE as usize);
}

#[test]
#[should_panic = "overlaps a free range"]
fn freeing_a_free_range_panics() {
    let mut allocator = VirtualAllocator::new_in(Global);
    allocator
        .add(VirtualAddress::new(0)..VirtualAddress::new(4 * Arch::PAGE_SIZE as usize))
        .unwrap();
    let _ = allocator
        .allocate(Arch::PAGE_SIZE as usize, Arch::PAGE_SIZE as usize)
        .unwrap();
    // SAFETY: Not upheld, which the debug check catches before anything
    // changes.
    unsafe {
        allocator.free(
            VirtualAddress::new(2 * Arch::PAGE_SIZE as usize),
            Arch::PAGE_SIZE as usize,
        )
    };
}

/// A small xorshift generator, so that the test is reproducible.
struct Random(u64);

impl Random {
    fn next(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound as u64) as usize
    }
}

#[test]
fn random_changes_match_a_model() {
    let steps = if cfg!(miri) { 200 } else { 20_000 };
    let mut random = Random(0x2545_f491_4f6c_dd1d);
    // Two ranges with a gap, in pages from the start of the address space.
    let ranges = [0..512, 600..1024];
    let mut allocator = VirtualAllocator::new_in(Global);
    let mut free = vec![false; 1024];
    for range in &ranges {
        allocator
            .add(
                VirtualAddress::new(range.start * Arch::PAGE_SIZE as usize)
                    ..VirtualAddress::new(range.end * Arch::PAGE_SIZE as usize),
            )
            .unwrap();
        free[range.clone()].fill(true);
    }
    let mut allocations: Vec<(usize, usize)> = Vec::new();

    for _ in 0..steps {
        if allocations.is_empty() || random.next(5) < 3 {
            let pages = 1 + random.next(32);
            let align = 1 << random.next(4);
            match allocator.allocate(
                pages * Arch::PAGE_SIZE as usize,
                align * Arch::PAGE_SIZE as usize,
            ) {
                Ok(start) => {
                    let first = start.get() / Arch::PAGE_SIZE as usize;
                    assert!(first.is_multiple_of(align));
                    assert!(free[first..first + pages].iter().all(|&free| free));
                    if align == 1 {
                        // The lowest fit.
                        let lowest = (0..=1024 - pages)
                            .find(|&first| free[first..first + pages].iter().all(|&free| free));
                        assert_eq!(lowest, Some(first));
                    }
                    free[first..first + pages].fill(false);
                    allocations.push((first, pages));
                }
                Err(AllocError) => {
                    // No free run fits the size plus the alignment.
                    let needed = pages + align - 1;
                    let longest = free
                        .split(|&free| !free)
                        .map(<[bool]>::len)
                        .max()
                        .unwrap_or(0);
                    assert!(longest < needed);
                }
            }
        } else {
            let (first, pages) = allocations.swap_remove(random.next(allocations.len()));
            // SAFETY: The range was allocated here with this size.
            unsafe {
                allocator.free(
                    VirtualAddress::new(first * Arch::PAGE_SIZE as usize),
                    pages * Arch::PAGE_SIZE as usize,
                )
            };
            free[first..first + pages].fill(true);
        }

        if !cfg!(miri) {
            let holes = check(&allocator, allocations.len() + ranges.len());
            let free_pages: usize = holes
                .iter()
                .map(|&(_, size)| size / Arch::PAGE_SIZE as usize)
                .sum();
            assert_eq!(free_pages, free.iter().filter(|&&free| free).count());
        }
    }
    check(&allocator, allocations.len() + ranges.len());
}
