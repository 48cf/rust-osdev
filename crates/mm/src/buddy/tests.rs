use core::mem::MaybeUninit;
use std::{vec, vec::Vec};

use crate::buddy::BuddyTree;

#[test]
fn a_fresh_tree_has_whole_roots_free() {
    let mut nodes = vec![MaybeUninit::uninit(); BuddyTree::nodes(2, 3)];
    let mut tree = BuddyTree::new(&mut nodes, 3, 0..16);
    assert_eq!(tree.pages(), 16);
    assert_eq!(tree.allocate(3), Some(0));
    assert_eq!(tree.allocate(3), Some(8));
    assert_eq!(tree.allocate(0), None);
}

#[test]
fn orders_larger_than_the_roots_are_not_allocated() {
    let mut nodes = vec![MaybeUninit::uninit(); BuddyTree::nodes(4, 2)];
    let mut tree = BuddyTree::new(&mut nodes, 2, 0..16);
    assert_eq!(tree.allocate(3), None);
}

#[test]
fn blocks_are_split_and_taken_from_the_lowest_pages() {
    let mut nodes = vec![MaybeUninit::uninit(); BuddyTree::nodes(1, 3)];
    let mut tree = BuddyTree::new(&mut nodes, 3, 0..8);
    assert_eq!(tree.allocate(0), Some(0));
    assert_eq!(tree.allocate(1), Some(2));
    assert_eq!(tree.allocate(0), Some(1));
    assert_eq!(tree.allocate(2), Some(4));
    assert_eq!(tree.allocate(0), None);
}

#[test]
fn freed_buddies_are_merged() {
    let mut nodes = vec![MaybeUninit::uninit(); BuddyTree::nodes(1, 3)];
    let mut tree = BuddyTree::new(&mut nodes, 3, 0..8);
    let blocks: Vec<_> = (0..8).map(|_| tree.allocate(0).unwrap()).collect();
    assert_eq!(tree.allocate(0), None);
    for block in blocks {
        tree.free(block, 0);
    }
    assert_eq!(tree.allocate(3), Some(0));
}

#[test]
fn pages_outside_of_the_free_range_are_allocated() {
    let mut nodes = vec![MaybeUninit::uninit(); BuddyTree::nodes(2, 3)];
    let mut tree = BuddyTree::new(&mut nodes, 3, 3..13);
    // 3, 4..8 and 8..12 and 12 are free; blocks stay aligned.
    assert_eq!(tree.allocate(3), None);
    assert_eq!(tree.allocate(2), Some(4));
    assert_eq!(tree.allocate(2), Some(8));
    assert_eq!(tree.allocate(1), None);
    assert_eq!(tree.allocate(0), Some(3));
    assert_eq!(tree.allocate(0), Some(12));
    assert_eq!(tree.allocate(0), None);
}

#[test]
#[should_panic = "not allocated with this order"]
fn freeing_twice_panics() {
    let mut nodes = vec![MaybeUninit::uninit(); BuddyTree::nodes(1, 3)];
    let mut tree = BuddyTree::new(&mut nodes, 3, 0..8);
    let block = tree.allocate(1).unwrap();
    tree.free(block, 1);
    tree.free(block, 1);
}

#[test]
#[should_panic = "not allocated with this order"]
fn freeing_with_a_smaller_order_panics() {
    let mut nodes = vec![MaybeUninit::uninit(); BuddyTree::nodes(1, 3)];
    let mut tree = BuddyTree::new(&mut nodes, 3, 0..8);
    let block = tree.allocate(2).unwrap();
    tree.free(block, 1);
}

#[test]
#[should_panic = "not allocated with this order"]
fn freeing_with_a_larger_order_panics() {
    let mut nodes = vec![MaybeUninit::uninit(); BuddyTree::nodes(1, 3)];
    let mut tree = BuddyTree::new(&mut nodes, 3, 0..8);
    tree.allocate(1).unwrap();
    tree.allocate(1).unwrap();
    // Both halves of the block 0..4 are allocated, but not the block.
    tree.free(0, 2);
}

#[test]
#[should_panic = "not aligned"]
fn freeing_a_misaligned_block_panics() {
    let mut nodes = vec![MaybeUninit::uninit(); BuddyTree::nodes(1, 3)];
    let mut tree = BuddyTree::new(&mut nodes, 3, 0..8);
    tree.free(2, 2);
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
fn random_allocations_do_not_overlap_and_merge_back() {
    const ORDER: u32 = 5;
    const ROOTS: usize = 3;
    // Not at root boundaries, to cover partial roots.
    const FREE: core::ops::Range<usize> = 5..90;
    let steps = if cfg!(miri) { 500 } else { 20_000 };

    let mut fresh = vec![MaybeUninit::uninit(); BuddyTree::nodes(ROOTS, ORDER)];
    let fresh = BuddyTree::new(&mut fresh, ORDER, FREE);
    let mut nodes = vec![MaybeUninit::uninit(); BuddyTree::nodes(ROOTS, ORDER)];
    let mut tree = BuddyTree::new(&mut nodes, ORDER, FREE);

    let mut random = Random(0x2545_f491_4f6c_dd1d);
    let mut used = [false; ROOTS << ORDER];
    let mut blocks = Vec::new();
    for _ in 0..steps {
        if blocks.is_empty() || random.next(3) != 0 {
            let order = random.next(u64::from(ORDER) + 1) as u32;
            let Some(page) = tree.allocate(order) else {
                continue;
            };
            assert!(page.is_multiple_of(1 << order), "misaligned block");
            let block = page..page + (1 << order);
            assert!(
                FREE.start <= block.start && block.end <= FREE.end,
                "allocated a page that is not free"
            );
            assert!(
                used[block.clone()].iter().all(|used| !used),
                "allocated a page twice"
            );
            used[block].fill(true);
            blocks.push((page, order));
        } else {
            let (page, order) = blocks.swap_remove(random.next(blocks.len() as u64) as usize);
            tree.free(page, order);
            used[page..page + (1 << order)].fill(false);
        }
    }

    for (page, order) in blocks {
        tree.free(page, order);
    }
    assert_eq!(
        tree.nodes, fresh.nodes,
        "the freed blocks were not merged back"
    );
}
