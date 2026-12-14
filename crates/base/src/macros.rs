/// Asserts a condition at compile time, taking the same arguments as
/// [`assert!`].
///
/// ```
/// base::static_assert!(u32::BITS == 32);
/// base::static_assert!(size_of::<u64>() == 8, "a u64 is 8 bytes");
/// ```
///
/// ```compile_fail
/// base::static_assert!(u32::BITS == 64);
/// ```
#[macro_export]
macro_rules! static_assert {
    ($($arg:tt)+) => {
        const _: () = ::core::assert!($($arg)+);
    };
}

/// Asserts at compile time that a type implements all of the given traits.
///
/// ```
/// base::assert_impl!(u32: Copy, Send, Sync);
/// base::assert_impl!(str: Send);
/// ```
///
/// ```compile_fail
/// base::assert_impl!(core::cell::Cell<u8>: Copy, Sync);
/// ```
#[macro_export]
macro_rules! assert_impl {
    ($type:ty: $($trait:path),+ $(,)?) => {
        const _: () = {
            const fn assert_impl<T: ?Sized $(+ $trait)+>() {}
            assert_impl::<$type>();
        };
    };
}
