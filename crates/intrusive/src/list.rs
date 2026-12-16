use core::{cell::Cell, marker::PhantomData, ptr::NonNull};

/// Links embedded in a node, so that it can be part of a [`List`].
///
/// A node needs one [`Links`] for every list it can be part of
/// at the same time, see [`Node`].
pub struct Links<T> {
    prev: Cell<*const T>,
    next: Cell<*const T>,
    linked: Cell<bool>,
}

impl<T> Links<T> {
    pub const fn new() -> Self {
        Self {
            prev: Cell::new(core::ptr::null()),
            next: Cell::new(core::ptr::null()),
            linked: Cell::new(false),
        }
    }
}

impl<T> Default for Links<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Drop for Links<T> {
    fn drop(&mut self) {
        // A node dropped while linked leaves a dangling pointer in its list.
        debug_assert!(!self.linked.get(), "node dropped while linked");
    }
}

/// A type that can be part of a [`List`].
///
/// `Tag` selects which [`Links`] a list uses, so that a type can be part of
/// several lists at the same time by implementing this trait once per tag,
/// each returning different links:
///
/// ```
/// use intrusive::{Links, List, Node};
///
/// struct RunQueue;
/// struct WaitQueue;
///
/// struct Thread {
///     run_links: Links<Thread>,
///     wait_links: Links<Thread>,
/// }
///
/// unsafe impl Node<RunQueue> for Thread {
///     fn links(&self) -> &Links<Self> {
///         &self.run_links
///     }
/// }
///
/// unsafe impl Node<WaitQueue> for Thread {
///     fn links(&self) -> &Links<Self> {
///         &self.wait_links
///     }
/// }
///
/// let ready = List::<Thread, RunQueue>::new();
/// let waiting = List::<Thread, WaitQueue>::new();
/// ```
///
/// # Safety
///
/// The implementor ensures that [`Self::links`] always returns the same
/// links of the node, and that these links are not returned for any other
/// tag, nor used in any other way. Otherwise, a node linked into a list with
/// one tag could be unlinked through a list with another tag.
pub unsafe trait Node<Tag = ()>: Sized {
    /// Returns the links used by lists with this tag.
    fn links(&self) -> &Links<Self>;
}

/// An intrusive doubly-linked list.
///
/// The list does not own its nodes, it only links them through their
/// [`Links`], so it never allocates. Every node must stay alive, in place and
/// not mutably borrowed while it is linked, which is required by
/// [`Self::push_back`] and [`Self::push_front`]. Dropping the list unlinks
/// all of its nodes.
pub struct List<T, Tag = ()>
where
    T: Node<Tag>,
{
    head: *const T,
    tail: *const T,
    _tag: PhantomData<fn() -> Tag>,
}

impl<T, Tag> List<T, Tag>
where
    T: Node<Tag>,
{
    pub const fn new() -> Self {
        Self {
            head: core::ptr::null(),
            tail: core::ptr::null(),
            _tag: PhantomData,
        }
    }

    /// Returns whether the list has no nodes.
    pub fn is_empty(&self) -> bool {
        self.head.is_null()
    }

    /// Returns the first node.
    pub fn front(&self) -> Option<NonNull<T>> {
        NonNull::new(self.head.cast_mut())
    }

    /// Returns the last node.
    pub fn back(&self) -> Option<NonNull<T>> {
        NonNull::new(self.tail.cast_mut())
    }

    /// Returns an iterator over the nodes, from front to back.
    pub fn iter(&self) -> Iter<'_, T, Tag> {
        Iter {
            next: self.head,
            _list: PhantomData,
        }
    }

    /// Appends the node to the back of the list.
    ///
    /// # Panics
    ///
    /// Panics if the node is already linked into a list with this tag.
    ///
    /// # Safety
    ///
    /// The caller ensures that the node stays alive, in place and not
    /// mutably borrowed until it is unlinked from this list. The list keeps
    /// the pointer, and hands it back, e.g. from [`Self::pop_front`].
    pub unsafe fn push_back(&mut self, node: NonNull<T>) {
        // SAFETY: The node is alive, ensured by the caller.
        let links = T::links(unsafe { node.as_ref() });
        let node = node.as_ptr().cast_const();
        assert!(!links.linked.replace(true), "node is already linked");

        links.prev.set(self.tail);
        links.next.set(core::ptr::null());

        if self.tail.is_null() {
            self.head = node;
        } else {
            // SAFETY: Linked nodes are alive.
            unsafe { T::links(&*self.tail).next.set(node) };
        }
        self.tail = node;
    }

    /// Prepends the node to the front of the list.
    ///
    /// # Panics
    ///
    /// Panics if the node is already linked into a list with this tag.
    ///
    /// # Safety
    ///
    /// The caller ensures that the node stays alive, in place and not
    /// mutably borrowed until it is unlinked from this list. The list keeps
    /// the pointer, and hands it back, e.g. from [`Self::pop_front`].
    pub unsafe fn push_front(&mut self, node: NonNull<T>) {
        // SAFETY: The node is alive, ensured by the caller.
        let links = T::links(unsafe { node.as_ref() });
        let node = node.as_ptr().cast_const();
        assert!(!links.linked.replace(true), "node is already linked");

        links.prev.set(core::ptr::null());
        links.next.set(self.head);

        if self.head.is_null() {
            self.tail = node;
        } else {
            // SAFETY: Linked nodes are alive.
            unsafe { T::links(&*self.head).prev.set(node) };
        }
        self.head = node;
    }

    /// Unlinks the node, returns whether it was linked.
    ///
    /// # Safety
    ///
    /// The caller ensures that the node is not linked into
    /// another list with this tag.
    pub unsafe fn unlink(&mut self, node: &T) -> bool {
        let links = T::links(node);
        if !links.linked.replace(false) {
            return false;
        }

        let prev = links.prev.replace(core::ptr::null());
        let next = links.next.replace(core::ptr::null());

        // SAFETY: The node is linked into this list, ensured by the caller,
        // so its neighbors are nodes of this list, which are alive.
        unsafe {
            if prev.is_null() {
                self.head = next;
            } else {
                T::links(&*prev).next.set(next);
            }

            if next.is_null() {
                self.tail = prev;
            } else {
                T::links(&*next).prev.set(prev);
            }
        }
        true
    }

    /// Unlinks and returns the first node.
    pub fn pop_front(&mut self) -> Option<NonNull<T>> {
        let head = self.front()?;
        // SAFETY: The head is alive and linked into this list.
        unsafe { self.unlink(head.as_ref()) };
        Some(head)
    }

    /// Unlinks and returns the last node.
    pub fn pop_back(&mut self) -> Option<NonNull<T>> {
        let tail = self.back()?;
        // SAFETY: The tail is alive and linked into this list.
        unsafe { self.unlink(tail.as_ref()) };
        Some(tail)
    }
}

/// An iterator over the nodes of a [`List`].
pub struct Iter<'a, T, Tag = ()>
where
    T: Node<Tag>,
{
    next: *const T,
    _list: PhantomData<&'a List<T, Tag>>,
}

impl<'a, T, Tag> Iterator for Iter<'a, T, Tag>
where
    T: Node<Tag>,
{
    type Item = &'a T;

    fn next(&mut self) -> Option<&'a T> {
        // SAFETY: Linked nodes are alive and not mutably borrowed, and they
        // stay linked while the list is borrowed, as unlinking needs `&mut`.
        let node = unsafe { self.next.as_ref()? };
        self.next = T::links(node).next.get();
        Some(node)
    }
}

impl<T, Tag> Default for List<T, Tag>
where
    T: Node<Tag>,
{
    fn default() -> Self {
        Self::new()
    }
}

impl<T, Tag> Drop for List<T, Tag>
where
    T: Node<Tag>,
{
    fn drop(&mut self) {
        while self.pop_front().is_some() {}
    }
}
