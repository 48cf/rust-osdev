#![no_std]

#[cfg(test)]
extern crate std;

mod shim;
#[cfg(test)]
mod tests;

pub mod ring;

pub use ring::{Cursor, MAX_LEN, Read, Record, Ring};

/// The severity of a log [`Record`], from most to least severe.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl Level {
    const ALL: [Self; 5] = [
        Self::Error,
        Self::Warn,
        Self::Info,
        Self::Debug,
        Self::Trace,
    ];

    /// Decodes a level stored as its discriminant,
    /// unknown ones become [`Self::Error`].
    fn from_bits(bits: u8) -> Self {
        Self::ALL.get(bits as usize).copied().unwrap_or(Self::Error)
    }
}
