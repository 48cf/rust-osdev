#![no_std]

#[cfg(test)]
extern crate std;

mod direct_map;
#[cfg(test)]
mod tests;

pub mod buddy;

pub use direct_map::{direct_map, physical_address, set_direct_map};
