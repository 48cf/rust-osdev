use core::{cell::Cell, ptr::NonNull};
use std::{vec, vec::Vec};

use crate::tree::{Keyed, RbTree, Side, Tree, TreeLinks, TreeNode, rb::RedBlack};

struct Item {
    value: u32,
    /// Tells apart items with equal values.
    id: usize,
    main_links: TreeLinks<Item>,
    other_links: TreeLinks<Item>,
    /// The sum of the values in the subtree, as a summary.
    sum: Cell<u64>,
    /// The number of nodes in the subtree, as a summary.
    count: Cell<usize>,
}

/// Tag for a second tree an item can be part of at the same time.
struct Other;

impl Item {
    fn new(value: u32, id: usize) -> Self {
        Self {
            value,
            id,
            main_links: TreeLinks::new(),
            other_links: TreeLinks::new(),
            sum: Cell::new(0),
            count: Cell::new(0),
        }
    }
}

/// SAFETY: [`Item::main_links`] are only returned for the default tag.
unsafe impl TreeNode for Item {
    fn links(&self) -> &TreeLinks<Self> {
        &self.main_links
    }

    fn update(&self, left: Option<&Self>, right: Option<&Self>) {
        let sum = |node: Option<&Self>| node.map_or(0, |node| node.sum.get());
        let count = |node: Option<&Self>| node.map_or(0, |node| node.count.get());
        self.sum.set(u64::from(self.value) + sum(left) + sum(right));
        self.count.set(1 + count(left) + count(right));
    }
}

impl Keyed for Item {
    type Key = u32;

    fn key(&self) -> u32 {
        self.value
    }
}

/// SAFETY: [`Item::other_links`] are only returned for [`Other`].
unsafe impl TreeNode<Other> for Item {
    fn links(&self) -> &TreeLinks<Self> {
        &self.other_links
    }
}

impl Keyed<Other> for Item {
    type Key = u32;

    /// Orders the other tree the other way round.
    fn key(&self) -> u32 {
        u32::MAX - self.value
    }
}

/// Returns items with the values, and their index as id.
fn items(values: &[u32]) -> Vec<Item> {
    values
        .iter()
        .enumerate()
        .map(|(id, &value)| Item::new(value, id))
        .collect()
}

/// Returns the values of the tree's nodes, in order.
fn values<Tag>(tree: &Tree<Item, RedBlack, Tag>) -> Vec<u32>
where
    Item: TreeNode<Tag>,
{
    tree.iter().map(|item| item.value).collect()
}

/// Checks that the tree is a red-black tree with correct links and
/// summaries, and returns its values in order.
fn check(tree: &RbTree<Item>) -> Vec<u32> {
    type Ops = RbTree<Item>;

    /// Checks the subtree at `node`, and returns its black height.
    fn check_node(node: *const Item, parent: *const Item) -> usize {
        if node.is_null() {
            return 1;
        }
        let links = Ops::links(node);
        assert!(links.linked.get(), "a node in the tree is not linked");
        assert_eq!(links.parent.get(), parent, "wrong parent");

        let (left, right) = (Ops::left(node), Ops::right(node));
        let red = Ops::balance(node) == 0;
        if red {
            assert!(
                !is_red(left) && !is_red(right),
                "a red node has a red child"
            );
        }
        let black_height = check_node(left, node);
        assert_eq!(
            check_node(right, node),
            black_height,
            "unequal black heights"
        );

        let item = Ops::node(node);
        let child = |child: *const Item| (!child.is_null()).then(|| Ops::node(child));
        let (sum, count) = (item.sum.get(), item.count.get());
        <Item as TreeNode>::update(item, child(left), child(right));
        assert_eq!(
            (item.sum.get(), item.count.get()),
            (sum, count),
            "stale summary"
        );

        black_height + usize::from(!red)
    }

    fn is_red(node: *const Item) -> bool {
        !node.is_null() && Ops::balance(node) == 0
    }

    assert!(!is_red(tree.root), "the root is red");
    check_node(tree.root, core::ptr::null());

    let values = values(tree);
    assert!(values.is_sorted(), "the nodes are out of order");
    if let Some(root) = tree.root() {
        assert_eq!(root.get().count.get(), values.len());
        let sum: u64 = values.iter().map(|&value| u64::from(value)).sum();
        assert_eq!(root.get().sum.get(), sum);
    }
    values
}

#[test]
fn an_empty_tree_has_no_nodes() {
    let tree = RbTree::<Item>::new();
    assert!(tree.is_empty());
    assert!(tree.root().is_none());
    assert!(tree.first().is_none());
    assert!(tree.last().is_none());
    assert!(tree.find(&1).is_none());
    assert_eq!(check(&tree), []);
}

#[test]
fn nodes_are_kept_in_order() {
    let items = items(&[5, 3, 8, 1, 4, 7, 9, 2, 6]);
    let mut tree = RbTree::<Item>::new();
    for item in &items {
        // SAFETY: The items outlive the tree.
        unsafe { tree.insert(item) };
        check(&tree);
    }
    assert_eq!(check(&tree), [1, 2, 3, 4, 5, 6, 7, 8, 9]);
    assert_eq!(tree.first().unwrap().get().value, 1);
    assert_eq!(tree.last().unwrap().get().value, 9);
}

#[test]
fn sorted_inserts_stay_balanced() {
    let count = if cfg!(miri) { 100 } else { 1000 };
    let values: Vec<u32> = (0..count).collect();
    let items = items(&values);
    let mut tree = RbTree::<Item>::new();
    for item in &items {
        // SAFETY: The items outlive the tree.
        unsafe { tree.insert(item) };
    }
    assert_eq!(check(&tree), values);

    // A red-black tree is at most twice as deep as a perfect one.
    fn depth(cursor: Option<crate::Cursor<'_, Item, RedBlack>>) -> usize {
        cursor.map_or(0, |cursor| {
            1 + depth(cursor.left()).max(depth(cursor.right()))
        })
    }
    let perfect = (count + 1).next_power_of_two().ilog2() as usize;
    assert!(depth(tree.root()) <= 2 * perfect);
}

#[test]
fn equal_keys_keep_their_insertion_order() {
    let items = items(&[2, 1, 2, 2, 1]);
    let mut tree = RbTree::<Item>::new();
    for item in &items {
        // SAFETY: The items outlive the tree.
        unsafe { tree.insert(item) };
    }
    let ids: Vec<usize> = tree.iter().map(|item| item.id).collect();
    assert_eq!(ids, [1, 4, 0, 2, 3]);
    assert_eq!(tree.find(&2).unwrap().get().id, 0);
}

#[test]
fn bounds_find_the_first_fitting_node() {
    let items = items(&[10, 20, 20, 30]);
    let mut tree = RbTree::<Item>::new();
    for item in &items {
        // SAFETY: The items outlive the tree.
        unsafe { tree.insert(item) };
    }

    let id =
        |cursor: Option<crate::Cursor<'_, Item, RedBlack>>| cursor.map(|cursor| cursor.get().id);
    assert_eq!(id(tree.find(&20)), Some(1));
    assert_eq!(id(tree.find(&25)), None);
    assert_eq!(id(tree.lower_bound(&20)), Some(1));
    assert_eq!(id(tree.upper_bound(&20)), Some(3));
    assert_eq!(id(tree.lower_bound(&5)), Some(0));
    assert_eq!(id(tree.upper_bound(&30)), None);
    // The node containing a key in a list of starts, e.g. of ranges.
    assert_eq!(
        id(tree.upper_bound(&25).and_then(|cursor| cursor.prev())),
        Some(2)
    );
}

#[test]
fn cursors_walk_in_order() {
    let items = items(&[4, 2, 6, 1, 3, 5, 7]);
    let mut tree = RbTree::<Item>::new();
    for item in &items {
        // SAFETY: The items outlive the tree.
        unsafe { tree.insert(item) };
    }

    let mut forward = Vec::new();
    let mut cursor = tree.first();
    while let Some(current) = cursor {
        forward.push(current.get().value);
        cursor = current.next();
    }
    assert_eq!(forward, [1, 2, 3, 4, 5, 6, 7]);

    let mut backward = Vec::new();
    let mut cursor = tree.last();
    while let Some(current) = cursor {
        backward.push(current.get().value);
        cursor = current.prev();
    }
    assert_eq!(backward, [7, 6, 5, 4, 3, 2, 1]);

    // SAFETY: The item is linked into the tree.
    let cursor = unsafe { tree.cursor(&items[0]) };
    assert_eq!(cursor.next().unwrap().get().value, 5);
    assert_eq!(cursor.prev().unwrap().get().value, 3);
}

#[test]
fn nodes_can_be_placed_by_hand() {
    let items = items(&[0, 0, 0, 0]);
    let mut tree = RbTree::<Item>::new();
    // SAFETY: The items outlive the tree, and parents are linked into it.
    unsafe {
        tree.insert_child(None, Side::Left, &items[0]);
        tree.insert_child(Some(NonNull::from(&items[0])), Side::Left, &items[1]);
        tree.insert_child(Some(NonNull::from(&items[0])), Side::Right, &items[2]);
        // As found with a cursor, without borrowing the tree.
        let parent = tree.cursor(&items[1]).as_ptr();
        tree.insert_child(Some(parent), Side::Right, &items[3]);
    }
    let ids: Vec<usize> = tree.iter().map(|item| item.id).collect();
    assert_eq!(ids, [1, 3, 0, 2]);
    check(&tree);
}

#[test]
#[should_panic = "already has a child"]
fn taken_places_panic() {
    let items = items(&[0, 0, 0]);
    let mut tree = RbTree::<Item>::new();
    // SAFETY: The items outlive the tree, and parents are linked into it.
    unsafe {
        tree.insert_child(None, Side::Left, &items[0]);
        tree.insert_child(Some(NonNull::from(&items[0])), Side::Left, &items[1]);
        tree.insert_child(Some(NonNull::from(&items[0])), Side::Left, &items[2]);
    }
}

#[test]
#[should_panic = "already linked"]
fn inserting_twice_panics() {
    let items = items(&[1]);
    let mut tree = RbTree::<Item>::new();
    // SAFETY: The item outlives the tree.
    unsafe {
        tree.insert(&items[0]);
        tree.insert(&items[0]);
    }
}

#[test]
fn removed_nodes_are_gone() {
    let items = items(&[5, 3, 8, 1, 4, 7, 9, 2, 6]);
    let mut tree = RbTree::<Item>::new();
    for item in &items {
        // SAFETY: The items outlive the tree.
        unsafe { tree.insert(item) };
    }

    for (index, expected) in [
        (0, [1, 2, 3, 4, 6, 7, 8, 9].as_slice()),
        (3, &[2, 3, 4, 6, 7, 8, 9]),
        (8, &[2, 3, 4, 7, 8, 9]),
        (6, &[2, 3, 4, 7, 8]),
    ] {
        // SAFETY: The item is not linked into another tree.
        assert!(unsafe { tree.remove(&items[index]) });
        assert_eq!(check(&tree), expected);
    }
    // SAFETY: See above.
    assert!(!unsafe { tree.remove(&items[0]) });

    for item in &items {
        // SAFETY: See above.
        unsafe { tree.remove(item) };
    }
    assert!(tree.is_empty());
}

#[test]
fn dropping_the_tree_unlinks_its_nodes() {
    let items = items(&[3, 1, 2]);
    {
        let mut tree = RbTree::<Item>::new();
        for item in &items {
            // SAFETY: The items outlive the tree.
            unsafe { tree.insert(item) };
        }
    }
    // The items can be linked again, and dropped without a linked node
    // assertion failing.
    let mut tree = RbTree::<Item>::new();
    for item in &items {
        // SAFETY: The items outlive the tree.
        unsafe { tree.insert(item) };
    }
    assert_eq!(check(&tree), [1, 2, 3]);
}

#[test]
fn nodes_can_be_in_trees_with_different_tags() {
    let items = items(&[2, 3, 1]);
    let mut tree = RbTree::<Item>::new();
    let mut other = RbTree::<Item, Other>::new();
    for item in &items {
        // SAFETY: The items outlive the trees.
        unsafe {
            tree.insert(item);
            other.insert(item);
        }
    }
    assert_eq!(values(&tree), [1, 2, 3]);
    assert_eq!(values(&other), [3, 2, 1]);

    // SAFETY: The item is not linked into another tree with this tag.
    unsafe { tree.remove(&items[0]) };
    assert_eq!(values(&tree), [1, 3]);
    assert_eq!(values(&other), [3, 2, 1]);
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
fn random_changes_keep_the_tree_valid() {
    let steps = if cfg!(miri) { 100 } else { 20_000 };
    let mut random = Random(0x2545_f491_4f6c_dd1d);
    // Few distinct values, so that equal keys are common.
    let values: Vec<u32> = (0..200).map(|_| random.next(50) as u32).collect();
    let items = items(&values);
    let mut linked = vec![false; items.len()];
    let mut tree = RbTree::<Item>::new();

    for _ in 0..steps {
        let index = random.next(items.len() as u64) as usize;
        if linked[index] {
            // SAFETY: The item is not linked into another tree.
            assert!(unsafe { tree.remove(&items[index]) });
        } else {
            // SAFETY: The items outlive the tree.
            unsafe { tree.insert(&items[index]) };
        }
        linked[index] = !linked[index];

        let mut expected: Vec<u32> = (0..items.len())
            .filter(|&index| linked[index])
            .map(|index| values[index])
            .collect();
        expected.sort_unstable();
        assert_eq!(check(&tree), expected);
    }
}
