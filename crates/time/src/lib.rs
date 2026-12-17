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
#[cfg(not(loom))]
mod timer;

pub use core::time::Duration;

#[cfg(not(loom))]
pub use clock::{Clock, current, now, register};
pub use fraction::{Down, Fraction, Rounding, Up};
pub use instant::Instant;
pub use source::ClockSource;
#[cfg(not(loom))]
pub use timer::{
    Timer, TimerSource, arm, disarm, expired, register_timer, set_expiry_handler, timer,
};
