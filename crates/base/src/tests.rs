use core::mem::size_of;
use std::format;

use crate::{
    Errno, PhysicalAddress, Result, VirtualAddress,
    units::{Bytes, Hertz},
};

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

#[test]
fn sizes_use_binary_units() {
    assert_eq!(format!("{}", Bytes(0)), "0 B");
    assert_eq!(format!("{}", Bytes(1023)), "1023 B");
    assert_eq!(format!("{}", Bytes(1024)), "1 KiB");
    assert_eq!(format!("{}", Bytes(1536)), "1.5 KiB");
    assert_eq!(format!("{}", Bytes(2 << 30)), "2 GiB");
    assert_eq!(format!("{}", Bytes(u64::MAX)), "16 EiB");
}

#[test]
fn frequencies_use_decimal_units() {
    assert_eq!(format!("{}", Hertz(999)), "999 Hz");
    assert_eq!(format!("{}", Hertz(1_193_182)), "1.19 MHz");
    assert_eq!(format!("{}", Hertz(3_417_645_000)), "3.42 GHz");
}

#[test]
fn units_round_to_the_nearest_value() {
    assert_eq!(format!("{}", Hertz(1_005)), "1.01 kHz");
    assert_eq!(format!("{}", Hertz(1_004)), "1 kHz");
    // Rounding up reaches the next unit.
    assert_eq!(format!("{}", Hertz(999_999)), "1 MHz");
    assert_eq!(format!("{}", Bytes((1 << 20) - 1)), "1 MiB");
}

#[test]
fn units_follow_the_format() {
    assert_eq!(format!("{:.3}", Hertz(3_417_645_000)), "3.418 GHz");
    assert_eq!(format!("{:.0}", Bytes(1536)), "2 KiB");
    assert_eq!(format!("{:.2}", Bytes(1024)), "1.00 KiB");
    assert_eq!(format!("{:>9}|", Bytes(1536)), "  1.5 KiB|");
    assert_eq!(format!("{:<9}|", Hertz(5)), "5 Hz     |");
    assert_eq!(format!("{:*^8}", Hertz(5)), "**5 Hz**");
    // One byte less than 16 EiB, with at most 18 decimals.
    assert_eq!(
        format!("{:.30}", Bytes(u64::MAX)),
        "15.999999999999999999 EiB"
    );
}

#[test]
fn physical_addresses_are_aligned() {
    let address = PhysicalAddress::new(0x1234);
    assert!(!address.is_aligned(0x1000));
    assert!(address.is_aligned(4));
    assert_eq!(address.align_down(0x1000), PhysicalAddress::new(0x1000));
    assert_eq!(address.align_up(0x1000), PhysicalAddress::new(0x2000));
    assert_eq!(address.align_up(4), address);
    assert_eq!(
        PhysicalAddress::new(0).align_up(0x1000),
        PhysicalAddress::new(0)
    );
}

#[test]
#[should_panic = "overflowed"]
fn aligning_up_past_the_end_panics() {
    PhysicalAddress::new(u64::MAX).align_up(0x1000);
}

#[test]
#[should_panic = "not a power of two"]
fn alignments_must_be_powers_of_two() {
    PhysicalAddress::new(0x1000).align_down(0x3000);
}

#[test]
fn physical_addresses_are_offset() {
    let address = PhysicalAddress::new(0x1000);
    assert_eq!(address + 0x234, PhysicalAddress::new(0x1234));
    assert_eq!(address - 0x1000, PhysicalAddress::new(0));
    assert_eq!(PhysicalAddress::new(0x3000) - address, 0x2000);
}

#[test]
#[should_panic = "overflowed"]
fn offsetting_below_zero_panics() {
    let _ = PhysicalAddress::new(0x1000) - 0x2000;
}

#[test]
fn physical_addresses_are_shown_in_hex() {
    let address = PhysicalAddress::new(0xfee0_0000);
    assert_eq!(format!("{address}"), "0xfee00000");
    assert_eq!(format!("{address:?}"), "PhysicalAddress(0xfee00000)");
}

#[test]
fn virtual_addresses_are_aligned_and_offset() {
    let address = VirtualAddress::new(0xffff_8000_0000_1234);
    assert!(!address.is_aligned(0x1000));
    assert_eq!(
        address.align_down(0x1000),
        VirtualAddress::new(0xffff_8000_0000_1000)
    );
    assert_eq!(
        address.align_up(0x1000),
        VirtualAddress::new(0xffff_8000_0000_2000)
    );
    assert_eq!(address + 0x10, VirtualAddress::new(0xffff_8000_0000_1244));
    assert_eq!(address - VirtualAddress::new(0xffff_8000_0000_0000), 0x1234);
}

#[test]
#[should_panic = "overflowed"]
fn virtual_addresses_overflow() {
    let _ = VirtualAddress::new(usize::MAX) + 1;
}

#[test]
fn virtual_addresses_are_shown_in_hex() {
    let address = VirtualAddress::new(0xffff_8000_0000_0000);
    assert_eq!(format!("{address}"), "0xffff800000000000");
    assert_eq!(format!("{address:?}"), "VirtualAddress(0xffff800000000000)");
}
