use core::{alloc::Layout, ptr::NonNull};
use std::{
    alloc::{alloc, dealloc},
    collections::BTreeSet,
    vec::Vec,
};

use cpu::{Arch, Mmu};

use crate::heap::{Block, Class};

#[test]
fn small_layouts_get_slots() {
    assert_eq!(
        Block::new_for(Layout::from_size_align(0, 1).unwrap()),
        Block::Slot(0)
    );
    assert_eq!(
        Block::new_for(Layout::from_size_align(1, 1).unwrap()),
        Block::Slot(0)
    );
    assert_eq!(
        Block::new_for(Layout::from_size_align(16, 8).unwrap()),
        Block::Slot(0)
    );
    assert_eq!(
        Block::new_for(Layout::from_size_align(17, 1).unwrap()),
        Block::Slot(1)
    );
    assert_eq!(
        Block::new_for(Layout::from_size_align(48, 16).unwrap()),
        Block::Slot(2)
    );
    assert_eq!(
        Block::new_for(Layout::from_size_align(2048, 8).unwrap()),
        Block::Slot(7)
    );
    assert_eq!(Block::Slot(0).size(), 16);
    assert_eq!(Block::Slot(7).size(), 2048);
}

#[test]
fn alignments_pick_larger_slots() {
    // A slot of 64 bytes is aligned to 64 bytes.
    assert_eq!(
        Block::new_for(Layout::from_size_align(8, 64).unwrap()),
        Block::Slot(2)
    );
    assert_eq!(
        Block::new_for(Layout::from_size_align(8, 2048).unwrap()),
        Block::Slot(7)
    );
}

#[test]
fn large_layouts_get_pages() {
    let page = Arch::PAGE_SIZE as usize;
    assert_eq!(
        Block::new_for(Layout::from_size_align(2049, 1).unwrap()),
        Block::Pages(0)
    );
    assert_eq!(
        Block::new_for(Layout::from_size_align(page, 8).unwrap()),
        Block::Pages(0)
    );
    assert_eq!(
        Block::new_for(Layout::from_size_align(page + 1, 8).unwrap()),
        Block::Pages(1)
    );
    assert_eq!(
        Block::new_for(Layout::from_size_align(3 * page, 8).unwrap()),
        Block::Pages(2)
    );
    assert_eq!(
        Block::new_for(Layout::from_size_align(8, page).unwrap()),
        Block::Pages(0)
    );
    assert_eq!(Block::Pages(2).size(), 4 * page);
}

#[test]
fn alignments_beyond_a_page_pick_larger_blocks() {
    let page = Arch::PAGE_SIZE as usize;
    assert_eq!(
        Block::new_for(Layout::from_size_align(8, 2 * page).unwrap()),
        Block::Pages(1)
    );
    assert_eq!(
        Block::new_for(Layout::from_size_align(3 * page, 16 * page).unwrap()),
        Block::Pages(4)
    );
}

#[test]
fn every_layout_fits_its_block() {
    // Under Miri, which is slow, only some sizes.
    let step = if cfg!(miri) { 61 } else { 1 };
    for size in (0..3 * Arch::PAGE_SIZE as usize).step_by(step) {
        for align in [1, 2, 8, 64, 4096, 1 << 16] {
            let block = Block::new_for(Layout::from_size_align(size, align).unwrap());
            assert!(size <= block.size());
            assert!(align <= block.size());
        }
    }
}

/// Pages of host memory for classes, freed when dropped.
///
/// Must outlive the classes that use them, so declare it before them.
struct Pages(Vec<NonNull<u8>>);

impl Pages {
    /// Gives `class` a new page, cut into slots of `size` bytes.
    fn add(&mut self, class: &mut Class, size: usize) {
        let layout =
            Layout::from_size_align(Arch::PAGE_SIZE as usize, Arch::PAGE_SIZE as usize).unwrap();
        // SAFETY: The size is not zero.
        let page = NonNull::new(unsafe { alloc(layout) }).unwrap();
        self.0.push(page);
        // SAFETY: The page is aligned, outlives the class, and the size is
        // valid.
        unsafe { class.add_page(page, size) };
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        let layout =
            Layout::from_size_align(Arch::PAGE_SIZE as usize, Arch::PAGE_SIZE as usize).unwrap();
        for page in &self.0 {
            // SAFETY: The page was allocated with this layout.
            unsafe { dealloc(page.as_ptr(), layout) };
        }
    }
}

#[test]
fn an_empty_class_has_no_slots() {
    let mut class = Class::new();
    assert_eq!(class.allocate(), None);
}

#[test]
fn a_page_is_cut_into_slots_in_order() {
    for size in [16, 64, 2048] {
        let mut pages = Pages(Vec::new());
        let mut class = Class::new();
        pages.add(&mut class, size);

        let page = pages.0[0];
        for offset in (0..Arch::PAGE_SIZE as usize).step_by(size) {
            // SAFETY: The offset is within the page.
            assert_eq!(class.allocate(), Some(unsafe { page.add(offset) }));
        }
        assert_eq!(class.allocate(), None);
    }
}

#[test]
fn freed_slots_are_reused_first() {
    let mut pages = Pages(Vec::new());
    let mut class = Class::new();
    pages.add(&mut class, 32);

    let first = class.allocate().unwrap();
    let second = class.allocate().unwrap();
    // SAFETY: The slots were allocated here, and are not used afterwards.
    unsafe {
        class.free(first);
        class.free(second);
    }
    // The last freed slot comes first.
    assert_eq!(class.allocate(), Some(second));
    assert_eq!(class.allocate(), Some(first));
}

#[test]
fn slots_are_kept_apart() {
    let mut pages = Pages(Vec::new());
    let mut class = Class::new();
    let size = 64;

    let mut slots = Vec::new();
    for value in 0..3 * Arch::PAGE_SIZE as usize / size {
        let slot = class.allocate().unwrap_or_else(|| {
            pages.add(&mut class, size);
            class.allocate().unwrap()
        });
        assert!(slot.cast::<u64>().is_aligned());
        // SAFETY: The slot is ours, and fits a `u64`.
        unsafe { slot.cast::<u64>().write(value as u64) };
        slots.push(slot);
    }
    assert_eq!(pages.0.len(), 3);

    for (value, slot) in slots.iter().enumerate() {
        // SAFETY: The slot holds a value written above.
        assert_eq!(unsafe { slot.cast::<u64>().read() }, value as u64);
    }
    let unique: BTreeSet<_> = slots.iter().collect();
    assert_eq!(unique.len(), slots.len());
}
