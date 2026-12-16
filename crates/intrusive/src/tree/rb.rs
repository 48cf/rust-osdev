//! A red-black tree keeps every node red or black, with these rules:
//!
//! - Missing children, i.e. null pointers, count as black.
//! - A red node has no red child.
//! - Every path from a node down to a missing child passes the same number
//!   of black nodes, its black height.
//! - The root is black, so that a red node always has a parent. This is not
//!   needed for balance, as a red root could always turn black.
//!
//! So if only the black nodes are counted, the tree is perfectly balanced.
//! And as red nodes cannot follow each other, at most every other node on a
//! path is red, so no path is more than twice as long as another.
//!
//! Inserting and removing first see whether a color can fix the rules where
//! the tree changed. If not, they either fix them with a rotation, which
//! ends the work, or push the problem up the tree, where they try again.

use crate::tree::{Balance, Side, Tree, TreeNode, private::Sealed};

/// The balance of a red node.
const RED: i8 = 0;
/// The balance of a black node.
const BLACK: i8 = 1;

/// Keeps a [`Tree`] balanced as a red-black tree.
pub struct RedBlack;

impl Balance for RedBlack {}

type Ops<T, Tag> = Tree<T, RedBlack, Tag>;

/// Returns whether `node`, which may be null, is red, as missing children
/// count as black.
fn is_red<T: TreeNode<Tag>, Tag>(node: *const T) -> bool {
    !node.is_null() && Ops::<T, Tag>::balance(node) == RED
}

impl Sealed for RedBlack {
    const NEW: i8 = RED;

    fn after_insert<T, Tag>(tree: &mut Tree<T, Self, Tag>, node: *const T)
    where
        T: TreeNode<Tag>,
    {
        // The new node is a leaf, with two missing, black children:
        //
        //       parent
        //      /      \
        //   sibling   node
        //             /  \
        //         black  black
        //
        // As a black node, it would add a black to its paths, but not to its
        // sibling's. As a red node, the black heights stay the same, so it is
        // red, which only breaks a rule if its parent is red too. That is
        // the problem to fix, which may move up from the node to an ancestor.
        let mut node = node;
        loop {
            let mut parent = Ops::<T, Tag>::parent(node);
            if parent.is_null() {
                // The root can turn black, which adds a black to all paths.
                Ops::<T, Tag>::set_balance(node, BLACK);
                return;
            }
            if !is_red::<T, Tag>(parent) {
                // A red node under a black one breaks no rule.
                return;
            }

            // Turning the parent black would add a black to its paths only,
            // so the fix has to involve the grandparent. There is one, as the
            // root is always black, and it is black, as the parent is red.
            let grandparent = Ops::<T, Tag>::parent(parent);
            let side = Ops::<T, Tag>::side_of(parent);
            let uncle = Ops::<T, Tag>::child(grandparent, side.other());
            if is_red::<T, Tag>(uncle) {
                // Move the grandparent's black down to both its children,
                // which keeps the black heights, so that the parent is black.
                // Now the grandparent is red, which may break the rule with
                // its own parent, so try again there.
                Ops::<T, Tag>::set_balance(parent, BLACK);
                Ops::<T, Tag>::set_balance(uncle, BLACK);
                Ops::<T, Tag>::set_balance(grandparent, RED);
                node = grandparent;
                continue;
            }

            // The uncle is black, so a color alone cannot fix this. Instead,
            // rotate so that the red pair hangs off the grandparent's side.
            if Ops::<T, Tag>::side_of(node) != side {
                // Rotate the node up into the parent's place, so that both
                // reds are on the same side.
                tree.rotate(parent, side);
                parent = node;
            }
            // Rotate the parent up into the grandparent's place, and swap
            // their colors: the black parent then has two red children, and
            // the paths through it pass the same number of blacks as before.
            Ops::<T, Tag>::set_balance(parent, BLACK);
            Ops::<T, Tag>::set_balance(grandparent, RED);
            tree.rotate(grandparent, side.other());
            return;
        }
    }

    fn after_remove<T, Tag>(
        tree: &mut Tree<T, Self, Tag>,
        parent: *const T,
        side: Side,
        removed: i8,
    ) where
        T: TreeNode<Tag>,
    {
        // Removing a red node keeps the black heights, and cannot put two red
        // nodes together, so it breaks no rule.
        if removed == RED {
            return;
        }

        // Removing a black node took a black away from the paths through the
        // removed place, so they pass one black less than the others. That
        // is the problem to fix, which may move up from the place to an
        // ancestor. If the node now in that place is red, it can turn black,
        // which adds the missing black back. Otherwise, the sibling's subtree
        // has to give up a black too, or lend a node to make up for it.
        let (mut parent, mut side) = (parent, side);
        let mut node = if parent.is_null() {
            tree.root
        } else {
            Ops::<T, Tag>::child(parent, side)
        };
        while !parent.is_null() && !is_red::<T, Tag>(node) {
            // The sibling's paths pass at least one black more than the
            // node's, so the sibling exists.
            let mut sibling = Ops::<T, Tag>::child(parent, side.other());
            if is_red::<T, Tag>(sibling) {
                // Rotate the red sibling up and swap its color with the
                // parent's, which keeps the black heights, so that the node
                // has a black sibling instead.
                Ops::<T, Tag>::set_balance(sibling, BLACK);
                Ops::<T, Tag>::set_balance(parent, RED);
                tree.rotate(parent, side);
                sibling = Ops::<T, Tag>::child(parent, side.other());
            }

            let near = Ops::<T, Tag>::child(sibling, side);
            let far = Ops::<T, Tag>::child(sibling, side.other());
            if !is_red::<T, Tag>(near) && !is_red::<T, Tag>(far) {
                // The black sibling with no red children can turn red, which
                // takes a black from its paths too. Now all paths through the
                // parent are a black short, so try again there, where a red
                // parent simply turns black.
                Ops::<T, Tag>::set_balance(sibling, RED);
                node = parent;
                parent = Ops::<T, Tag>::parent(node);
                side = Ops::<T, Tag>::side_of(node);
                continue;
            }

            if !is_red::<T, Tag>(far) {
                // Rotate the red near child up into the sibling's place and
                // swap their colors, so that the sibling's far child is red.
                Ops::<T, Tag>::set_balance(near, BLACK);
                Ops::<T, Tag>::set_balance(sibling, RED);
                tree.rotate(sibling, side.other());
                sibling = Ops::<T, Tag>::child(parent, side.other());
            }
            // Rotate the sibling up into the parent's place, with the
            // parent's color. The parent comes down black on the node's side,
            // which adds the missing black, and the red far child turns black
            // to keep the sibling's side as it was.
            Ops::<T, Tag>::set_balance(sibling, Ops::<T, Tag>::balance(parent));
            Ops::<T, Tag>::set_balance(parent, BLACK);
            Ops::<T, Tag>::set_balance(Ops::<T, Tag>::child(sibling, side.other()), BLACK);
            tree.rotate(parent, side);
            return;
        }
        if !node.is_null() {
            Ops::<T, Tag>::set_balance(node, BLACK);
        }
    }
}
