//! An AVL tree keeps the heights of every node's two subtrees within one of
//! each other. Every node stores its balance factor, the height of its right
//! subtree minus the height of its left one, which is -1, 0 or 1.
//!
//! This keeps the tree shallower than a red-black tree, at most about 1.44
//! times as deep as a perfect one, so lookups are a bit faster, while
//! removing may need a rotation on every level.
//!
//! Inserting or removing changes the height of one subtree by one. Walking up
//! from there, each parent's factor changes accordingly. If it ends up at 0
//! or ±1, the work either ends, or the parent's own height changed and the
//! walk goes on. If it ends up at ±2, a rotation fixes the parent's subtree.

use crate::tree::{Balance, Side, Tree, TreeNode, private::Sealed};

/// Keeps a [`Tree`] balanced as an AVL tree.
pub struct Avl;

impl Balance for Avl {}

type Ops<T, Tag> = Tree<T, Avl, Tag>;

/// Returns how much a subtree on `side` growing by one changes the factor.
fn sign(side: Side) -> i8 {
    match side {
        Side::Left => -1,
        Side::Right => 1,
    }
}

/// Rotates the subtree at `node`, whose `side` is two levels higher than the
/// other, so that it is balanced again. Returns the new top of the subtree,
/// and whether its height went down by one; otherwise it stayed the same.
fn rotate<T, Tag>(tree: &mut Ops<T, Tag>, node: *const T, side: Side) -> (*const T, bool)
where
    T: TreeNode<Tag>,
{
    let child = Ops::<T, Tag>::child(node, side);
    // How the child leans, towards `side` if positive.
    let lean = Ops::<T, Tag>::balance(child) * sign(side);

    if lean >= 0 {
        // The child's outer subtree is the highest one, so rotating the
        // child up moves that subtree up a level:
        //
        //     node               child
        //     /  \               /   \
        //    a   child   ->    node  outer
        //        /   \         /  \
        //     inner  outer    a  inner
        tree.rotate(node, side.other());
        if lean == 0 {
            // The inner subtree was as high as the outer one, so the node
            // now leans its way, the child the other way, and the height
            // stays the same. Only happens when removing.
            Ops::<T, Tag>::set_balance(node, sign(side));
            Ops::<T, Tag>::set_balance(child, -sign(side));
            return (child, false);
        }
        Ops::<T, Tag>::set_balance(node, 0);
        Ops::<T, Tag>::set_balance(child, 0);
        return (child, true);
    }

    // The child's inner subtree is the highest one, which a single rotation
    // would only move to the other side. So rotate the inner node up twice,
    // and split its subtrees between the node and the child:
    //
    //     node                inner
    //     /  \               /     \
    //    a   child   ->    node    child
    //        /   \         /  \    /   \
    //     inner   b       a   l   r     b
    //     /   \
    //    l     r
    let inner = Ops::<T, Tag>::child(child, side.other());
    let inner_lean = Ops::<T, Tag>::balance(inner) * sign(side);
    tree.rotate(child, side);
    tree.rotate(node, side.other());
    // Whichever of `l` and `r` was lower leaves its new parent leaning away
    // from it.
    Ops::<T, Tag>::set_balance(node, if inner_lean > 0 { -sign(side) } else { 0 });
    Ops::<T, Tag>::set_balance(child, if inner_lean < 0 { sign(side) } else { 0 });
    Ops::<T, Tag>::set_balance(inner, 0);
    (inner, true)
}

impl Sealed for Avl {
    const NEW: i8 = 0;

    fn after_insert<T, Tag>(tree: &mut Tree<T, Self, Tag>, node: *const T)
    where
        T: TreeNode<Tag>,
    {
        // The new leaf made the subtree it is in one higher. Walk up while
        // that is the case.
        let mut node = node;
        loop {
            let parent = Ops::<T, Tag>::parent(node);
            if parent.is_null() {
                return;
            }
            let side = Ops::<T, Tag>::side_of(node);
            let balance = Ops::<T, Tag>::balance(parent) + sign(side);
            if balance == 0 {
                // The lower side caught up, so the parent's height is the
                // same as before.
                Ops::<T, Tag>::set_balance(parent, 0);
                return;
            }
            if balance.abs() == 1 {
                // The parent was balanced and now leans to the higher side,
                // so it is one higher too.
                Ops::<T, Tag>::set_balance(parent, balance);
                node = parent;
                continue;
            }
            // The higher side got higher still. The rotation brings the
            // subtree back to its height before the insert, which ends it.
            rotate(tree, parent, side);
            return;
        }
    }

    fn after_remove<T, Tag>(
        tree: &mut Tree<T, Self, Tag>,
        parent: *const T,
        side: Side,
        _removed: i8,
    ) where
        T: TreeNode<Tag>,
    {
        // The subtree on `side` of the parent got one lower. Walk up while
        // that makes the parent's subtree lower too.
        let (mut parent, mut side) = (parent, side);
        while !parent.is_null() {
            let balance = Ops::<T, Tag>::balance(parent) - sign(side);
            let top = if balance.abs() == 1 {
                // The parent was balanced, and still has its height on the
                // other side.
                Ops::<T, Tag>::set_balance(parent, balance);
                return;
            } else if balance == 0 {
                // The higher side came down, so the parent is one lower.
                Ops::<T, Tag>::set_balance(parent, 0);
                parent
            } else {
                // The lower side got lower still, so rotate the other side
                // down. That may or may not make the subtree lower.
                let (top, lower) = rotate(tree, parent, side.other());
                if !lower {
                    return;
                }
                top
            };
            parent = Ops::<T, Tag>::parent(top);
            side = Ops::<T, Tag>::side_of(top);
        }
    }
}
