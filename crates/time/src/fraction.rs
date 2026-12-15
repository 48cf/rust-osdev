use core::{marker::PhantomData, ops::Mul};

/// The direction in which a [`Fraction`] rounds, either [`Down`] or [`Up`].
pub trait Rounding: private::Sealed {
    #[doc(hidden)]
    const UP: bool;
}

/// Rounds down, so that results are lower bounds, e.g. when reading a
/// clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Down {}

/// Rounds up, so that results are upper bounds, e.g. when converting a
/// deadline into ticks, so that a timer does not fire early.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Up {}

impl Rounding for Down {
    const UP: bool = false;
}

impl Rounding for Up {
    const UP: bool = true;
}

mod private {
    pub trait Sealed {}
    impl Sealed for super::Down {}
    impl Sealed for super::Up {}
}

/// A positive fraction `factor / 2^shift`, for converting between ticks and
/// nanoseconds without a division.
///
/// The factor keeps 63 significant bits, and both the factor and
/// [multiplications](Mul) round towards `R`, so the results are bounds on
/// the exact ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Fraction<R: Rounding> {
    factor: u64,
    shift: u32,
    rounding: PhantomData<R>,
}

impl<R: Rounding> Fraction<R> {
    /// Returns the fraction `num / denom`, e.g. `Fraction::new(1_000_000_000,
    /// hz)` for the duration of a tick in nanoseconds.
    ///
    /// # Panics
    ///
    /// Panics if `num` or `denom` is 0.
    pub const fn new(num: u64, denom: u64) -> Self {
        assert!(num != 0 && denom != 0, "fractions must be positive");
        Self::scaled(num, 0, denom)
    }

    /// Returns the fraction `factor / 2^shift`, e.g. one given by a
    /// hypervisor. The caller rounds it towards `R`.
    ///
    /// # Panics
    ///
    /// Panics if `factor` is 0 or `shift` is 128 or more.
    pub const fn from_parts(factor: u64, shift: u32) -> Self {
        assert!(factor != 0, "fractions must be positive");
        assert!(shift < u128::BITS, "the shift is too large");

        Self {
            factor,
            shift,
            rounding: PhantomData,
        }
    }

    pub const fn factor(self) -> u64 {
        self.factor
    }

    pub const fn shift(self) -> u32 {
        self.shift
    }

    /// Returns `num * 2^exp / denom` rounded towards `R`.
    ///
    /// Both `num` and `denom` are not 0.
    const fn scaled(num: u64, exp: u32, denom: u64) -> Self {
        // Scales the numerator such that the quotient has 63 or 64 bits:
        // It has at least `(63 + num_bits - 1) - denom_bits = 62` bits, and
        // less than `(63 + num_bits) - (denom_bits - 1) = 64`.
        // `num_bits - denom_bits` is at least -63, so the scale is not
        // negative, and the numerator stays below `2^127`.
        let mut scale = 63 + num.leading_zeros() - denom.leading_zeros();
        // Values of `2^63` and more have fewer bits after the point, so that
        // the shift is not negative.
        if scale < exp {
            scale = exp;
            assert!(
                num.leading_zeros() + u128::BITS - u64::BITS > exp,
                "the fraction is too large"
            );
        }
        let scaled = (num as u128) << scale;
        let factor = scaled / denom as u128;
        assert!(factor <= u64::MAX as u128, "the fraction is too large");
        let mut factor = factor as u64;
        // The factor is `value * 2^(scale - exp)`.
        let mut shift = scale - exp;
        if R::UP && !scaled.is_multiple_of(denom as u128) {
            factor = match factor.checked_add(1) {
                Some(factor) => factor,
                // Exactly `2^64`.
                None => {
                    assert!(shift > 0, "the fraction is too large");
                    shift -= 1;
                    1 << 63
                }
            };
        }
        Self::from_parts(factor, shift)
    }
}

impl Fraction<Down> {
    /// Returns the reciprocal, rounded up, such that
    /// `self * (self.reciprocal() * x) >= x` for all `x` that do not
    /// saturate.
    ///
    /// Converts e.g. a tick duration into a frequency for arming timers,
    /// which must not fire before their deadline.
    ///
    /// # Panics
    ///
    /// Panics if the reciprocal would be `2^64` or more.
    pub const fn reciprocal(self) -> Fraction<Up> {
        Fraction::scaled(1, self.shift, self.factor)
    }
}

/// Multiplies with the fraction, rounding towards `R` and saturating at
/// [`u64::MAX`].
///
/// Saturation does not happen when converting ticks since boot into
/// nanoseconds, as the kernel is not up for `2^64` nanoseconds, but timers
/// should check whether they have actually expired.
impl<R: Rounding> Mul<u64> for Fraction<R> {
    type Output = u64;

    fn mul(self, rhs: u64) -> u64 {
        let product = u128::from(self.factor) * u128::from(rhs);
        let mut quotient = product >> self.shift;
        if R::UP && product & ((1 << self.shift) - 1) != 0 {
            quotient += 1;
        }
        u64::try_from(quotient).unwrap_or(u64::MAX)
    }
}
