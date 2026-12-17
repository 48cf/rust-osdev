#![no_std]

#[cfg(test)]
extern crate std;

mod buddy;
mod direct_map;
mod heap;
mod page_table;
mod pages;
#[cfg(test)]
mod tests;
mod virtual_allocator;

pub use direct_map::{direct_map, physical_address, set_direct_map};
pub use heap::{HEAP, Heap};
pub use page_table::{KERNEL_TABLES_READY, MapError, PageTable};
pub use pages::{
    PAGE_ALLOCATOR_READY, PageCounts, add_region, allocate_pages, free_pages, page_counts,
};
pub use virtual_allocator::VirtualAllocator;
