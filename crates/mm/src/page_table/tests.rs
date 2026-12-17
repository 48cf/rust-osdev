use std::{
    alloc::{Layout, alloc},
    sync::Once,
};

use base::{PhysicalAddress, VirtualAddress};
use cpu::{Caching, PageFlags};

use crate::{
    add_region,
    page_table::{MapError, PageTable},
};

const KIB: usize = 1024;
const MIB: usize = 1024 * KIB;
const GIB: usize = 1024 * MIB;

/// Gives the page allocator host memory for page tables, once for all
/// tests, as the direct map is the identity on the host.
fn setup() {
    static SETUP: Once = Once::new();
    SETUP.call_once(|| {
        let size = 16 * MIB;
        // SAFETY: The size is not zero.
        let memory = unsafe { alloc(Layout::from_size_align(size, 4 * MIB).unwrap()) };
        assert!(!memory.is_null());
        // The direct map recreates pointers from addresses.
        memory.expose_provenance();
        let start = PhysicalAddress::new(memory.addr() as u64);
        // SAFETY: The memory is leaked to the page allocator for good.
        assert!(unsafe { add_region(start..start + size as u64) });
    });
}

#[test]
fn nothing_is_mapped_at_first() {
    setup();
    for levels in 3..=5 {
        let table = PageTable::new(levels).unwrap();
        assert_eq!(table.levels(), levels);
        assert_eq!(table.translate(VirtualAddress::new(0)), None);
        assert_eq!(table.translate(VirtualAddress::new(0x1234_5000)), None);
    }
}

#[test]
fn pages_are_translated_with_their_offset() {
    setup();
    for levels in 3..=5 {
        let mut table = PageTable::new(levels).unwrap();
        // SAFETY: The tables are not in use.
        unsafe {
            table.map(
                VirtualAddress::new(0x4000_3000),
                PhysicalAddress::new(0x7000),
                0,
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Default,
            )
        }
        .unwrap();

        assert_eq!(
            table.translate(VirtualAddress::new(0x4000_3abc)),
            Some((
                PhysicalAddress::new(0x7abc),
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Default
            ))
        );
        assert_eq!(table.translate(VirtualAddress::new(0x4000_4000)), None);
        assert_eq!(table.translate(VirtualAddress::new(0x4000_2fff)), None);
    }
}

#[test]
fn neighbouring_pages_share_tables() {
    setup();
    let mut table = PageTable::new(4).unwrap();
    for page in 0..600 {
        let offset = page * 4 * KIB;
        // SAFETY: The tables are not in use.
        unsafe {
            table.map(
                VirtualAddress::new(GIB + offset),
                PhysicalAddress::new(offset as u64),
                0,
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Default,
            )
        }
        .unwrap();
    }
    for page in 0..600 {
        let offset = page * 4 * KIB;
        assert_eq!(
            table.translate(VirtualAddress::new(GIB + offset + 8)),
            Some((
                PhysicalAddress::new(offset as u64 + 8),
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Default
            ))
        );
    }
}

#[test]
fn flags_are_kept() {
    setup();
    let mut table = PageTable::new(4).unwrap();
    let flags = PageFlags::EXECUTABLE | PageFlags::USER | PageFlags::GLOBAL;
    // SAFETY: The tables are not in use.
    unsafe {
        table.map(
            VirtualAddress::new(0x1000),
            PhysicalAddress::new(0x2000),
            0,
            flags,
            Caching::Uncached,
        )
    }
    .unwrap();
    assert_eq!(
        table.translate(VirtualAddress::new(0x1000)),
        Some((PhysicalAddress::new(0x2000), flags, Caching::Uncached))
    );
}

#[test]
fn huge_pages_cover_their_block() {
    setup();
    let mut table = PageTable::new(4).unwrap();
    // SAFETY: The tables are not in use.
    unsafe {
        table
            .map(
                VirtualAddress::new(2 * MIB),
                PhysicalAddress::new(4 * MIB as u64),
                1,
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Default,
            )
            .unwrap();
        table
            .map(
                VirtualAddress::new(GIB),
                PhysicalAddress::new(GIB as u64),
                2,
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Default,
            )
            .unwrap();
    }
    assert_eq!(
        table.translate(VirtualAddress::new(3 * MIB + 5)),
        Some((
            PhysicalAddress::new(5 * MIB as u64 + 5),
            PageFlags::READABLE | PageFlags::WRITABLE,
            Caching::Default
        ))
    );
    assert_eq!(
        table.translate(VirtualAddress::new(GIB + 123 * MIB)),
        Some((
            PhysicalAddress::new((GIB + 123 * MIB) as u64),
            PageFlags::READABLE | PageFlags::WRITABLE,
            Caching::Default
        ))
    );
}

#[test]
fn higher_half_addresses_are_mapped() {
    setup();
    for (levels, base) in [(4, 0xffff_8000_0000_0000), (5, 0xff00_0000_0000_0000)] {
        let mut table = PageTable::new(levels).unwrap();
        let last = usize::MAX & !0xfff;
        // SAFETY: The tables are not in use.
        unsafe {
            table
                .map(
                    VirtualAddress::new(base),
                    PhysicalAddress::new(0x1000),
                    0,
                    PageFlags::READABLE | PageFlags::WRITABLE,
                    Caching::Default,
                )
                .unwrap();
            table
                .map(
                    VirtualAddress::new(last),
                    PhysicalAddress::new(0x2000),
                    0,
                    PageFlags::READABLE | PageFlags::WRITABLE,
                    Caching::Default,
                )
                .unwrap();
        }
        assert_eq!(
            table.translate(VirtualAddress::new(base)),
            Some((
                PhysicalAddress::new(0x1000),
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Default
            ))
        );
        assert_eq!(
            table.translate(VirtualAddress::new(last)),
            Some((
                PhysicalAddress::new(0x2000),
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Default
            ))
        );
        // The lower half has its own tables.
        assert_eq!(table.translate(VirtualAddress::new(0)), None);
    }
}

#[test]
fn invalid_mappings_fail() {
    setup();
    let mut table = PageTable::new(4).unwrap();
    // SAFETY: The tables are not in use.
    unsafe {
        assert_eq!(
            table.map(
                VirtualAddress::new(0x0000_8000_0000_0000),
                PhysicalAddress::new(0),
                0,
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Default
            ),
            Err(MapError::InvalidAddress)
        );
        assert_eq!(
            table.map(
                VirtualAddress::new(0x1800),
                PhysicalAddress::new(0),
                0,
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Default
            ),
            Err(MapError::UnalignedAddress)
        );
        assert_eq!(
            table.map(
                VirtualAddress::new(2 * MIB),
                PhysicalAddress::new(MIB as u64),
                1,
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Default
            ),
            Err(MapError::UnalignedAddress)
        );
        // The host model has no leaves at level 3.
        assert_eq!(
            table.map(
                VirtualAddress::new(0),
                PhysicalAddress::new(0),
                3,
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Default
            ),
            Err(MapError::UnsupportedLevel)
        );
        assert_eq!(
            table.map(
                VirtualAddress::new(0),
                PhysicalAddress::new(0),
                4,
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Default
            ),
            Err(MapError::UnsupportedLevel)
        );
    }
}

#[test]
fn mapped_addresses_are_not_mapped_again() {
    setup();
    let mut table = PageTable::new(4).unwrap();
    // SAFETY: The tables are not in use.
    unsafe {
        table
            .map(
                VirtualAddress::new(0x5000),
                PhysicalAddress::new(0x1000),
                0,
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Default,
            )
            .unwrap();
        assert_eq!(
            table.map(
                VirtualAddress::new(0x5000),
                PhysicalAddress::new(0x2000),
                0,
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Default
            ),
            Err(MapError::AlreadyMapped)
        );

        table
            .map(
                VirtualAddress::new(2 * MIB),
                PhysicalAddress::new(0),
                1,
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Default,
            )
            .unwrap();
        assert_eq!(
            table.map(
                VirtualAddress::new(2 * MIB + 0x1000),
                PhysicalAddress::new(0),
                0,
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Default
            ),
            Err(MapError::BlockedByLeaf)
        );
    }
    assert_eq!(
        table.translate(VirtualAddress::new(0x5000)),
        Some((
            PhysicalAddress::new(0x1000),
            PageFlags::READABLE | PageFlags::WRITABLE,
            Caching::Default
        ))
    );
}

#[test]
fn unmapped_addresses_are_gone() {
    setup();
    let mut table = PageTable::new(4).unwrap();
    // SAFETY: The tables are not in use.
    unsafe {
        table
            .map(
                VirtualAddress::new(0x5000),
                PhysicalAddress::new(0x1000),
                0,
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Default,
            )
            .unwrap();
        table
            .map(
                VirtualAddress::new(0x6000),
                PhysicalAddress::new(0x2000),
                0,
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Default,
            )
            .unwrap();
        table
            .map(
                VirtualAddress::new(2 * MIB),
                PhysicalAddress::new(0),
                1,
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Default,
            )
            .unwrap();

        assert_eq!(
            table.unmap(VirtualAddress::new(0x5000)),
            Some((PhysicalAddress::new(0x1000), 0))
        );
        assert_eq!(table.unmap(VirtualAddress::new(0x5000)), None);
        assert_eq!(
            table.unmap(VirtualAddress::new(2 * MIB)),
            Some((PhysicalAddress::new(0), 1))
        );
        assert_eq!(
            table.unmap(VirtualAddress::new(0x0000_8000_0000_0000)),
            None
        );
    }
    assert_eq!(table.translate(VirtualAddress::new(0x5000)), None);
    assert_eq!(table.translate(VirtualAddress::new(2 * MIB)), None);
    assert_eq!(
        table.translate(VirtualAddress::new(0x6000)),
        Some((
            PhysicalAddress::new(0x2000),
            PageFlags::READABLE | PageFlags::WRITABLE,
            Caching::Default
        ))
    );

    // The address can be mapped again.
    // SAFETY: The tables are not in use.
    unsafe {
        table.map(
            VirtualAddress::new(0x5000),
            PhysicalAddress::new(0x3000),
            0,
            PageFlags::READABLE | PageFlags::WRITABLE,
            Caching::Default,
        )
    }
    .unwrap();
    assert_eq!(
        table.translate(VirtualAddress::new(0x5000)),
        Some((
            PhysicalAddress::new(0x3000),
            PageFlags::READABLE | PageFlags::WRITABLE,
            Caching::Default
        ))
    );
}

#[test]
#[should_panic = "inside a larger leaf"]
fn unmapping_inside_a_huge_page_panics() {
    setup();
    let mut table = PageTable::new(4).unwrap();
    // SAFETY: The tables are not in use.
    unsafe {
        table
            .map(
                VirtualAddress::new(2 * MIB),
                PhysicalAddress::new(0),
                1,
                PageFlags::READABLE | PageFlags::WRITABLE,
                Caching::Default,
            )
            .unwrap();
        table.unmap(VirtualAddress::new(2 * MIB + 0x1000));
    }
}

#[test]
fn existing_tables_can_be_used() {
    setup();
    let mut table = PageTable::new(4).unwrap();
    // SAFETY: The tables are not in use.
    unsafe {
        table.map(
            VirtualAddress::new(0x1000),
            PhysicalAddress::new(0x2000),
            0,
            PageFlags::READABLE | PageFlags::WRITABLE,
            Caching::Default,
        )
    }
    .unwrap();

    // SAFETY: The tables are valid, and the other one is no longer used.
    let other = unsafe { PageTable::from_root(table.root(), 4) };
    assert_eq!(
        other.translate(VirtualAddress::new(0x1000)),
        Some((
            PhysicalAddress::new(0x2000),
            PageFlags::READABLE | PageFlags::WRITABLE,
            Caching::Default
        ))
    );
}

#[test]
fn ranges_use_the_largest_leaves_that_fit() {
    setup();
    let mut table = PageTable::new(4).unwrap();
    let flags = PageFlags::READABLE | PageFlags::WRITABLE;
    let start = GIB - 4 * KIB;
    // SAFETY: The tables are not in use.
    unsafe {
        table.map_range(
            VirtualAddress::new(start),
            PhysicalAddress::new(start as u64),
            4 * KIB + GIB + 2 * MIB + 4 * KIB,
            flags,
            Caching::Default,
        )
    }
    .unwrap();

    assert_eq!(
        table.translate(VirtualAddress::new(GIB + 123 * MIB)),
        Some((
            PhysicalAddress::new((GIB + 123 * MIB) as u64),
            flags,
            Caching::Default
        ))
    );
    for (address, level) in [(start, 0), (GIB, 2), (2 * GIB, 1), (2 * GIB + 2 * MIB, 0)] {
        // SAFETY: The tables are not in use.
        let unmapped = unsafe { table.unmap(VirtualAddress::new(address)) };
        assert_eq!(
            unmapped,
            Some((PhysicalAddress::new(address as u64), level)),
            "{address:#x}"
        );
    }
    assert_eq!(
        table.translate(VirtualAddress::new(2 * GIB + 2 * MIB + 4 * KIB)),
        None
    );
}

#[test]
fn ranges_use_pages_if_the_addresses_disagree() {
    setup();
    let mut table = PageTable::new(4).unwrap();
    let flags = PageFlags::READABLE;
    // SAFETY: The tables are not in use.
    unsafe {
        table.map_range(
            VirtualAddress::new(2 * MIB),
            PhysicalAddress::new((2 * MIB + 4 * KIB) as u64),
            2 * MIB,
            flags,
            Caching::Default,
        )
    }
    .unwrap();

    for page in [0, 1, 511] {
        let address = 2 * MIB + page * 4 * KIB;
        // SAFETY: The tables are not in use.
        let unmapped = unsafe { table.unmap(VirtualAddress::new(address)) };
        assert_eq!(
            unmapped,
            Some((PhysicalAddress::new((address + 4 * KIB) as u64), 0))
        );
    }
}

#[test]
fn ranges_must_be_aligned_to_pages() {
    setup();
    let mut table = PageTable::new(4).unwrap();
    let flags = PageFlags::READABLE;
    for (address, target, size) in [
        (0x1800, 0x2000, 0x1000),
        (0x1000, 0x2800, 0x1000),
        (0x1000, 0x2000, 0x1800),
    ] {
        // SAFETY: The tables are not in use.
        let result = unsafe {
            table.map_range(
                VirtualAddress::new(address),
                PhysicalAddress::new(target),
                size,
                flags,
                Caching::Default,
            )
        };
        assert_eq!(result, Err(MapError::UnalignedAddress));
    }
    assert_eq!(table.translate(VirtualAddress::new(0x1000)), None);
}

#[test]
fn unmapping_a_range_removes_all_its_leaves() {
    setup();
    let mut table = PageTable::new(4).unwrap();
    let flags = PageFlags::READABLE | PageFlags::WRITABLE;
    // SAFETY: The tables are not in use.
    unsafe {
        table.map_range(
            VirtualAddress::new(2 * MIB - 4 * KIB),
            PhysicalAddress::new((2 * MIB - 4 * KIB) as u64),
            4 * KIB + 2 * MIB + 4 * KIB,
            flags,
            Caching::Default,
        )
    }
    .unwrap();
    // A neighbour outside the range stays.
    // SAFETY: The tables are not in use.
    unsafe {
        table.map(
            VirtualAddress::new(4 * MIB + 4 * KIB),
            PhysicalAddress::new(0x1000),
            0,
            flags,
            Caching::Default,
        )
    }
    .unwrap();

    // The range starts with a hole, which is skipped.
    // SAFETY: The tables are not in use.
    unsafe {
        table.unmap_range(
            VirtualAddress::new(2 * MIB - 8 * KIB),
            4 * KIB + 4 * KIB + 2 * MIB + 4 * KIB,
        )
    };
    for address in [2 * MIB - 4 * KIB, 2 * MIB, 3 * MIB, 4 * MIB] {
        assert_eq!(
            table.translate(VirtualAddress::new(address)),
            None,
            "{address:#x}"
        );
    }
    assert_eq!(
        table.translate(VirtualAddress::new(4 * MIB + 4 * KIB)),
        Some((PhysicalAddress::new(0x1000), flags, Caching::Default))
    );
}

#[test]
#[should_panic = "crosses the end of the range"]
fn unmapping_a_range_that_ends_inside_a_huge_page_panics() {
    setup();
    let mut table = PageTable::new(4).unwrap();
    // SAFETY: The tables are not in use.
    unsafe {
        table
            .map(
                VirtualAddress::new(2 * MIB),
                PhysicalAddress::new(0),
                1,
                PageFlags::READABLE,
                Caching::Default,
            )
            .unwrap();
        table.unmap_range(VirtualAddress::new(2 * MIB), MIB);
    }
}
