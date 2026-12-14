#![no_std]

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests;

pub mod errno;
pub use errno::{Errno, Result};
