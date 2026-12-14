#![no_std]

#[cfg(test)]
extern crate std;

mod macros;
#[cfg(test)]
mod tests;

pub mod errno;
pub use errno::{Errno, Result};
