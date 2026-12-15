use core::{
    fmt::{Debug, Display, Formatter},
    ops::{Add, Sub},
};

/// An address in physical memory, which the kernel cannot dereference
/// directly, but only through a mapping.
///
/// A `u64` rather than a `usize`, as physical addresses can be wider than
/// virtual ones, e.g. on 32-bit CPUs with PAE.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PhysicalAddress(u64);

impl PhysicalAddress {
    pub const fn new(address: u64) -> Self {
        Self(address)
    }

    pub const fn get(self) -> u64 {
        self.0
    }

    /// Returns whether the address is a multiple of `align`, which must be a
    /// power of two.
    pub const fn is_aligned(self, align: u64) -> bool {
        assert!(
            align.is_power_of_two(),
            "the alignment is not a power of two"
        );
        self.0 & (align - 1) == 0
    }

    /// Returns the address rounded down to a multiple of `align`, which must
    /// be a power of two.
    pub const fn align_down(self, align: u64) -> Self {
        assert!(
            align.is_power_of_two(),
            "the alignment is not a power of two"
        );
        Self(self.0 & !(align - 1))
    }

    /// Returns the address rounded up to a multiple of `align`, which must be
    /// a power of two.
    ///
    /// # Panics
    ///
    /// Panics if the result does not fit into a `u64`.
    pub const fn align_up(self, align: u64) -> Self {
        assert!(
            align.is_power_of_two(),
            "the alignment is not a power of two"
        );
        match self.0.checked_add(align - 1) {
            Some(address) => Self(address & !(align - 1)),
            None => panic!("the address overflowed"),
        }
    }
}

/// Offsets the address by a number of bytes.
///
/// # Panics
///
/// Panics if the result does not fit into a `u64`.
impl Add<u64> for PhysicalAddress {
    type Output = Self;

    fn add(self, bytes: u64) -> Self {
        Self(self.0.checked_add(bytes).expect("the address overflowed"))
    }
}

/// Offsets the address back by a number of bytes.
///
/// # Panics
///
/// Panics if the result is below 0.
impl Sub<u64> for PhysicalAddress {
    type Output = Self;

    fn sub(self, bytes: u64) -> Self {
        Self(self.0.checked_sub(bytes).expect("the address overflowed"))
    }
}

/// Returns the number of bytes between two addresses.
///
/// # Panics
///
/// Panics if `other` is above `self`.
impl Sub for PhysicalAddress {
    type Output = u64;

    fn sub(self, other: Self) -> u64 {
        self.0.checked_sub(other.0).expect("the address overflowed")
    }
}

impl Debug for PhysicalAddress {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        write!(f, "PhysicalAddress({:#x})", self.0)
    }
}

impl Display for PhysicalAddress {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        write!(f, "{:#x}", self.0)
    }
}
