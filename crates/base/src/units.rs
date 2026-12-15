use core::fmt::{Display, Formatter, Write};

/// A size in bytes, displayed in binary units, e.g. `1.5 KiB`.
///
/// See [`Hertz`] for how the value is rounded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Bytes(pub u64);

/// A frequency in hertz, displayed in decimal units, e.g. `3.42 GHz`.
///
/// The value is shown in the largest unit it reaches, rounded to the nearest
/// value with as many decimals as the precision, e.g. `{:.3}`. Without one,
/// up to two decimals are shown, without trailing zeros. Width and alignment
/// apply to the whole text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hertz(pub u64);

impl Display for Bytes {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        scaled(
            f,
            self.0,
            1024,
            &["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"],
        )
    }
}

impl Display for Hertz {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        scaled(
            f,
            self.0,
            1000,
            &["Hz", "kHz", "MHz", "GHz", "THz", "PHz", "EHz"],
        )
    }
}

/// The most decimals shown, so that `value * 10^decimals` fits into a
/// [`u128`].
const MAX_DECIMALS: usize = 18;

/// Displays `value` in the largest of `units` it reaches, each being `base`
/// times the previous one.
fn scaled(f: &mut Formatter<'_>, value: u64, base: u64, units: &[&str]) -> core::fmt::Result {
    let decimals = f.precision().unwrap_or(2).min(MAX_DECIMALS);
    let shift = 10u128.pow(decimals as u32);

    let mut unit = 0;
    let mut divisor = 1u128;
    while unit + 1 < units.len() && u128::from(value) >= divisor * u128::from(base) {
        unit += 1;
        divisor *= u128::from(base);
    }
    let mut rounded = round(value, divisor, shift);
    // Rounding up may reach the next unit, e.g. `1023.999 KiB` is `1 MiB`.
    if unit + 1 < units.len() && rounded >= u128::from(base) * shift {
        unit += 1;
        divisor *= u128::from(base);
        rounded = round(value, divisor, shift);
    }

    let (integer, mut fraction) = (rounded / shift, rounded % shift);
    let mut digits = decimals;
    if f.precision().is_none() {
        while digits > 0 && fraction % 10 == 0 {
            fraction /= 10;
            digits -= 1;
        }
    }

    let mut text = Buffer::new();
    write!(text, "{integer}")?;
    if digits > 0 {
        write!(text, ".{fraction:0digits$}")?;
    }
    write!(text, " {}", units[unit])?;

    // Unlike for numbers, the precision of a string is its maximum length,
    // so it is cleared for padding.
    let mut options = f.options();
    options.precision(None);
    f.with_options(options).pad(text.as_str())
}

/// Returns `value / divisor * shift`, rounded to the nearest integer.
fn round(value: u64, divisor: u128, shift: u128) -> u128 {
    (u128::from(value) * shift + divisor / 2) / divisor
}

/// Holds formatted text, so that it can be padded as a whole.
struct Buffer {
    bytes: [u8; 64],
    len: usize,
}

impl Buffer {
    fn new() -> Self {
        Self {
            bytes: [0; 64],
            len: 0,
        }
    }

    fn as_str(&self) -> &str {
        // Only `str`s are written.
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or_default()
    }
}

impl Write for Buffer {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let end = self.len + s.len();
        self.bytes
            .get_mut(self.len..end)
            .ok_or(core::fmt::Error)?
            .copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}
