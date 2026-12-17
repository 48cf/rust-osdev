#![no_std]

#[cfg(test)]
extern crate std;

mod buddy;
mod direct_map;
mod heap;
mod mapping;
mod page_table;
mod pages;
mod shootdown;
#[cfg(test)]
mod tests;
mod virtual_allocator;

pub use direct_map::{direct_map, physical_address, set_direct_map};
pub use heap::{HEAP, Heap};
pub use mapping::Mapping;
pub use page_table::{MapError, PageTable, kernel_tables, set_kernel_tables};
pub use pages::{PageCounts, add_region, allocate_pages, free_pages, page_counts};
pub use shootdown::shootdown;
pub use virtual_allocator::VirtualAllocator;

/// Reached once the RAM known at boot is added to the page allocator, so
/// that [`allocate_pages`] can succeed.
pub static PAGE_ALLOCATOR_READY: init::Stage = init::Stage::new("mm.page-allocator-ready");

/// Reached once the kernel runs on its own page tables.
pub static KERNEL_TABLES_READY: init::Stage = init::Stage::new("mm.kernel-tables-ready");

/// Reached once [`Mapping`]s can be created and dropped, as the kernel's page
/// tables and the range they are placed in are set up, and other CPUs handle
/// [shootdowns](shootdown).
pub static MAPPINGS_READY: init::Stage = init::Stage::new("mm.mappings-ready");
