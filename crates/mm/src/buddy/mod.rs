//! A buddy allocator that tracks free blocks in binary trees.
//!
//! It hands out blocks of `2^order` pages, each aligned to its size. Pages
//! are only numbers here, counted from 0, not addresses. Two blocks of the
//! same order that together make up an aligned block of the next order are
//! buddies, and merge again once both are free.
//!
//! The pages are grouped into roots of a fixed order. Each root has a tree
//! with one node for every block it can hand out. For a root of order 2,
//! i.e. 4 pages, the nodes are:
//!
//! ```text
//!             1            pages 0..4          (order 2)
//!       2           3      pages 0..2 and 2..4 (order 1)
//!    4     5     6     7   pages 0, 1, 2 and 3 (order 0)
//! ```

#[cfg(test)]
mod tests;

use core::{mem::MaybeUninit, ops::Range};

/// The largest order of a root, so that the number of nodes of a root,
/// `2^(order + 1)`, fits into a `usize`.
pub const MAX_ORDER: u32 = usize::BITS - 2;

/// A node of a [`BuddyTree`]: the order of the largest free block in its
/// subtree, if there is one.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Node(
    /// The order, or -1 for no free block.
    i8,
);

impl Node {
    /// A node with no free block in its subtree.
    const NONE: Self = Self(-1);

    /// A node whose subtree's largest free block has order `order`.
    const fn free(order: u32) -> Self {
        Self(order as i8)
    }

    /// Returns whether the subtree has a free block of at least `order`.
    fn fits(self, order: u32) -> bool {
        self >= Self::free(order)
    }

    /// Returns the node of order `order` with the children `left` and
    /// `right`: its own order if both subtrees are entirely free, otherwise
    /// the larger of their values.
    fn combine(left: Self, right: Self, order: u32) -> Self {
        let half = Self::free(order - 1);
        match (left, right) {
            (left, right) if left == half && right == half => Self::free(order),
            (left, right) => left.max(right),
        }
    }
}

base::static_assert!(MAX_ORDER <= i8::MAX as u32);

/// The binary trees of a buddy allocator.
pub struct BuddyTree<'a> {
    /// The nodes of the roots, one root after another - see [`Root`].
    nodes: &'a mut [Node],
    /// The order of each root.
    order: u32,
}

impl<'a> BuddyTree<'a> {
    /// Returns the number of nodes that `roots` roots of order `order` need.
    pub const fn nodes(roots: usize, order: u32) -> usize {
        assert!(order <= MAX_ORDER, "the order is too large");
        roots << (order + 1)
    }

    /// Sets up the trees in `nodes` for as many roots of order `order` as
    /// `nodes` holds. Everything is marked allocated except for the pages in
    /// `free`, e.g. the pages before and after a region.
    ///
    /// # Panics
    ///
    /// Panics if `nodes` does not hold a whole number of roots, see
    /// [`Self::nodes`].
    pub fn new(nodes: &'a mut [MaybeUninit<Node>], order: u32, free: Range<usize>) -> Self {
        let len = Self::nodes(1, order);
        assert!(
            nodes.len().is_multiple_of(len),
            "the nodes do not hold a whole number of roots"
        );

        for (index, root) in nodes.chunks_exact_mut(len).enumerate() {
            let first = index << order;
            Root::init(
                root,
                order,
                free.start.saturating_sub(first)..free.end.saturating_sub(first),
            );
        }
        Self {
            // SAFETY: `Root::init` wrote all nodes of each root.
            nodes: unsafe { nodes.assume_init_mut() },
            order,
        }
    }

    /// Returns the order of the roots.
    pub fn order(&self) -> u32 {
        self.order
    }

    /// Returns the number of pages the trees cover, free or not.
    pub fn pages(&self) -> usize {
        self.roots() << self.order
    }

    /// Returns the number of roots.
    fn roots(&self) -> usize {
        self.nodes.len() / Self::nodes(1, self.order)
    }

    fn root(&mut self, index: usize) -> Root<'_> {
        let len = Self::nodes(1, self.order);
        Root {
            nodes: &mut self.nodes[index * len..(index + 1) * len],
            order: self.order,
        }
    }

    /// Allocates a block of `2^order` pages and returns its first page.
    ///
    /// Takes the lowest block that fits, so that allocations stay together
    /// and large blocks stay free.
    pub fn allocate(&mut self, order: u32) -> Option<usize> {
        if order > self.order {
            return None;
        }
        (0..self.roots()).find_map(|index| {
            let offset = self.root(index).allocate(order)?;
            Some(index << self.order | offset)
        })
    }

    /// Frees the block of `2^order` pages starting at `page`, merging it with
    /// its free buddies.
    ///
    /// # Panics
    ///
    /// Panics if the block is out of range or misaligned, or was not
    /// allocated with this order, e.g. if it is freed twice. Freeing pages
    /// that were not in `free` initially is not detected, as they look
    /// allocated.
    pub fn free(&mut self, page: usize, order: u32) {
        assert!(order <= self.order, "the order is too large");
        assert!(
            page.is_multiple_of(1 << order),
            "the block is not aligned to its size"
        );
        assert!(page < self.pages(), "the block is out of range");

        let offset = page & ((1 << self.order) - 1);
        self.root(page >> self.order).free(offset, order);
    }
}

/// The tree of a single root. Offsets in it count pages from the root's
/// first page.
struct Root<'a> {
    /// The `2^(order + 1)` nodes, indexed from 1 like a binary heap, so that
    /// the children of node `n` are `2n` and `2n + 1`. Node 0 is unused.
    nodes: &'a mut [Node],
    /// The order of the root, i.e. of node 1.
    order: u32,
}

impl Root<'_> {
    /// Returns the order of the block at `node`, from its depth.
    fn order_of(&self, node: usize) -> u32 {
        self.order - node.ilog2()
    }

    /// Returns the node of the block of order `order` at `offset`.
    fn node_of(&self, offset: usize, order: u32) -> usize {
        (1 << (self.order - order)) + (offset >> order)
    }

    /// Returns the offset of the block at `node`.
    fn offset_of(&self, node: usize) -> usize {
        let order = self.order_of(node);
        (node - (1 << (self.order - order))) << order
    }

    /// Writes all nodes of a root of order `order`, with the pages in `free`
    /// free and all others allocated.
    fn init(nodes: &mut [MaybeUninit<Node>], order: u32, free: Range<usize>) {
        let leaves = 1 << order;
        for (page, leaf) in nodes[leaves..].iter_mut().enumerate() {
            leaf.write(if free.contains(&page) {
                Node::free(0)
            } else {
                Node::NONE
            });
        }
        for node in (1..leaves).rev() {
            // SAFETY: The children were written before, as they come after
            // the node and the loop goes backwards from the leaves.
            let (left, right) = unsafe {
                (
                    nodes[2 * node].assume_init(),
                    nodes[2 * node + 1].assume_init(),
                )
            };
            nodes[node].write(Node::combine(left, right, order - node.ilog2()));
        }
        nodes[0].write(Node::NONE);
    }

    /// Allocates a block of `2^order` pages and returns its offset.
    fn allocate(&mut self, order: u32) -> Option<usize> {
        if !self.nodes[1].fits(order) {
            return None;
        }

        // Go to the left child if its subtree has a free block of the
        // order, and otherwise to the right one, whose subtree then has one.
        let mut node = 1;
        while self.order_of(node) > order {
            node *= 2;
            if !self.nodes[node].fits(order) {
                node += 1;
            }
        }
        debug_assert_eq!(self.nodes[node], Node::free(order), "the node is not free");

        self.nodes[node] = Node::NONE;
        self.update_ancestors(node);
        Some(self.offset_of(node))
    }

    /// Frees the block of `2^order` pages at `offset`, see
    /// [`BuddyTree::free`].
    fn free(&mut self, offset: usize, order: u32) {
        let node = self.node_of(offset, order);
        assert!(
            self.is_allocated(node),
            "the block was not allocated with this order"
        );

        self.nodes[node] = Node::free(order);
        self.update_ancestors(node);
    }

    /// Returns whether the block at `node` was allocated as a whole, rather
    /// than being free, partly allocated, or part of a larger allocation.
    fn is_allocated(&self, node: usize) -> bool {
        // Its node says that nothing in its subtree is free, but its
        // children, if any, still hold their values from when it was free.
        let order = self.order_of(node);
        self.nodes[node] == Node::NONE && (order == 0 || self.combine(node) == Node::free(order))
    }

    /// Returns the value of `node` from its children, see [`Node::combine`].
    fn combine(&self, node: usize) -> Node {
        Node::combine(
            self.nodes[2 * node],
            self.nodes[2 * node + 1],
            self.order_of(node),
        )
    }

    /// Updates the nodes above `node` after it changed.
    fn update_ancestors(&mut self, mut node: usize) {
        while node > 1 {
            node /= 2;
            let value = self.combine(node);
            if self.nodes[node] == value {
                // The nodes further up only depend on this one, so they
                // stay the same too.
                break;
            }
            self.nodes[node] = value;
        }
    }
}
