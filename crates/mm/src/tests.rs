use std::boxed::Box;

use base::PhysicalAddress;

use crate::{direct_map, physical_address};

#[test]
fn physical_addresses_are_host_addresses_on_the_host() {
    let value = Box::into_raw(Box::new(42u64));
    // SAFETY: The direct map covers all of memory on the host.
    let address = unsafe { physical_address(value) };
    assert_eq!(address, PhysicalAddress::new(value.addr() as u64));

    // The direct map recreates the pointer from the address alone.
    value.expose_provenance();
    // SAFETY: The address is that of the box, which is alive.
    let mapped = unsafe { direct_map::<u64>(address) };
    assert_eq!(mapped, value);
    // SAFETY: The box is alive, and its provenance was exposed.
    assert_eq!(unsafe { mapped.read() }, 42);

    // SAFETY: The box was leaked above.
    drop(unsafe { Box::from_raw(value) });
}
