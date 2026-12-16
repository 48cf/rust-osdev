use core::ptr::NonNull;
use std::vec::Vec;

use crate::{Links, List, Node};

struct Item {
    value: u32,
    main_links: Links<Item>,
    other_links: Links<Item>,
}

/// Tag for a second list an item can be part of at the same time.
struct Other;

impl Item {
    fn new(value: u32) -> Self {
        Self {
            value,
            main_links: Links::new(),
            other_links: Links::new(),
        }
    }
}

/// SAFETY: [`Self::main_links`] are only returned for the default tag.
unsafe impl Node for Item {
    fn links(&self) -> &Links<Self> {
        &self.main_links
    }
}

/// SAFETY: [`Self::other_links`] are only returned for [`Other`].
unsafe impl Node<Other> for Item {
    fn links(&self) -> &Links<Self> {
        &self.other_links
    }
}

/// Pops all nodes from the front and returns their values.
fn drain<Tag>(list: &mut List<Item, Tag>) -> Vec<u32>
where
    Item: Node<Tag>,
{
    let mut values = Vec::new();
    while let Some(node) = list.pop_front() {
        // SAFETY: All items outlive the lists in these tests.
        values.push(unsafe { node.as_ref() }.value);
    }
    values
}

#[test]
fn push_back_is_fifo() {
    let items = [Item::new(1), Item::new(2), Item::new(3)];
    let mut list = List::<Item>::new();

    for item in &items {
        // SAFETY: The items outlive the list.
        unsafe { list.push_back(NonNull::from(item)) };
    }

    assert_eq!(drain(&mut list), [1, 2, 3]);
    assert!(list.is_empty());
}

#[test]
fn push_front_is_lifo() {
    let items = [Item::new(1), Item::new(2), Item::new(3)];
    let mut list = List::<Item>::new();

    for item in &items {
        // SAFETY: The items outlive the list.
        unsafe { list.push_front(NonNull::from(item)) };
    }

    assert_eq!(drain(&mut list), [3, 2, 1]);
}

#[test]
fn front_and_back() {
    let items = [Item::new(1), Item::new(2)];
    let mut list = List::<Item>::new();
    assert!(list.front().is_none() && list.back().is_none());

    for item in &items {
        // SAFETY: The items outlive the list.
        unsafe { list.push_back(NonNull::from(item)) };
    }

    // SAFETY: The items outlive the list.
    unsafe {
        assert_eq!(list.front().unwrap().as_ref().value, 1);
        assert_eq!(list.back().unwrap().as_ref().value, 2);
    }

    let back = list.pop_back().unwrap();
    // SAFETY: The items outlive the list.
    assert_eq!(unsafe { back.as_ref() }.value, 2);
    assert_eq!(drain(&mut list), [1]);
}

#[test]
fn iter_front_to_back() {
    let items = [Item::new(0), Item::new(1), Item::new(2)];
    let mut list = List::<Item>::new();
    assert_eq!(list.iter().count(), 0);

    for item in &items {
        // SAFETY: The items outlive the list.
        unsafe { list.push_back(NonNull::from(item)) };
    }

    let values: Vec<u32> = list.iter().map(|item| item.value).collect();
    assert_eq!(values, [0, 1, 2]);
    // Iterating does not unlink anything.
    assert_eq!(drain(&mut list), [0, 1, 2]);
}

#[test]
fn unlink_anywhere() {
    for removed in 0..4 {
        let items = [Item::new(0), Item::new(1), Item::new(2), Item::new(3)];
        let mut list = List::<Item>::new();

        for item in &items {
            // SAFETY: The items outlive the list.
            unsafe { list.push_back(NonNull::from(item)) };
        }

        // SAFETY: The item is only linked into this list.
        assert!(unsafe { list.unlink(&items[removed]) });

        let expected: Vec<u32> = (0..4).filter(|&value| value != removed as u32).collect();
        assert_eq!(drain(&mut list), expected);
    }
}

#[test]
fn unlink_twice() {
    let item = Item::new(1);
    let mut list = List::<Item>::new();

    // SAFETY: The item outlives the list, and is only linked into it.
    unsafe {
        assert!(!list.unlink(&item));
        list.push_back(NonNull::from(&item));
        assert!(list.unlink(&item));
        assert!(!list.unlink(&item));
    }
    assert!(list.is_empty());
}

#[test]
fn relink_after_unlink() {
    let items = [Item::new(1), Item::new(2)];
    let mut list = List::<Item>::new();

    // SAFETY: The items outlive the list, and are only linked into it.
    unsafe {
        list.push_back(NonNull::from(&items[0]));
        list.push_back(NonNull::from(&items[1]));
        list.unlink(&items[0]);
        list.push_back(NonNull::from(&items[0]));
    }

    assert_eq!(drain(&mut list), [2, 1]);
}

#[test]
#[should_panic = "node is already linked"]
fn push_linked_node() {
    let item = Item::new(1);
    let mut list = List::<Item>::new();

    // SAFETY: The item outlives the list.
    unsafe {
        list.push_back(NonNull::from(&item));
        list.push_back(NonNull::from(&item));
    }
}

#[test]
fn two_lists_with_tags() {
    let items = [Item::new(1), Item::new(2), Item::new(3)];
    let mut list = List::<Item>::new();
    let mut other = List::<Item, Other>::new();

    for item in &items {
        // SAFETY: The items outlive both lists.
        unsafe {
            list.push_back(NonNull::from(item));
            other.push_front(NonNull::from(item));
        }
    }

    // SAFETY: The item is only linked into `list` with the default tag.
    unsafe { list.unlink(&items[1]) };

    assert_eq!(drain(&mut list), [1, 3]);
    assert_eq!(drain(&mut other), [3, 2, 1]);
}

#[test]
fn drop_unlinks_nodes() {
    let item = Item::new(1);

    {
        let mut list = List::<Item>::new();
        // SAFETY: The item outlives the list.
        unsafe { list.push_back(NonNull::from(&item)) };
    }

    let mut list = List::<Item>::new();
    // SAFETY: The item outlives the list, and was unlinked by the drop.
    unsafe { list.push_back(NonNull::from(&item)) };
    assert_eq!(drain(&mut list), [1]);
}

#[test]
#[cfg(debug_assertions)]
#[should_panic = "node dropped while linked"]
fn drop_linked_node() {
    let mut list = List::<Item>::new();
    let item = Item::new(1);
    // SAFETY: Not upheld on purpose, the item is dropped first.
    unsafe { list.push_back(NonNull::from(&item)) };
    drop(item);
    // The list is leaked, as it now points to a dropped item.
    core::mem::forget(list);
}
