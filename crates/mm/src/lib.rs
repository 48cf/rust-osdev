#![no_std]

#[cfg(test)]
extern crate std;

mod direct_map;
#[cfg(test)]
mod tests;

pub mod buddy;
mod pages;

pub use direct_map::{direct_map, physical_address, set_direct_map};
pub use pages::{
    PAGE_ALLOCATOR_READY, PageCounts, add_region, allocate_pages, free_pages, page_counts,
};
