use core::mem::size_of;
use std::format;

use crate::{Errno, Result};

#[test]
fn numbers_match_linux() {
    assert_eq!(Errno::EPERM.get(), 1);
    assert_eq!(Errno::ENOMEM.get(), 12);
    assert_eq!(Errno::ENOSYS.get(), 38);
    assert_eq!(Errno::EOPNOTSUPP.get(), 95);
}

#[test]
fn aliases() {
    assert_eq!(Errno::EWOULDBLOCK, Errno::EAGAIN);
    assert_eq!(Errno::EDEADLOCK, Errno::EDEADLK);
    assert_eq!(Errno::ENOTSUP, Errno::EOPNOTSUPP);
    assert_eq!(Errno::EWOULDBLOCK.name(), "EAGAIN");
}

#[test]
fn new_only_accepts_known_numbers() {
    assert_eq!(Errno::new(0), None);
    assert_eq!(Errno::new(12), Some(Errno::ENOMEM));
    assert_eq!(Errno::new(41), None);
    assert_eq!(Errno::new(1000), None);
}

#[test]
fn formatting() {
    assert_eq!(format!("{}", Errno::ENOENT), "ENOENT");
    assert_eq!(format!("{:?}", Errno::EWOULDBLOCK), "EAGAIN");
}

#[test]
fn results_stay_small() {
    assert_eq!(size_of::<Errno>(), 1);
    assert_eq!(size_of::<Result>(), 1);
    assert_eq!(size_of::<Result<u16>>(), 4);
}

// Fails to compile if the macros are broken.
crate::static_assert!(Errno::ENOMEM.get() == 12);
crate::static_assert!(size_of::<Errno>() == 1, "errors fit into a byte");
crate::assert_impl!(Errno: Copy, Send, Sync, core::fmt::Display);
crate::assert_impl!(Result<u32>: Copy);
