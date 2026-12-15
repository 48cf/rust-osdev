use core::arch::asm;

use crate::{Cpu, LocalValue, Mmu, MmuEntry};

pub mod gdt;
pub mod idt;
pub mod msr;
pub mod port;

/// The interrupt flag in RFLAGS.
const RFLAGS_IF: u64 = 1 << 9;

/// The base of the GS segment, used as the local offset.
const MSR_GS_BASE: u32 = 0xc000_0101;

pub struct Arch;

#[derive(Clone, Copy)]
pub struct PageTableEntry(u64);

impl MmuEntry for PageTableEntry {
    fn is_present(self) -> bool {
        todo!()
    }
}

impl Mmu for Arch {
    type Entry = PageTableEntry;

    fn get_page_size() -> usize {
        todo!()
    }
}

impl Arch {
    fn rflags() -> u64 {
        let rflags;
        // SAFETY: Reading RFLAGS has no side effects.
        unsafe { asm!("pushfq", "pop {}", out(reg) rflags, options(nomem, preserves_flags)) };
        rflags
    }
}

impl Cpu for Arch {
    /// Whether interrupts were enabled.
    type InterruptState = bool;

    fn halt() {
        // `hlt` must not be marked `nomem`, as the interrupt handler that
        // ends the halt may write to memory the compiler would cache.
        //
        // SAFETY: Halting only waits for the next interrupt.
        unsafe { asm!("hlt", options(nostack, preserves_flags)) };
    }

    fn halt_loop() -> ! {
        loop {
            Self::halt();
        }
    }

    fn interrupts_enabled() -> bool {
        Self::rflags() & RFLAGS_IF != 0
    }

    fn disable_interrupts() -> Self::InterruptState {
        let enabled = Self::interrupts_enabled();
        // `cli` must not be marked `nomem`, so that the compiler does not
        // move memory accesses out of the section with interrupts disabled.
        //
        // SAFETY: Disabling interrupts cannot violate memory safety.
        unsafe { asm!("cli", options(nostack, preserves_flags)) };
        enabled
    }

    unsafe fn enable_interrupts() {
        // `sti` must not be marked `nomem`, so that the compiler does not
        // move memory accesses out of the section with interrupts disabled.
        //
        // SAFETY: Ensured by the caller.
        unsafe { asm!("sti", options(nostack, preserves_flags)) };
    }

    unsafe fn enable_interrupts_and_halt() {
        // `sti` only takes effect after the next instruction,
        // so no interrupt can be delivered before `hlt`.
        //
        // SAFETY: Ensured by the caller.
        unsafe { asm!("sti", "hlt", options(nostack, preserves_flags)) };
    }

    unsafe fn restore_interrupts(state: Self::InterruptState) {
        if state {
            // SAFETY: Ensured by the caller.
            unsafe { Self::enable_interrupts() };
        }
    }

    unsafe fn set_local_offset(offset: usize) {
        // SAFETY: The MSR exists on all x86_64 CPUs and accepts any value,
        // as segment base arithmetic wraps around. GS only points at memory,
        // so writing it cannot violate memory safety by itself.
        unsafe { msr::write(MSR_GS_BASE, offset as u64) };
    }
}

/// Reads the timestamp counter after all earlier instructions completed,
/// so that the time read is not earlier than any of them, e.g. a load that
/// observed another CPU's write.
///
/// `lfence` always waits for earlier instructions on Intel CPUs, and on
/// AMD CPUs starting with Zen 2. Older AMD CPUs only do so with `DE_CFG[1]`
/// set to 1, otherwise the read is not ordered.
pub fn rdtsc() -> u64 {
    let (low, high): (u32, u32);
    // Not marked `nomem`, so that the compiler keeps the read in place
    // relative to memory accesses, e.g. those it measures.
    //
    // SAFETY: Fencing and reading the timestamp counter have no side
    // effects, and are allowed in the kernel.
    unsafe {
        asm!(
            "lfence",
            "rdtsc",
            out("eax") low,
            out("edx") high,
            options(nostack, preserves_flags),
        )
    };
    u64::from(high) << 32 | u64::from(low)
}

/// Returns the address that caused the last page fault, from CR2.
pub fn cr2() -> u64 {
    let address;
    // SAFETY: Reading CR2 has no side effects.
    unsafe { asm!("mov {}, cr2", out(reg) address, options(nomem, nostack, preserves_flags)) };
    address
}

/// The operand of `lgdt` and `lidt`.
#[repr(C, packed(2))]
struct TablePointer {
    /// The size of the table minus 1.
    limit: u16,
    base: u64,
}

impl TablePointer {
    fn new(base: *const u8, size: usize) -> Self {
        Self {
            limit: u16::try_from(size - 1).expect("the table is too large"),
            base: base.addr() as u64,
        }
    }
}

// Local accesses are a single `mov` through GS. Reads are marked `readonly`,
// so that the compiler does not assume they write memory.
macro_rules! impl_local_value {
    ($type:ty, $class:ident, $modifier:literal, $size:literal) => {
        impl LocalValue for $type {
            #[inline]
            unsafe fn local_read(address: *const Self) -> Self {
                let value;
                // SAFETY: Ensured by the caller.
                unsafe {
                    asm!(
                        concat!("mov {value", $modifier, "}, ", $size, " ptr gs:[{address}]"),
                        address = in(reg) address,
                        value = out($class) value,
                        options(nostack, preserves_flags, readonly),
                    )
                };
                value
            }

            #[inline]
            unsafe fn local_write(address: *mut Self, value: Self) {
                // SAFETY: Ensured by the caller.
                unsafe {
                    asm!(
                        concat!("mov ", $size, " ptr gs:[{address}], {value", $modifier, "}"),
                        address = in(reg) address,
                        value = in($class) value,
                        options(nostack, preserves_flags),
                    )
                };
            }
        }
    };
}

impl_local_value!(u8, reg_byte, "", "byte");
impl_local_value!(u16, reg, ":x", "word");
impl_local_value!(u32, reg, ":e", "dword");
impl_local_value!(u64, reg, ":r", "qword");
impl_local_value!(usize, reg, ":r", "qword");
