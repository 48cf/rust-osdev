//! Primitives that are swapped for their [`loom`] counterparts under
//! `cfg(loom)`, so that the model checker can see them.
//!
//! [`loom`]: https://docs.rs/loom

#[cfg(not(loom))]
pub(crate) use core::{
    hint::spin_loop,
    sync::atomic::{AtomicBool, AtomicU8},
};
#[cfg(loom)]
pub(crate) use loom::{
    hint::spin_loop,
    sync::atomic::{AtomicBool, AtomicU8},
};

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
