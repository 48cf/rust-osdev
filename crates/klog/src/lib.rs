#![no_std]

#[cfg(test)]
extern crate std;

mod macros;
mod shim;
#[cfg(test)]
mod tests;

pub mod ring;

pub use ring::{Cursor, MAX_LEN, Read, Record, Ring};

/// The most verbose [`Level`] that is logged, more verbose calls of the
/// logging macros are compiled out.
pub const MAX_LEVEL: Level = Level::Trace;

/// The ring that the logging macros write to, 64 KiB in size.
#[cfg(not(loom))]
pub static LOG: Ring<8192> = Ring::new();

/// Writes a record to [`LOG`], used by the logging macros.
///
/// Unlike the macros, this does not check [`MAX_LEVEL`].
#[cfg(not(loom))]
pub fn log(level: Level, args: core::fmt::Arguments<'_>) {
    // A dropped record is counted by the ring, there is nothing else to do.
    let _ = LOG.write(level, args);
}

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
