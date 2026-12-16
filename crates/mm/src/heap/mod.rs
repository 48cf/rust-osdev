#[cfg(test)]
mod tests;

use core::{
    alloc::{AllocError, Allocator, Layout},
    ptr::NonNull,
};

use cpu::{Arch, Mmu};
use sync::IrqSpinlock;

use crate::{allocate_pages, direct_map, free_pages, physical_address};

/// The shift of the smallest slot size, 16 bytes.
const MIN_SHIFT: u32 = 4;
/// The shift of the largest slot size, 2 KiB. Larger blocks are whole pages.
const MAX_SHIFT: u32 = 11;
/// The number of slot sizes.
const CLASSES: usize = (MAX_SHIFT - MIN_SHIFT + 1) as usize;

/// An allocator of memory in the direct map.
///
/// Small blocks, up to 2 KiB, are slots of a power-of-two size, cut from
/// pages that are kept per size and never returned. Larger blocks are
/// blocks of pages from the page allocator. As the direct map covers it
/// already, the memory needs no mapping, and is physically contiguous.
///
/// It is used through [`HEAP`], and works once the page allocator does, see
/// [`crate::PAGE_ALLOCATOR_READY`]:
///
/// ```no_run
/// let value = Box::new_in(42, &mm::HEAP);
/// ```
pub struct Heap {
    classes: [IrqSpinlock<Class>; CLASSES],
}

/// The heap.
pub static HEAP: Heap = Heap::new();

impl Heap {
    const fn new() -> Self {
        Self {
            classes: [const { IrqSpinlock::new(Class::new()) }; CLASSES],
        }
    }

    /// Returns a slot of `class`.
    fn allocate_slot(&self, class: usize) -> Option<NonNull<u8>> {
        let size = Block::Slot(class).size();
        let mut class = self.classes[class].lock();
        if let Some(slot) = class.allocate() {
            return Some(slot);
        }
        let page = allocate_pages(0)?;
        // SAFETY: The page is RAM, which is now the class's for good.
        let page = NonNull::new(unsafe { direct_map::<u8>(page) })?;
        // SAFETY: See above, and pages are aligned to their size.
        unsafe { class.add_page(page, size) };
        class.allocate()
    }
}

/// SAFETY: A block belongs to one caller at a time: a slot leaves its free
/// list when it is allocated and only goes back when it is freed, and blocks
/// of pages come from the page allocator, which works the same way. A block
/// stays valid until it is freed, as slot pages are never returned. And it
/// is as large and as aligned as the layout, see `Block::new_for`.
unsafe impl Allocator for Heap {
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        let block = Block::new_for(layout);
        let pointer = match block {
            Block::Slot(class) => self.allocate_slot(class),
            Block::Pages(order) => allocate_pages(order).and_then(|address| {
                // SAFETY: The block is RAM, which is now the caller's.
                NonNull::new(unsafe { direct_map::<u8>(address) })
            }),
        };
        pointer
            .ok_or(AllocError)
            .map(|ptr| NonNull::slice_from_raw_parts(ptr, block.size()))
    }

    unsafe fn deallocate(&self, pointer: NonNull<u8>, layout: Layout) {
        // The caller passes the alignment that the block was allocated with,
        // and a size within the block, which gives the same block.
        match Block::new_for(layout) {
            // SAFETY: The block was allocated as a slot of this class, which
            // the caller no longer uses.
            Block::Slot(class) => unsafe { self.classes[class].lock().free(pointer) },
            // SAFETY: The block was allocated from the page allocator with
            // this order, is in the direct map, and is no longer used.
            Block::Pages(order) => unsafe {
                free_pages(physical_address(pointer.as_ptr()), order);
            },
        }
    }
}

/// Where a block for a layout comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Block {
    /// A slot of this class, of `16 << class` bytes.
    Slot(usize),
    /// A block of `2^order` pages.
    Pages(u32),
}

impl Block {
    /// Returns the block for `layout`.
    ///
    /// Blocks are aligned to their size: slots as they are cut from pages,
    /// and blocks of pages as the page allocator aligns them. So the block
    /// for the larger of the size and the alignment fits the layout, and
    /// layouts that only differ in size within a block map to the same block.
    fn new_for(layout: Layout) -> Self {
        let size = layout.size().max(layout.align());
        if size <= 1 << MAX_SHIFT {
            Self::Slot(slot_for(size))
        } else {
            Self::Pages(order_for(size))
        }
    }

    fn size(self) -> usize {
        match self {
            Self::Slot(class) => 1 << (MIN_SHIFT as usize + class),
            Self::Pages(order) => (Arch::PAGE_SIZE as usize) << order,
        }
    }
}

/// Returns the class of the smallest slot of at least `size` bytes.
fn slot_for(size: usize) -> usize {
    let shift = size.next_power_of_two().trailing_zeros().max(MIN_SHIFT);
    (shift - MIN_SHIFT) as usize
}

/// Returns the order of the smallest block of pages of at least `size`
/// bytes.
fn order_for(size: usize) -> u32 {
    // The size is at most `isize::MAX`, so the next power of two fits.
    size.div_ceil(Arch::PAGE_SIZE as usize)
        .next_power_of_two()
        .trailing_zeros()
}

/// The free slots of one size.
struct Class {
    /// The list of free slots, linked through [`FreeSlot::next`].
    free: *mut FreeSlot,
}

/// A free slot, which holds the next free slot.
struct FreeSlot {
    next: *mut FreeSlot,
}

/// SAFETY: The slots are only used by the class, which does so under the
/// heap's lock.
unsafe impl Send for Class {}

impl Class {
    const fn new() -> Self {
        Self {
            free: core::ptr::null_mut(),
        }
    }

    /// Returns a free slot, or `None` if there is none, see
    /// [`Self::add_page`].
    fn allocate(&mut self) -> Option<NonNull<u8>> {
        let slot = NonNull::new(self.free)?;
        // SAFETY: Free slots hold the next free slot.
        self.free = unsafe { slot.as_ref().next };
        Some(slot.cast())
    }

    /// # Safety
    ///
    /// The caller ensures that the slot was allocated from this class, and
    /// that it is not used afterwards, nor freed again.
    unsafe fn free(&mut self, pointer: NonNull<u8>) {
        let slot = pointer.cast::<FreeSlot>();
        // SAFETY: The slot is valid for writes, at least as large and
        // aligned as a free slot, and no longer used, ensured by the caller.
        unsafe { slot.write(FreeSlot { next: self.free }) };
        self.free = slot.as_ptr();
    }

    /// Cuts the page at `page` into free slots of `size` bytes.
    ///
    /// # Safety
    ///
    /// The caller ensures that the page is aligned to the page size, valid
    /// for reads and writes, and not used otherwise while the class and its
    /// slots are, and that `size` is a power of two of at least 16 bytes and
    /// at most a page.
    unsafe fn add_page(&mut self, page: NonNull<u8>, size: usize) {
        // Free the slots from the last, so that they are handed out in order.
        for offset in (0..Arch::PAGE_SIZE as usize).step_by(size).rev() {
            // SAFETY: The slot is in the page, and the caller ensures the
            // rest.
            unsafe { self.free(page.add(offset)) };
        }
    }
}

/// The global allocator of the kernel until the kernel heap exists, which
/// panics, so that code allocates from an allocator it names, such as
/// [`HEAP`]. Only on the kernel target, so that host builds keep the global
/// allocator of `std`.
#[cfg(target_os = "none")]
mod global {
    use core::alloc::{GlobalAlloc, Layout};

    struct NoGlobalAllocator;

    /// SAFETY: It never hands out memory.
    unsafe impl GlobalAlloc for NoGlobalAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            panic!("allocated {layout:?} from the global allocator, which does not exist yet");
        }

        unsafe fn dealloc(&self, _pointer: *mut u8, _layout: Layout) {
            unreachable!("the global allocator never hands out memory");
        }
    }

    #[global_allocator]
    static GLOBAL_ALLOCATOR: NoGlobalAllocator = NoGlobalAllocator;
}
