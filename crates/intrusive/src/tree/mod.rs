mod avl;
mod rb;
#[cfg(test)]
mod tests;

use core::{cell::Cell, marker::PhantomData, ptr::NonNull};

use avl::Avl;
use rb::RedBlack;

mod private {
    use crate::tree::{Side, Tree, TreeNode};

    pub trait Sealed: Sized {
        /// The balance of a node that was just linked as a leaf.
        const NEW: i8;

        /// Rebalances the tree after `node` was linked as a leaf.
        fn after_insert<T, Tag>(tree: &mut Tree<T, Self, Tag>, node: *const T)
        where
            T: TreeNode<Tag>;

        /// Rebalances the tree after a node with balance `removed` was
        /// removed from the `side` of `parent`, or from the root if `parent`
        /// is null.
        fn after_remove<T, Tag>(
            tree: &mut Tree<T, Self, Tag>,
            parent: *const T,
            side: Side,
            removed: i8,
        ) where
            T: TreeNode<Tag>;
    }
}

/// Links embedded in a node, so that it can be part of a [`Tree`].
///
/// A node needs one [`TreeLinks`] for every tree it can be part of at the
/// same time, see [`TreeNode`].
pub struct TreeLinks<T> {
    parent: Cell<*const T>,
    left: Cell<*const T>,
    right: Cell<*const T>,
    /// What the tree's [`Balance`] keeps about the node, e.g. its color.
    balance: Cell<i8>,
    linked: Cell<bool>,
}

impl<T> TreeLinks<T> {
    pub const fn new() -> Self {
        Self {
            parent: Cell::new(core::ptr::null()),
            left: Cell::new(core::ptr::null()),
            right: Cell::new(core::ptr::null()),
            balance: Cell::new(0),
            linked: Cell::new(false),
        }
    }
}

impl<T> Default for TreeLinks<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Drop for TreeLinks<T> {
    fn drop(&mut self) {
        // A node dropped while linked leaves a dangling pointer in its tree.
        debug_assert!(!self.linked.get(), "node dropped while linked");
    }
}

/// A type that can be part of a [`Tree`].
///
/// `Tag` selects which [`TreeLinks`] a tree uses, like for lists, see
/// [`crate::Node`].
///
/// # Safety
///
/// The implementor ensures that [`Self::links`] always returns the same
/// links of the node, and that these links are not returned for any other
/// tag, nor used in any other way.
pub unsafe trait TreeNode<Tag = ()>: Sized {
    /// Returns the links used by trees with this tag.
    fn links(&self) -> &TreeLinks<Self>;

    /// Recomputes the node's summary of its subtree, e.g. the largest gap in
    /// it, from the node itself and the summaries of its children.
    ///
    /// The tree calls this whenever the subtree changes, children before
    /// their parents. The summary must only depend on the nodes of the
    /// subtree in order, and not on its shape, as rotations do not update
    /// the nodes above them. Does nothing by default.
    fn update(&self, left: Option<&Self>, right: Option<&Self>) {
        let _ = (left, right);
    }
}

/// A [`TreeNode`] that is ordered by a key, so that trees can insert and
/// find it by key.
pub trait Keyed<Tag = ()>: TreeNode<Tag> {
    type Key: Ord;

    /// Returns the key of the node, which must not change while it is
    /// linked into a tree with this tag.
    fn key(&self) -> Self::Key;
}

/// A side of a node in a [`Tree`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    /// Returns the other side.
    pub fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

/// How a [`Tree`] stays balanced, as a red-black tree in [`RbTree`], or as an
/// AVL tree in [`AvlTree`].
pub trait Balance: private::Sealed {}

/// An intrusive balanced binary search tree.
///
/// The tree does not own its nodes, it only links them through their
/// [`TreeLinks`], so it never allocates. Every node must stay alive, in place
/// and not mutably borrowed while it is linked, which is required by
/// [`Self::insert_child`] and [`Self::insert`]. Dropping the tree unlinks all
/// of its nodes.
///
/// Nodes are placed with [`Self::insert_child`], or by key with
/// [`Self::insert`], and found with a [`Cursor`], e.g. from
/// [`Self::root`] or [`Self::lower_bound`].
pub struct Tree<T, B, Tag = ()>
where
    T: TreeNode<Tag>,
{
    root: *const T,
    _marker: PhantomData<(fn() -> Tag, B)>,
}

/// An intrusive AVL tree, see [`Tree`].
///
/// It is shallower than an [`RbTree`], so finding nodes is a bit faster, but
/// removing them may need more rotations.
pub type AvlTree<T, Tag = ()> = Tree<T, Avl, Tag>;

/// An intrusive red-black tree, see [`Tree`].
pub type RbTree<T, Tag = ()> = Tree<T, RedBlack, Tag>;

impl<T, B, Tag> Tree<T, B, Tag>
where
    T: TreeNode<Tag>,
{
    pub const fn new() -> Self {
        Self {
            root: core::ptr::null(),
            _marker: PhantomData,
        }
    }

    /// Returns whether the tree has no nodes.
    pub fn is_empty(&self) -> bool {
        self.root.is_null()
    }

    /// Returns a cursor at the root.
    pub fn root(&self) -> Option<Cursor<'_, T, B, Tag>> {
        Cursor::at(self.root)
    }

    /// Returns a cursor at the first node in order.
    pub fn first(&self) -> Option<Cursor<'_, T, B, Tag>> {
        self.root().map(Cursor::leftmost)
    }

    /// Returns a cursor at the last node in order.
    pub fn last(&self) -> Option<Cursor<'_, T, B, Tag>> {
        self.root().map(Cursor::rightmost)
    }

    /// Returns a cursor at `node`.
    ///
    /// # Safety
    ///
    /// The caller ensures that the node is linked into this tree.
    pub unsafe fn cursor(&self, node: &T) -> Cursor<'_, T, B, Tag> {
        debug_assert!(Self::links(node).linked.get(), "node is not linked");
        // Use the pointer the tree keeps, which the node was linked with.
        let parent = Self::links(node).parent.get();
        let node = if parent.is_null() {
            self.root
        } else {
            Self::child(parent, Self::side_of(node))
        };
        Cursor {
            node,
            _tree: PhantomData,
        }
    }

    /// Returns an iterator over the nodes, in order.
    pub fn iter(&self) -> Iter<'_, T, B, Tag> {
        Iter { next: self.first() }
    }

    /// Unlinks all nodes, without rebalancing.
    pub fn clear(&mut self) {
        let mut node = core::mem::replace(&mut self.root, core::ptr::null());
        // Go down to a leaf, cutting the links on the way, and unlink it.
        while !node.is_null() {
            let links = Self::links(node);
            let child = links.left.replace(core::ptr::null());
            if !child.is_null() {
                node = child;
                continue;
            }
            let child = links.right.replace(core::ptr::null());
            if !child.is_null() {
                node = child;
                continue;
            }
            node = links.parent.replace(core::ptr::null());
            links.linked.set(false);
        }
    }

    // The helpers below only take pointers to nodes that are linked into
    // this tree, or null where noted. Linked nodes are alive and not mutably
    // borrowed, see `insert_child`.

    /// Returns the node behind a pointer to a linked node.
    fn node<'n>(node: *const T) -> &'n T {
        // SAFETY: Linked nodes are alive and not mutably borrowed.
        unsafe { &*node }
    }

    fn links<'n>(node: *const T) -> &'n TreeLinks<T> {
        T::links(Self::node(node))
    }

    fn parent(node: *const T) -> *const T {
        Self::links(node).parent.get()
    }

    fn left(node: *const T) -> *const T {
        Self::links(node).left.get()
    }

    fn right(node: *const T) -> *const T {
        Self::links(node).right.get()
    }

    fn child(node: *const T, side: Side) -> *const T {
        match side {
            Side::Left => Self::left(node),
            Side::Right => Self::right(node),
        }
    }

    /// Sets the child on `side`, which may be null.
    fn set_child(node: *const T, side: Side, child: *const T) {
        match side {
            Side::Left => Self::links(node).left.set(child),
            Side::Right => Self::links(node).right.set(child),
        }
    }

    fn balance(node: *const T) -> i8 {
        Self::links(node).balance.get()
    }

    fn set_balance(node: *const T, balance: i8) {
        Self::links(node).balance.set(balance);
    }

    /// Returns which side of its parent the node is on, or the left side for
    /// the root.
    fn side_of(node: *const T) -> Side {
        let parent = Self::parent(node);
        if parent.is_null() || Self::left(parent) == node {
            Side::Left
        } else {
            Side::Right
        }
    }

    fn leftmost(mut node: *const T) -> *const T {
        while !Self::left(node).is_null() {
            node = Self::left(node);
        }
        node
    }

    /// Makes `new`, which may be null, the child of `parent` in place of
    /// `old`, or the root if `parent` is null.
    fn replace_child(&mut self, parent: *const T, old: *const T, new: *const T) {
        if parent.is_null() {
            self.root = new;
        } else if Self::left(parent) == old {
            Self::set_child(parent, Side::Left, new);
        } else {
            Self::set_child(parent, Side::Right, new);
        }
    }

    /// Rotates the subtree at `node`, so that the node moves down to `side`
    /// and its child on the other side takes its place.
    fn rotate(&mut self, node: *const T, side: Side) {
        let up = Self::child(node, side.other());
        let middle = Self::child(up, side);

        Self::set_child(node, side.other(), middle);
        if !middle.is_null() {
            Self::links(middle).parent.set(node);
        }
        let parent = Self::parent(node);
        Self::links(up).parent.set(parent);
        self.replace_child(parent, node, up);
        Self::set_child(up, side, node);
        Self::links(node).parent.set(up);

        // The nodes above have the same nodes in their subtrees as before.
        Self::update(node);
        Self::update(up);
    }

    /// Recomputes the summary of `node`, see [`TreeNode::update`].
    fn update(node: *const T) {
        let child = |child: *const T| (!child.is_null()).then(|| Self::node(child));
        Self::node(node).update(child(Self::left(node)), child(Self::right(node)));
    }

    /// Recomputes the summaries from `node`, which may be null, up to the
    /// root.
    fn update_to_root(&self, mut node: *const T) {
        while !node.is_null() {
            Self::update(node);
            node = Self::parent(node);
        }
    }
}

impl<T, B, Tag> Tree<T, B, Tag>
where
    T: TreeNode<Tag>,
    B: Balance,
{
    /// Links `node` as the child on `side` of `parent`, or as the root if
    /// `parent` is `None`, and rebalances the tree.
    ///
    /// The caller is responsible for the order, e.g. by finding the place
    /// with a [`Cursor`], see [`Cursor::as_ptr`].
    ///
    /// # Panics
    ///
    /// Panics if the node is already linked into a tree with this tag, or if
    /// the place is taken.
    ///
    /// # Safety
    ///
    /// The caller ensures that `parent` is linked into this tree, and that
    /// the node stays alive, in place and not mutably borrowed until it is
    /// removed from this tree. The tree keeps the pointer, and hands it back
    /// from [`Cursor::as_ptr`].
    pub unsafe fn insert_child(
        &mut self,
        parent: Option<NonNull<T>>,
        side: Side,
        node: NonNull<T>,
    ) {
        let parent = parent.map_or(core::ptr::null(), |parent| parent.as_ptr().cast_const());
        let node = node.as_ptr().cast_const();
        let links = Self::links(node);
        assert!(!links.linked.get(), "node is already linked");
        if parent.is_null() {
            assert!(self.root.is_null(), "the tree already has a root");
        } else {
            assert!(
                Self::child(parent, side).is_null(),
                "the parent already has a child on that side"
            );
        }

        links.linked.set(true);
        links.parent.set(parent);
        links.left.set(core::ptr::null());
        links.right.set(core::ptr::null());
        links.balance.set(B::NEW);
        if parent.is_null() {
            self.root = node;
        } else {
            Self::set_child(parent, side, node);
        }

        self.update_to_root(node);
        B::after_insert(self, node);
    }

    /// Removes `node` and rebalances the tree, returns whether it was linked.
    ///
    /// # Safety
    ///
    /// The caller ensures that the node is not linked into another tree with
    /// this tag.
    pub unsafe fn remove(&mut self, node: &T) -> bool {
        let links = Self::links(node);
        if !links.linked.replace(false) {
            return false;
        }

        let node: *const T = node;
        let (left, right) = (Self::left(node), Self::right(node));
        // Where a node was taken out, and its balance.
        let (parent, side, removed) = if left.is_null() || right.is_null() {
            // Replace the node by its only child, if any.
            let child = if left.is_null() { right } else { left };
            let parent = Self::parent(node);
            let side = Self::side_of(node);
            self.replace_child(parent, node, child);
            if !child.is_null() {
                Self::links(child).parent.set(parent);
            }
            (parent, side, Self::balance(node))
        } else {
            // Replace the node by its successor, the leftmost node on its
            // right, which has no left child.
            let successor = Self::leftmost(right);
            let removed = Self::balance(successor);
            let (parent, side) = if Self::parent(successor) == node {
                (successor, Side::Right)
            } else {
                let parent = Self::parent(successor);
                let child = Self::right(successor);
                Self::set_child(parent, Side::Left, child);
                if !child.is_null() {
                    Self::links(child).parent.set(parent);
                }
                Self::set_child(successor, Side::Right, right);
                Self::links(right).parent.set(successor);
                (parent, Side::Left)
            };
            let above = Self::parent(node);
            self.replace_child(above, node, successor);
            Self::links(successor).parent.set(above);
            Self::set_child(successor, Side::Left, left);
            Self::links(left).parent.set(successor);
            Self::links(successor).balance.set(Self::balance(node));
            (parent, side, removed)
        };

        links.parent.set(core::ptr::null());
        links.left.set(core::ptr::null());
        links.right.set(core::ptr::null());

        self.update_to_root(parent);
        B::after_remove(self, parent, side, removed);
        true
    }
}

impl<T, B, Tag> Tree<T, B, Tag>
where
    T: Keyed<Tag>,
    B: Balance,
{
    /// Links `node` in order of its key, after the nodes with an equal key,
    /// and rebalances the tree.
    ///
    /// # Panics
    ///
    /// Panics if the node is already linked into a tree with this tag.
    ///
    /// # Safety
    ///
    /// The caller ensures that the node stays alive, in place and not
    /// mutably borrowed until it is removed from this tree. The tree keeps
    /// the pointer, and hands it back from [`Cursor::as_ptr`].
    pub unsafe fn insert(&mut self, node: NonNull<T>) {
        // SAFETY: The node is alive, ensured by the caller.
        let key = unsafe { node.as_ref() }.key();
        let mut place = None;
        let mut next = self.root;
        while !next.is_null() {
            let side = if key < Self::node(next).key() {
                Side::Left
            } else {
                Side::Right
            };
            place = Some((next, side));
            next = Self::child(next, side);
        }

        match place {
            // SAFETY: The parent was found in this tree, and the node stays
            // alive, ensured by the caller.
            None => unsafe { self.insert_child(None, Side::Left, node) },
            // SAFETY: See above.
            Some((parent, side)) => unsafe {
                self.insert_child(NonNull::new(parent.cast_mut()), side, node)
            },
        }
    }

    /// Returns a cursor at the first node whose key is equal to `key`.
    pub fn find(&self, key: &T::Key) -> Option<Cursor<'_, T, B, Tag>> {
        self.lower_bound(key)
            .filter(|cursor| cursor.get().key() == *key)
    }

    /// Returns a cursor at the first node whose key is at least `key`.
    pub fn lower_bound(&self, key: &T::Key) -> Option<Cursor<'_, T, B, Tag>> {
        self.bound(|node| node >= key)
    }

    /// Returns a cursor at the first node whose key is greater than `key`.
    pub fn upper_bound(&self, key: &T::Key) -> Option<Cursor<'_, T, B, Tag>> {
        self.bound(|node| node > key)
    }

    /// Returns a cursor at the first node whose key satisfies `predicate`,
    /// which is false for all nodes before it and true for all after.
    fn bound(&self, predicate: impl Fn(&T::Key) -> bool) -> Option<Cursor<'_, T, B, Tag>> {
        let mut found = core::ptr::null();
        let mut next = self.root;
        while !next.is_null() {
            if predicate(&Self::node(next).key()) {
                found = next;
                next = Self::left(next);
            } else {
                next = Self::right(next);
            }
        }
        Cursor::at(found)
    }
}

impl<T, B, Tag> Default for Tree<T, B, Tag>
where
    T: TreeNode<Tag>,
{
    fn default() -> Self {
        Self::new()
    }
}

impl<T, B, Tag> Drop for Tree<T, B, Tag>
where
    T: TreeNode<Tag>,
{
    fn drop(&mut self) {
        self.clear();
    }
}

/// A position at a node of a [`Tree`], from which the tree can be walked.
pub struct Cursor<'a, T, B, Tag = ()>
where
    T: TreeNode<Tag>,
{
    /// A node linked into the tree, which stays so while the tree is
    /// borrowed, as removing needs `&mut`.
    node: *const T,
    _tree: PhantomData<&'a Tree<T, B, Tag>>,
}

impl<T, B, Tag> Clone for Cursor<'_, T, B, Tag>
where
    T: TreeNode<Tag>,
{
    fn clone(&self) -> Self {
        *self
    }
}

impl<T, B, Tag> Copy for Cursor<'_, T, B, Tag> where T: TreeNode<Tag> {}

impl<'a, T, B, Tag> Cursor<'a, T, B, Tag>
where
    T: TreeNode<Tag>,
{
    /// Returns the node.
    pub fn get(self) -> &'a T {
        Tree::<T, B, Tag>::node(self.node)
    }

    /// Returns the pointer the node was linked with, e.g. to insert a child
    /// with [`Tree::insert_child`] after the tree is no longer borrowed, or
    /// to free the node after it is removed.
    pub fn as_ptr(self) -> NonNull<T> {
        NonNull::new(self.node.cast_mut()).expect("cursors are at nodes")
    }

    pub fn parent(self) -> Option<Self> {
        Self::at(Tree::<T, B, Tag>::parent(self.node))
    }

    pub fn left(self) -> Option<Self> {
        Self::at(Tree::<T, B, Tag>::left(self.node))
    }

    pub fn right(self) -> Option<Self> {
        Self::at(Tree::<T, B, Tag>::right(self.node))
    }

    /// Returns a cursor at the next node in order.
    pub fn next(self) -> Option<Self> {
        if let Some(right) = self.right() {
            return Some(right.leftmost());
        }
        // Go up until coming from a left child.
        let mut cursor = self;
        loop {
            let parent = cursor.parent()?;
            if Tree::<T, B, Tag>::left(parent.node) == cursor.node {
                return Some(parent);
            }
            cursor = parent;
        }
    }

    /// Returns a cursor at the previous node in order.
    pub fn prev(self) -> Option<Self> {
        if let Some(left) = self.left() {
            return Some(left.rightmost());
        }
        // Go up until coming from a right child.
        let mut cursor = self;
        loop {
            let parent = cursor.parent()?;
            if Tree::<T, B, Tag>::right(parent.node) == cursor.node {
                return Some(parent);
            }
            cursor = parent;
        }
    }

    fn leftmost(mut self) -> Self {
        while let Some(left) = self.left() {
            self = left;
        }
        self
    }

    fn rightmost(mut self) -> Self {
        while let Some(right) = self.right() {
            self = right;
        }
        self
    }

    fn at(node: *const T) -> Option<Self> {
        (!node.is_null()).then_some(Self {
            node,
            _tree: PhantomData,
        })
    }
}

/// An iterator over the nodes of a [`Tree`], in order.
pub struct Iter<'a, T, B, Tag = ()>
where
    T: TreeNode<Tag>,
{
    next: Option<Cursor<'a, T, B, Tag>>,
}

impl<'a, T, B, Tag> Iterator for Iter<'a, T, B, Tag>
where
    T: TreeNode<Tag>,
{
    type Item = &'a T;

    fn next(&mut self) -> Option<&'a T> {
        let cursor = self.next?;
        self.next = cursor.next();
        Some(cursor.get())
    }
}
