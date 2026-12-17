use core::cell::Cell;

#[cfg(loom)]
use loom::thread_local;
#[cfg(not(loom))]
use std::thread_local;

use base::{PhysicalAddress, VirtualAddress};

use crate::{Caching, Cpu, LocalValue, Mmu, PageFlags, PageTableEntry};

// The loom version of the macro does not accept a `const` initializer.
thread_local! {
    /// Whether the current thread pretends to have interrupts enabled.
    #[allow(clippy::missing_const_for_thread_local)]
    static INTERRUPTS_ENABLED: Cell<bool> = Cell::new(true);

    /// The local offset of the current thread, which acts as a CPU.
    #[allow(clippy::missing_const_for_thread_local)]
    static LOCAL_OFFSET: Cell<usize> = Cell::new(0);
}

pub struct Arch;

/// The bits of the physical address, above the flags.
const ADDRESS: u64 = !0xfff;

const VALID: u32 = 0;
const LEAF: u32 = 1;
const READABLE: u32 = 2;
const WRITABLE: u32 = 3;
const EXECUTABLE: u32 = 4;
const USER: u32 = 5;
const GLOBAL: u32 = 6;
const WRITE_COMBINING: u32 = 7;
const UNCACHED: u32 = 8;

/// A simple page table format, so that tests of code that is generic over
/// page tables have one to run on.
///
/// Every entry has a valid bit, and leaves a leaf bit, so that they can be
/// at any level. The address is in the bits above the flags.
impl Mmu for Arch {
    const PAGE_SHIFT: u32 = 12;
    const LEVEL_SHIFT: u32 = 9;

    fn num_levels() -> u32 {
        4
    }

    fn leaf_allowed(level: u32) -> bool {
        level <= 2
    }

    /// Addresses are valid if their bits above those that the page tables
    /// translate are copies of the highest translated bit.
    fn is_valid(address: VirtualAddress, levels: u32) -> bool {
        let unused = u64::BITS - (Self::PAGE_SHIFT + levels * Self::LEVEL_SHIFT);
        let address = address.get() as i64;
        (address << unused) >> unused == address
    }

    fn decode(entry: u64, _level: u32) -> PageTableEntry {
        if !entry.bit(VALID) {
            return PageTableEntry::Empty;
        }
        let address = PhysicalAddress::new(entry & ADDRESS);
        if !entry.bit(LEAF) {
            return PageTableEntry::Table(address);
        }
        let mut flags = PageFlags::empty();
        flags.set(PageFlags::READABLE, entry.bit(READABLE));
        flags.set(PageFlags::WRITABLE, entry.bit(WRITABLE));
        flags.set(PageFlags::EXECUTABLE, entry.bit(EXECUTABLE));
        flags.set(PageFlags::USER, entry.bit(USER));
        flags.set(PageFlags::GLOBAL, entry.bit(GLOBAL));
        let caching = if entry.bit(UNCACHED) {
            Caching::Uncached
        } else if entry.bit(WRITE_COMBINING) {
            Caching::WriteCombining
        } else {
            Caching::Default
        };
        PageTableEntry::Leaf(address, flags, caching)
    }

    fn encode_table(table: PhysicalAddress) -> u64 {
        table.get().set_bit(VALID, true)
    }

    fn encode_leaf(
        _level: u32,
        address: PhysicalAddress,
        flags: PageFlags,
        caching: Caching,
    ) -> u64 {
        address
            .get()
            .set_bit(VALID, true)
            .set_bit(LEAF, true)
            .set_bit(READABLE, flags.contains(PageFlags::READABLE))
            .set_bit(WRITABLE, flags.contains(PageFlags::WRITABLE))
            .set_bit(EXECUTABLE, flags.contains(PageFlags::EXECUTABLE))
            .set_bit(USER, flags.contains(PageFlags::USER))
            .set_bit(GLOBAL, flags.contains(PageFlags::GLOBAL))
            .set_bit(WRITE_COMBINING, caching == Caching::WriteCombining)
            .set_bit(UNCACHED, caching == Caching::Uncached)
    }

    unsafe fn activate(_root: PhysicalAddress) {
        panic!("the host has no page tables to switch to");
    }

    /// Does nothing, as the host never translates with these page tables.
    fn flush(_address: VirtualAddress) {}

    /// Does nothing, as the host never translates with these page tables.
    fn flush_all() {}
}

impl Cpu for Arch {
    /// Whether interrupts were enabled.
    type InterruptState = bool;

    fn halt() {
        std::thread::yield_now();
    }

    fn halt_loop() -> ! {
        loop {
            std::thread::park();
        }
    }

    fn interrupts_enabled() -> bool {
        INTERRUPTS_ENABLED.with(Cell::get)
    }

    fn disable_interrupts() -> Self::InterruptState {
        INTERRUPTS_ENABLED.with(|enabled| enabled.replace(false))
    }

    unsafe fn enable_interrupts() {
        INTERRUPTS_ENABLED.with(|enabled| enabled.set(true));
    }

    unsafe fn enable_interrupts_and_halt() {
        // SAFETY: Ensured by the caller.
        unsafe { Self::enable_interrupts() };
        Self::halt();
    }

    unsafe fn restore_interrupts(state: Self::InterruptState) {
        // Like on hardware, a state with interrupts disabled does nothing,
        // so that misuse behaves the same in tests.
        if state {
            // SAFETY: Ensured by the caller.
            unsafe { Self::enable_interrupts() };
        }
    }

    unsafe fn set_local_offset(offset: usize) {
        LOCAL_OFFSET.with(|local| local.set(offset));
    }
}

/// Returns the address plus the current thread's local offset.
fn local<T>(address: *const T) -> *mut T {
    let offset = LOCAL_OFFSET.with(Cell::get);
    core::ptr::with_exposed_provenance_mut(address.addr().wrapping_add(offset))
}

macro_rules! impl_local_value {
    ($($type:ty),*) => {
        $(
            impl LocalValue for $type {
                #[inline]
                unsafe fn local_read(address: *const Self) -> Self {
                    // SAFETY: Ensured by the caller.
                    unsafe { local(address).read() }
                }

                #[inline]
                unsafe fn local_write(address: *mut Self, value: Self) {
                    // SAFETY: Ensured by the caller.
                    unsafe { local(address).write(value) };
                }
            }
        )*
    };
}

impl_local_value!(u8, u16, u32, u64, usize);
