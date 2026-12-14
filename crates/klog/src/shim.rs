#[cfg(not(loom))]
pub(crate) use core::sync::atomic::{AtomicU64, fence};
#[cfg(loom)]
pub(crate) use loom::sync::atomic::{AtomicU64, fence};

/// Declares a `const fn` that is not `const` under `cfg(loom)`,
/// as [`loom`] atomics cannot be created in a const context.
///
/// [`loom`]: https://docs.rs/loom
macro_rules! const_fn {
    ($(#[$attr:meta])* $vis:vis const fn $($rest:tt)*) => {
        #[cfg(not(loom))]
        $(#[$attr])* $vis const fn $($rest)*

        #[cfg(loom)]
        $(#[$attr])* $vis fn $($rest)*
    };
}

pub(crate) use const_fn;
