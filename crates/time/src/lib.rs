#![no_std]

#[cfg(test)]
extern crate std;

#[cfg(not(loom))]
mod clock;
mod fraction;
mod instant;
mod source;
#[cfg(all(test, not(loom)))]
mod tests;

pub use core::time::Duration;

#[cfg(not(loom))]
pub use clock::{Clock, current, now, register};
pub use fraction::{Down, Fraction, Rounding, Up};
pub use instant::Instant;
pub use source::ClockSource;
