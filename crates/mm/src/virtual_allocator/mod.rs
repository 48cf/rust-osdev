#[cfg(test)]
mod tests;

use core::{
    alloc::{AllocError, Allocator, Layout},
    cell::Cell,
    ops::Range,
    ptr::NonNull,
};

use base::VirtualAddress;
use cpu::{Arch, Mmu};
use intrusive::{Keyed, Links, List, Node, RbTree, TreeLinks, TreeNode};

use crate::heap::{HEAP, Heap};

/// An allocator of virtual address ranges, in pages.
///
/// It only keeps track of the free ranges, the holes, so freeing needs the
/// size of the range. It knows nothing about page tables, and which ranges
/// it hands out comes from [`Self::add`].
///
/// Holes are nodes from `A`. Freeing must not fail, but can need a node for
/// a new hole, so every allocation reserves a node in advance: there are at
/// most as many holes as allocations plus added ranges, and as many nodes.
pub struct VirtualAllocator<A: Allocator = &'static Heap> {
    /// The holes, in order, with the largest hole of every subtree.
    holes: RbTree<Hole>,
    /// Nodes that are reserved for future holes.
    spares: List<Hole>,
    allocator: A,
}

/// SAFETY: The nodes belong to the allocator, and are only used through it.
unsafe impl<A: Allocator + Send> Send for VirtualAllocator<A> {}

/// A free range of virtual addresses.
struct Hole {
    tree_links: TreeLinks<Hole>,
    spare_links: Links<Hole>,
    start: Cell<VirtualAddress>,
    size: Cell<usize>,
    /// The size of the largest hole in the subtree of this hole.
    largest: Cell<usize>,
}

/// SAFETY: The tree links are only returned for the default tag.
unsafe impl TreeNode for Hole {
    fn links(&self) -> &TreeLinks<Self> {
        &self.tree_links
    }

    fn update(&self, left: Option<&Self>, right: Option<&Self>) {
        self.largest.set(
            self.size
                .get()
                .max(left.map_or(0, |node| node.largest.get()))
                .max(right.map_or(0, |node| node.largest.get())),
        );
    }
}

impl Keyed for Hole {
    type Key = VirtualAddress;

    fn key(&self) -> VirtualAddress {
        self.start.get()
    }
}

/// SAFETY: The spare links are only returned for the default tag.
unsafe impl Node for Hole {
    fn links(&self) -> &Links<Self> {
        &self.spare_links
    }
}

impl VirtualAllocator {
    /// Returns an allocator without any ranges, with nodes from the heap.
    pub const fn new() -> Self {
        Self::new_in(&HEAP)
    }
}

impl Default for VirtualAllocator {
    fn default() -> Self {
        Self::new()
    }
}

impl<A: Allocator> VirtualAllocator<A> {
    /// Returns an allocator without any ranges, with nodes from `allocator`.
    pub const fn new_in(allocator: A) -> Self {
        Self {
            holes: RbTree::new(),
            spares: List::new(),
            allocator,
        }
    }

    /// Adds `range` to allocate from, merging it with free neighbours.
    ///
    /// # Panics
    ///
    /// Panics if the range is empty or not aligned to pages, and in debug
    /// builds if it overlaps a free range.
    pub fn add(&mut self, range: Range<VirtualAddress>) -> Result<(), AllocError> {
        let size = range.end - range.start;
        assert!(size > 0, "the range is empty");
        assert!(
            range.start.is_aligned(Arch::PAGE_SIZE as usize)
                && size.is_multiple_of(Arch::PAGE_SIZE as usize),
            "the range is not aligned to pages"
        );
        self.reserve()?;
        self.release(range.start, size);
        Ok(())
    }

    /// Allocates `size` bytes aligned to `align`, both multiples of the page
    /// size, from the lowest range that fits.
    ///
    /// Alignments above a page only find holes that fit the size plus the
    /// alignment, so they may fail although an aligned range is free.
    ///
    /// # Panics
    ///
    /// Panics if the size is 0 or not a multiple of the page size, or if the
    /// alignment is not a power of two of at least a page.
    pub fn allocate(&mut self, size: usize, align: usize) -> Result<VirtualAddress, AllocError> {
        assert!(
            size > 0 && size.is_multiple_of(Arch::PAGE_SIZE as usize),
            "the size is not a multiple of the page size"
        );
        assert!(
            align.is_power_of_two() && align >= Arch::PAGE_SIZE as usize,
            "the alignment is not a power of two of at least a page"
        );
        // Any hole of this size fits, however its start is aligned.
        let needed = size
            .checked_add(align - Arch::PAGE_SIZE as usize)
            .ok_or(AllocError)?;

        self.reserve()?;
        let Some(hole) = self.find(needed) else {
            self.unreserve();
            return Err(AllocError);
        };

        // SAFETY: The hole is linked into the tree, so it's alive.
        let hole_ref = unsafe { hole.as_ref() };
        let start = hole_ref.start.get().align_up(align);
        let end = start + size;
        let before = start - hole_ref.start.get();
        let after = hole_ref.start.get() + hole_ref.size.get() - end;

        // Holes are removed while they change, as their order or their
        // largest hole could change.
        // SAFETY: The holes are linked into the tree, and nodes are only
        // deallocated by `unreserve` and `drop`, once they are unlinked.
        unsafe {
            self.holes.remove(hole_ref);
            match (before > 0, after > 0) {
                (true, true) => {
                    hole_ref.size.set(before);
                    self.holes.insert(hole);
                    self.insert_spare(end, after);
                }
                (true, false) => {
                    hole_ref.size.set(before);
                    self.holes.insert(hole);
                }
                (false, true) => {
                    hole_ref.start.set(end);
                    hole_ref.size.set(after);
                    self.holes.insert(hole);
                }
                (false, false) => self.spares.push_back(hole),
            }
        }
        Ok(start)
    }

    /// Frees the `size` bytes at `start`, merging them with free neighbours.
    ///
    /// # Panics
    ///
    /// Panics in debug builds if the range overlaps a free range.
    ///
    /// # Safety
    ///
    /// The caller ensures that the range was allocated from this allocator
    /// with this size, and is not freed again.
    pub unsafe fn free(&mut self, start: VirtualAddress, size: usize) {
        self.release(start, size);
        self.unreserve();
    }

    /// Adds the free range at `start` as a hole, merging it with the holes
    /// next to it, with a spare node if it needs a new one.
    fn release(&mut self, start: VirtualAddress, size: usize) {
        let end = start + size;
        let after = self.holes.lower_bound(&start);
        let before = after.map_or_else(|| self.holes.last(), |after| after.prev());
        // SAFETY: The holes are linked into the tree, and so alive.
        let before = before.map(|cursor| (cursor.as_ptr(), unsafe { cursor.as_ptr().as_ref() }));
        // SAFETY: See above.
        let after = after.map(|cursor| (cursor.as_ptr(), unsafe { cursor.as_ptr().as_ref() }));
        debug_assert!(
            before.is_none_or(|(_, hole)| hole.start.get() + hole.size.get() <= start)
                && after.is_none_or(|(_, hole)| end <= hole.start.get()),
            "the range overlaps a free range"
        );

        let before = before.filter(|(_, hole)| hole.start.get() + hole.size.get() == start);
        let after = after.filter(|(_, hole)| hole.start.get() == end);
        // Holes are removed while they change, as their order or their
        // largest hole could change.
        // SAFETY: The holes are linked into the tree, and nodes are only
        // deallocated by `unreserve` and `drop`, once they are unlinked.
        unsafe {
            match (before, after) {
                (Some((before, before_ref)), Some((after, after_ref))) => {
                    self.holes.remove(after_ref);
                    self.spares.push_back(after);
                    self.holes.remove(before_ref);
                    before_ref
                        .size
                        .set(after_ref.start.get() + after_ref.size.get() - before_ref.start.get());
                    self.holes.insert(before);
                }
                (Some((before, before_ref)), None) => {
                    self.holes.remove(before_ref);
                    before_ref.size.set(end - before_ref.start.get());
                    self.holes.insert(before);
                }
                (None, Some((after, after_ref))) => {
                    self.holes.remove(after_ref);
                    after_ref
                        .size
                        .set(after_ref.start.get() + after_ref.size.get() - start);
                    after_ref.start.set(start);
                    self.holes.insert(after);
                }
                (None, None) => self.insert_spare(start, size),
            }
        }
    }

    /// Returns the lowest hole of at least `size` bytes.
    fn find(&self, size: usize) -> Option<NonNull<Hole>> {
        let mut cursor = self.holes.root()?;
        if cursor.get().largest.get() < size {
            return None;
        }
        // The subtree of the cursor has a hole that fits.
        loop {
            if let Some(left) = cursor.left()
                && left.get().largest.get() >= size
            {
                cursor = left;
            } else if cursor.get().size.get() >= size {
                return Some(cursor.as_ptr());
            } else {
                cursor = cursor.right()?;
            }
        }
    }

    /// Turns a spare node into a hole at `start` with `size` bytes.
    fn insert_spare(&mut self, start: VirtualAddress, size: usize) {
        let hole = self
            .spares
            .pop_front()
            .expect("there are fewer nodes than holes");
        // SAFETY: Spare nodes are only deallocated by `unreserve` and `drop`,
        // once they are unlinked.
        let hole_ref = unsafe { hole.as_ref() };
        hole_ref.start.set(start);
        hole_ref.size.set(size);
        // SAFETY: See above.
        unsafe { self.holes.insert(hole) };
    }

    /// Reserves a node for a hole.
    fn reserve(&mut self) -> Result<(), AllocError> {
        let node = self.allocator.allocate(Layout::new::<Hole>())?.cast();
        // SAFETY: The block fits a hole and is ours.
        unsafe {
            node.write(Hole {
                tree_links: TreeLinks::new(),
                spare_links: Links::new(),
                start: Cell::new(VirtualAddress::new(0)),
                size: Cell::new(0),
                largest: Cell::new(0),
            });
        }
        // SAFETY: Nodes are only deallocated by `unreserve` and `drop`, once
        // they are unlinked.
        unsafe { self.spares.push_back(node) };
        Ok(())
    }

    /// Frees a spare node.
    fn unreserve(&mut self) {
        let node = self.spares.pop_front().expect("no node is reserved");
        // SAFETY: The node is a spare, which is unlinked and was allocated by
        // `reserve`.
        unsafe {
            node.drop_in_place();
            self.allocator
                .deallocate(node.cast(), Layout::new::<Hole>());
        }
    }
}

impl<A: Allocator> Drop for VirtualAllocator<A> {
    fn drop(&mut self) {
        while let Some(hole) = self.holes.first().map(|cursor| cursor.as_ptr()) {
            // SAFETY: The hole is linked into the tree, and is deallocated
            // right after it is removed.
            unsafe {
                self.holes.remove(hole.as_ref());
                hole.drop_in_place();
                self.allocator
                    .deallocate(hole.cast(), Layout::new::<Hole>());
            }
        }
        while let Some(node) = self.spares.pop_front() {
            // SAFETY: The node was unlinked, and was allocated by `reserve`.
            unsafe {
                node.drop_in_place();
                self.allocator
                    .deallocate(node.cast(), Layout::new::<Hole>());
            }
        }
    }
}
