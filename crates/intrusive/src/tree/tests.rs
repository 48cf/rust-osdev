use core::{cell::Cell, ptr::NonNull};
use std::{vec, vec::Vec};

use crate::tree::{Balance, Keyed, Side, Tree, TreeLinks, TreeNode, avl::Avl, rb::RedBlack};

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

/// The rules of a kind of tree, which [`check`] checks.
trait Rules: Balance {
    /// Checks the rules for the tree with this root.
    fn check_rules(root: *const Item);
}

impl Rules for RedBlack {
    fn check_rules(root: *const Item) {
        type Ops = Tree<Item, RedBlack>;

        fn is_red(node: *const Item) -> bool {
            !node.is_null() && Ops::balance(node) == 0
        }

        /// Checks the subtree at `node`, and returns its black height.
        fn black_height(node: *const Item) -> usize {
            if node.is_null() {
                return 1;
            }
            let (left, right) = (Ops::left(node), Ops::right(node));
            if is_red(node) {
                assert!(
                    !is_red(left) && !is_red(right),
                    "a red node has a red child"
                );
            }
            let height = black_height(left);
            assert_eq!(black_height(right), height, "unequal black heights");
            height + usize::from(!is_red(node))
        }

        assert!(!is_red(root), "the root is red");
        black_height(root);
    }
}

impl Rules for Avl {
    fn check_rules(root: *const Item) {
        type Ops = Tree<Item, Avl>;

        /// Checks the subtree at `node`, and returns its height.
        fn height(node: *const Item) -> i32 {
            if node.is_null() {
                return 0;
            }
            let (left, right) = (height(Ops::left(node)), height(Ops::right(node)));
            assert!((right - left).abs() <= 1, "unbalanced subtrees");
            assert_eq!(
                i32::from(Ops::balance(node)),
                right - left,
                "wrong balance factor"
            );
            1 + left.max(right)
        }

        height(root);
    }
}

/// Checks that the tree follows its rules and has correct links and
/// summaries, and returns its values in order.
fn check<B: Rules>(tree: &Tree<Item, B>) -> Vec<u32> {
    /// Checks the links and summaries in the subtree at `node`.
    fn check_node<B>(node: *const Item, parent: *const Item) {
        type Ops<B> = Tree<Item, B>;
        if node.is_null() {
            return;
        }
        let links = Ops::<B>::links(node);
        assert!(links.linked.get(), "a node in the tree is not linked");
        assert_eq!(links.parent.get(), parent, "wrong parent");

        let (left, right) = (Ops::<B>::left(node), Ops::<B>::right(node));
        check_node::<B>(left, node);
        check_node::<B>(right, node);

        let item = Ops::<B>::node(node);
        let (sum, count) = (item.sum.get(), item.count.get());
        Ops::<B>::update(node);
        assert_eq!(
            (item.sum.get(), item.count.get()),
            (sum, count),
            "stale summary"
        );
    }

    check_node::<B>(tree.root, core::ptr::null());
    B::check_rules(tree.root);

    let values: Vec<u32> = tree.iter().map(|item| item.value).collect();
    assert!(values.is_sorted(), "the nodes are out of order");
    if let Some(root) = tree.root() {
        assert_eq!(root.get().count.get(), values.len());
        let sum: u64 = values.iter().map(|&value| u64::from(value)).sum();
        assert_eq!(root.get().sum.get(), sum);
    }
    values
}

fn an_empty_tree_has_no_nodes<B: Rules>() {
    let tree = Tree::<Item, B>::new();
    assert!(tree.is_empty());
    assert!(tree.root().is_none());
    assert!(tree.first().is_none());
    assert!(tree.last().is_none());
    assert!(tree.find(&1).is_none());
    assert_eq!(check(&tree), []);
}

fn nodes_are_kept_in_order<B: Rules>() {
    let items = items(&[5, 3, 8, 1, 4, 7, 9, 2, 6]);
    let mut tree = Tree::<Item, B>::new();
    for item in &items {
        // SAFETY: The items outlive the tree.
        unsafe { tree.insert(NonNull::from(item)) };
        check(&tree);
    }
    assert_eq!(check(&tree), [1, 2, 3, 4, 5, 6, 7, 8, 9]);
    assert_eq!(tree.first().unwrap().get().value, 1);
    assert_eq!(tree.last().unwrap().get().value, 9);
}

fn sorted_inserts_stay_balanced<B: Rules>() {
    let count = if cfg!(miri) { 100 } else { 1000 };
    let values: Vec<u32> = (0..count).collect();
    let items = items(&values);
    let mut tree = Tree::<Item, B>::new();
    for item in &items {
        // SAFETY: The items outlive the tree.
        unsafe { tree.insert(NonNull::from(item)) };
    }
    assert_eq!(check(&tree), values);

    // Both kinds of tree are at most twice as deep as a perfect one.
    fn depth<B>(cursor: Option<crate::Cursor<'_, Item, B>>) -> usize {
        cursor.map_or(0, |cursor| {
            1 + depth(cursor.left()).max(depth(cursor.right()))
        })
    }
    let perfect = (count + 1).next_power_of_two().ilog2() as usize;
    assert!(depth(tree.root()) <= 2 * perfect);
}

fn equal_keys_keep_their_insertion_order<B: Rules>() {
    let items = items(&[2, 1, 2, 2, 1]);
    let mut tree = Tree::<Item, B>::new();
    for item in &items {
        // SAFETY: The items outlive the tree.
        unsafe { tree.insert(NonNull::from(item)) };
    }
    let ids: Vec<usize> = tree.iter().map(|item| item.id).collect();
    assert_eq!(ids, [1, 4, 0, 2, 3]);
    assert_eq!(tree.find(&2).unwrap().get().id, 0);
}

fn bounds_find_the_first_fitting_node<B: Rules>() {
    let items = items(&[10, 20, 20, 30]);
    let mut tree = Tree::<Item, B>::new();
    for item in &items {
        // SAFETY: The items outlive the tree.
        unsafe { tree.insert(NonNull::from(item)) };
    }

    assert_eq!(tree.find(&20).map(|cursor| cursor.get().id), Some(1));
    assert_eq!(tree.find(&25).map(|cursor| cursor.get().id), None);
    assert_eq!(tree.lower_bound(&20).map(|cursor| cursor.get().id), Some(1));
    assert_eq!(tree.upper_bound(&20).map(|cursor| cursor.get().id), Some(3));
    assert_eq!(tree.lower_bound(&5).map(|cursor| cursor.get().id), Some(0));
    assert_eq!(tree.upper_bound(&30).map(|cursor| cursor.get().id), None);
    // The last node with a key of at most 25.
    assert_eq!(
        tree.upper_bound(&25)
            .and_then(|cursor| cursor.prev())
            .map(|cursor| cursor.get().id),
        Some(2)
    );
}

fn cursors_walk_in_order<B: Rules>() {
    let items = items(&[4, 2, 6, 1, 3, 5, 7]);
    let mut tree = Tree::<Item, B>::new();
    for item in &items {
        // SAFETY: The items outlive the tree.
        unsafe { tree.insert(NonNull::from(item)) };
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

fn nodes_can_be_placed_by_hand<B: Rules>() {
    let items = items(&[0, 0, 0, 0]);
    let mut tree = Tree::<Item, B>::new();
    // SAFETY: The items outlive the tree, and parents are linked into it.
    unsafe {
        tree.insert_child(None, Side::Left, NonNull::from(&items[0]));
        tree.insert_child(
            Some(NonNull::from(&items[0])),
            Side::Left,
            NonNull::from(&items[1]),
        );
        tree.insert_child(
            Some(NonNull::from(&items[0])),
            Side::Right,
            NonNull::from(&items[2]),
        );
        // As found with a cursor, without borrowing the tree.
        let parent = tree.cursor(&items[1]).as_ptr();
        tree.insert_child(Some(parent), Side::Right, NonNull::from(&items[3]));
    }
    let ids: Vec<usize> = tree.iter().map(|item| item.id).collect();
    assert_eq!(ids, [1, 3, 0, 2]);
    check(&tree);
}

fn taken_places_panic<B: Rules>() {
    let items = items(&[0, 0, 0]);
    let mut tree = Tree::<Item, B>::new();
    // SAFETY: The items outlive the tree, and parents are linked into it.
    unsafe {
        tree.insert_child(None, Side::Left, NonNull::from(&items[0]));
        tree.insert_child(
            Some(NonNull::from(&items[0])),
            Side::Left,
            NonNull::from(&items[1]),
        );
        tree.insert_child(
            Some(NonNull::from(&items[0])),
            Side::Left,
            NonNull::from(&items[2]),
        );
    }
}

fn inserting_twice_panics<B: Rules>() {
    let items = items(&[1]);
    let mut tree = Tree::<Item, B>::new();
    // SAFETY: The item outlives the tree.
    unsafe {
        tree.insert(NonNull::from(&items[0]));
        tree.insert(NonNull::from(&items[0]));
    }
}

fn removed_nodes_are_gone<B: Rules>() {
    let items = items(&[5, 3, 8, 1, 4, 7, 9, 2, 6]);
    let mut tree = Tree::<Item, B>::new();
    for item in &items {
        // SAFETY: The items outlive the tree.
        unsafe { tree.insert(NonNull::from(item)) };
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

fn dropping_the_tree_unlinks_its_nodes<B: Rules>() {
    let items = items(&[3, 1, 2]);
    {
        let mut tree = Tree::<Item, B>::new();
        for item in &items {
            // SAFETY: The items outlive the tree.
            unsafe { tree.insert(NonNull::from(item)) };
        }
    }
    // The items can be linked again, and dropped without a linked node
    // assertion failing.
    let mut tree = Tree::<Item, B>::new();
    for item in &items {
        // SAFETY: The items outlive the tree.
        unsafe { tree.insert(NonNull::from(item)) };
    }
    assert_eq!(check(&tree), [1, 2, 3]);
}

fn nodes_can_be_in_trees_with_different_tags<B: Rules>() {
    let items = items(&[2, 3, 1]);
    let mut tree = Tree::<Item, B>::new();
    let mut other = Tree::<Item, B, Other>::new();
    for item in &items {
        // SAFETY: The items outlive the trees.
        unsafe {
            tree.insert(NonNull::from(item));
            other.insert(NonNull::from(item));
        }
    }
    assert_eq!(
        tree.iter().map(|item| item.value).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    assert_eq!(
        other.iter().map(|item| item.value).collect::<Vec<_>>(),
        [3, 2, 1]
    );

    // SAFETY: The item is not linked into another tree with this tag.
    unsafe { tree.remove(&items[0]) };
    assert_eq!(
        tree.iter().map(|item| item.value).collect::<Vec<_>>(),
        [1, 3]
    );
    assert_eq!(
        other.iter().map(|item| item.value).collect::<Vec<_>>(),
        [3, 2, 1]
    );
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

fn random_changes_keep_the_tree_valid<B: Rules>() {
    let steps = if cfg!(miri) { 100 } else { 20_000 };
    let mut random = Random(0x2545_f491_4f6c_dd1d);
    // Few distinct values, so that equal keys are common.
    let values: Vec<u32> = (0..200).map(|_| random.next(50) as u32).collect();
    let items = items(&values);
    let mut linked = vec![false; items.len()];
    let mut tree = Tree::<Item, B>::new();

    for _ in 0..steps {
        let index = random.next(items.len() as u64) as usize;
        if linked[index] {
            // SAFETY: The item is not linked into another tree.
            assert!(unsafe { tree.remove(&items[index]) });
        } else {
            // SAFETY: The items outlive the tree.
            unsafe { tree.insert(NonNull::from(&items[index])) };
        }
        linked[index] = !linked[index];

        // Under Miri, which is slow, only check the end, as it is there to
        // catch undefined behavior in the changes rather than in the check.
        if !cfg!(miri) {
            assert_eq!(check(&tree), expected(&values, &linked));
        }
    }
    assert_eq!(check(&tree), expected(&values, &linked));
}

/// Returns the values of the linked items, in order.
fn expected(values: &[u32], linked: &[bool]) -> Vec<u32> {
    let mut expected: Vec<u32> = values
        .iter()
        .zip(linked)
        .filter(|&(_, &linked)| linked)
        .map(|(&value, _)| value)
        .collect();
    expected.sort_unstable();
    expected
}

/// Runs every test for both kinds of tree, in a module for each.
macro_rules! tests {
    ($($(#[$attribute:meta])* $name:ident,)*) => {
        mod red_black {
            $(
                #[test]
                $(#[$attribute])*
                fn $name() {
                    super::$name::<super::RedBlack>();
                }
            )*
        }

        mod avl {
            $(
                #[test]
                $(#[$attribute])*
                fn $name() {
                    super::$name::<super::Avl>();
                }
            )*
        }
    };
}

tests! {
    an_empty_tree_has_no_nodes,
    nodes_are_kept_in_order,
    sorted_inserts_stay_balanced,
    equal_keys_keep_their_insertion_order,
    bounds_find_the_first_fitting_node,
    cursors_walk_in_order,
    nodes_can_be_placed_by_hand,
    #[should_panic = "already has a child"]
    taken_places_panic,
    #[should_panic = "already linked"]
    inserting_twice_panics,
    removed_nodes_are_gone,
    dropping_the_tree_unlinks_its_nodes,
    nodes_can_be_in_trees_with_different_tags,
    random_changes_keep_the_tree_valid,
}
