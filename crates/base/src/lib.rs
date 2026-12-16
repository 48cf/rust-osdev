#![no_std]
#![feature(formatting_options)]

#[cfg(test)]
extern crate std;

mod macros;
#[cfg(test)]
mod tests;

pub mod address;
pub mod errno;
pub mod units;
pub use address::{PhysicalAddress, VirtualAddress};
pub use errno::{Errno, Result};
