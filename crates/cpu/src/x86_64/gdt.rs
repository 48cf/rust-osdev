use core::arch::asm;

use crate::x86_64::TablePointer;

/// Selects a descriptor in the GDT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selector(u16);

impl Selector {
    /// Selects the descriptor at `index`, with the requested privilege level
    /// `privilege` (0 to 3).
    pub const fn new(index: u16, privilege: u16) -> Self {
        assert!(privilege <= 3, "the privilege level is out of range");
        Self(index << 3 | privilege)
    }

    pub const fn bits(self) -> u16 {
        self.0
    }
}

/// An entry of the GDT.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Descriptor(u64);

impl Descriptor {
    /// The first entry of the GDT, which must be null.
    pub const NULL: Self = Self(0);
    /// A 64-bit code segment for the kernel. Marked as accessed, so that the
    /// CPU does not write to the GDT to do so.
    pub const KERNEL_CODE: Self = Self(0x00af_9b00_0000_ffff);
    /// A data segment for the kernel, marked as accessed like
    /// [`Self::KERNEL_CODE`].
    pub const KERNEL_DATA: Self = Self(0x00cf_9300_0000_ffff);

    /// Returns the two entries that describe `tss` as an available 64-bit
    /// TSS.
    pub fn tss(tss: *const Tss) -> [Self; 2] {
        let base = tss.addr() as u64;
        let limit = size_of::<Tss>() as u64 - 1;
        let low = limit & 0xffff
            | (base & 0xff_ffff) << 16
            | 0x89 << 40 // Present, available 64-bit TSS.
            | (limit >> 16 & 0xf) << 48
            | (base >> 24 & 0xff) << 56;
        [Self(low), Self(base >> 32)]
    }
}

/// The task state segment, which holds the stacks that the CPU switches to
/// on interrupts.
#[repr(C, packed(4))]
#[derive(Clone, Copy, Debug)]
pub struct Tss {
    reserved0: u32,
    /// The stacks for interrupts from privilege levels 1 to 3 to levels 0
    /// to 2, by the new privilege level.
    pub privilege_stacks: [u64; 3],
    reserved1: u64,
    /// The interrupt stack table (IST): stacks that interrupt gates can
    /// select, numbered from 1.
    pub interrupt_stacks: [u64; 7],
    reserved2: u64,
    reserved3: u16,
    /// The offset of the I/O permission bitmap.
    io_map_base: u16,
}

base::static_assert!(size_of::<Tss>() == 104);

impl Tss {
    /// Returns a TSS without stacks and without an I/O permission bitmap.
    pub const fn new() -> Self {
        Self {
            reserved0: 0,
            privilege_stacks: [0; 3],
            reserved1: 0,
            interrupt_stacks: [0; 7],
            reserved2: 0,
            reserved3: 0,
            // Past the end of the TSS, so there is no bitmap.
            io_map_base: size_of::<Self>() as u16,
        }
    }
}

impl Default for Tss {
    fn default() -> Self {
        Self::new()
    }
}

/// Loads `gdt` as the current CPU's GDT, and reloads CS with `code_selector`
/// and SS, DS and ES with `data_selector`.
///
/// FS and GS are left alone, as loading them would overwrite their bases,
/// e.g. the local offset in GS. Their stale selectors are only checked when
/// they are loaded again.
///
/// # Safety
///
/// The caller ensures that `gdt` stays alive and in place while it is loaded,
/// that `code_selector` selects a 64-bit kernel code segment in it, and that
/// `data_selector` selects a kernel data segment in it.
pub unsafe fn load(gdt: *const [Descriptor], code_selector: Selector, data_selector: Selector) {
    let pointer = TablePointer::new(gdt.cast(), gdt.len() * size_of::<Descriptor>());
    // CS can only be reloaded with a far jump, call or return, so this
    // returns to the next instruction with the new selector.
    //
    // SAFETY: Ensured by the caller.
    unsafe {
        asm!(
            "lgdt [{pointer}]",
            "push {code_selector}",
            "lea {scratch}, [rip + 2f]",
            "push {scratch}",
            "retfq",
            "2:",
            "mov ss, {data_selector:x}",
            "mov ds, {data_selector:x}",
            "mov es, {data_selector:x}",
            pointer = in(reg) &raw const pointer,
            code_selector = in(reg) u64::from(code_selector.bits()),
            data_selector = in(reg) data_selector.bits(),
            scratch = out(reg) _,
            options(preserves_flags),
        )
    };
}

/// Loads the TSS selected by `selector` as the current CPU's TSS.
///
/// # Safety
///
/// The caller ensures that `selector` selects an available TSS in the
/// current GDT, and that the TSS stays alive and in place while it is
/// loaded. The CPU marks it as busy in the GDT.
pub unsafe fn load_tss(selector: Selector) {
    // SAFETY: Ensured by the caller.
    unsafe {
        asm!(
            "ltr {selector:x}",
            selector = in(reg) selector.bits(),
            options(nostack, preserves_flags),
        )
    };
}
