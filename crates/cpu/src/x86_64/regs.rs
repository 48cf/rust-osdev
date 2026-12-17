use core::arch::asm;

use base::{PhysicalAddress, VirtualAddress};

use crate::x86_64::msr;

bitflags::bitflags! {
    /// Control register 0, with the basic operating modes of the CPU.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Cr0: u64 {
        /// Protected mode, which enables segment protection, and is
        /// required for paging and long mode.
        const PE = 1 << 0;
        /// Monitor coprocessor: `wait` faults while [`Self::TS`] is set.
        const MP = 1 << 1;
        /// Emulation: x87 instructions fault.
        const EM = 1 << 2;
        /// Task switched: the first x87 or SSE instruction faults, so that
        /// their state can be switched lazily.
        const TS = 1 << 3;
        /// Extension type, always set on x86-64.
        const ET = 1 << 4;
        /// Numeric error: x87 errors are reported as exceptions.
        const NE = 1 << 5;
        /// Write protect: the kernel cannot write to read-only pages either.
        const WP = 1 << 16;
        /// Alignment mask: user mode alignment checks with
        /// [`Rflags::AC`].
        const AM = 1 << 18;
        /// Not write-through: with [`Self::CD`], the caches neither write
        /// through nor are invalidated, so they keep their contents.
        const NW = 1 << 29;
        /// Cache disable: memory accesses do not fill the caches, but hits
        /// on lines that are already cached are still served.
        const CD = 1 << 30;
        /// Paging: addresses are translated through the page tables in
        /// [`Cr3`].
        const PG = 1 << 31;
    }
}

impl Cr0 {
    /// Reads CR0.
    pub fn read() -> Self {
        let value;
        // SAFETY: Reading CR0 has no side effects.
        unsafe { asm!("mov {}, cr0", out(reg) value, options(nomem, nostack, preserves_flags)) };
        Self::from_bits_retain(value)
    }

    /// Writes CR0.
    ///
    /// # Safety
    ///
    /// The caller ensures that the CPU supports the value, as others raise a
    /// general protection fault, and that it does not violate memory safety,
    /// e.g. by turning off paging.
    pub unsafe fn write(self) {
        // Not marked `nomem`, as memory accesses must not move across a
        // change of how memory is accessed.
        //
        // SAFETY: Ensured by the caller.
        unsafe { asm!("mov cr0, {}", in(reg) self.bits(), options(nostack, preserves_flags)) };
    }

    /// Reads CR0, changes the value with `f` and writes it back.
    ///
    /// # Safety
    ///
    /// See [`Self::write`].
    pub unsafe fn update(f: impl FnOnce(&mut Self)) {
        let mut value = Self::read();
        f(&mut value);
        // SAFETY: Ensured by the caller.
        unsafe { value.write() };
    }
}

/// Control register 2, which holds the address that caused the last page
/// fault.
pub struct Cr2;

impl Cr2 {
    /// Reads the address that caused the last page fault.
    pub fn read() -> VirtualAddress {
        let address;
        // SAFETY: Reading CR2 has no side effects.
        unsafe { asm!("mov {}, cr2", out(reg) address, options(nomem, nostack, preserves_flags)) };
        VirtualAddress::new(address)
    }
}

/// Control register 3, which holds the root of the current page tables.
///
/// Its other bits depend on CR4: without [`Cr4::PCIDE`], they select how
/// the root is cached, otherwise they hold the process-context identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cr3(u64);

impl Cr3 {
    /// The bits of the physical address of the root.
    const ROOT: u64 = 0x000f_ffff_ffff_f000;

    /// Returns a value with the root at `root`, and all other bits clear.
    ///
    /// # Panics
    ///
    /// See [`Self::with_root`].
    pub fn new(root: PhysicalAddress) -> Self {
        Self(0).with_root(root)
    }

    /// Reads CR3.
    pub fn read() -> Self {
        let value;
        // SAFETY: Reading CR3 has no side effects.
        unsafe { asm!("mov {}, cr3", out(reg) value, options(nomem, nostack, preserves_flags)) };
        Self(value)
    }

    /// Writes CR3, which switches to its page tables, and flushes the cached
    /// translations that are not global.
    ///
    /// # Safety
    ///
    /// The caller ensures that the root is a valid page table, which maps
    /// everything that is in use to the same memory as the current one, e.g.
    /// the running code, its stack and all referenced data.
    pub unsafe fn write(self) {
        // Not marked `nomem`, as memory accesses must not move across the
        // switch.
        //
        // SAFETY: Ensured by the caller.
        unsafe { asm!("mov cr3, {}", in(reg) self.0, options(nostack, preserves_flags)) };
    }

    /// Returns the physical address of the root page table.
    pub fn root(self) -> PhysicalAddress {
        PhysicalAddress::new(self.0 & Self::ROOT)
    }

    /// Returns this value with the root at `root`.
    ///
    /// # Panics
    ///
    /// Panics if `root` is not aligned to a page, or beyond the physical
    /// addresses that CR3 can hold.
    pub fn with_root(self, root: PhysicalAddress) -> Self {
        assert!(
            root.get() & !Self::ROOT == 0,
            "the root {root} is not a page that CR3 can hold"
        );
        Self(self.0 & !Self::ROOT | root.get())
    }
}

bitflags::bitflags! {
    /// Control register 4, which enables extensions of the CPU.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Cr4: u64 {
        /// Virtual-8086 mode extensions: interrupts in virtual-8086 mode can
        /// be handled with [`Rflags::VIF`] instead of a monitor.
        const VME = 1 << 0;
        /// Protected-mode virtual interrupts: `cli` and `sti` in user mode
        /// change [`Rflags::VIF`] instead of faulting.
        const PVI = 1 << 1;
        /// Timestamp disable: `rdtsc` faults in user mode.
        const TSD = 1 << 2;
        /// Debugging extensions: debug registers 4 and 5 fault instead of
        /// aliasing 6 and 7, and breakpoints on I/O ports are allowed.
        const DE = 1 << 3;
        /// Page size extensions: 4 MiB pages in 32-bit paging, which
        /// [`Self::PAE`] ignores.
        const PSE = 1 << 4;
        /// Physical address extension, required for long mode.
        const PAE = 1 << 5;
        /// Machine check exceptions: hardware errors raise exception 18
        /// instead of shutting the CPU down.
        const MCE = 1 << 6;
        /// Global pages, which stay cached when switching page tables.
        const PGE = 1 << 7;
        /// Performance counters can be read in user mode.
        const PCE = 1 << 8;
        /// The OS saves the SSE state with `fxsave`, which enables SSE.
        const OSFXSR = 1 << 9;
        /// The OS handles SIMD floating-point exceptions.
        const OSXMMEXCPT = 1 << 10;
        /// User-mode instruction prevention: `sgdt`, `sidt` and similar
        /// fault in user mode.
        const UMIP = 1 << 11;
        /// 5-level paging.
        const LA57 = 1 << 12;
        /// Virtual machine extensions, Intel's virtualization.
        const VMXE = 1 << 13;
        /// Safer mode extensions: `getsec`, for Intel's trusted execution.
        const SMXE = 1 << 14;
        /// `rdfsbase` and similar instructions.
        const FSGSBASE = 1 << 16;
        /// Process-context identifiers in [`Cr3`].
        const PCIDE = 1 << 17;
        /// The OS saves extended states with `xsave`.
        const OSXSAVE = 1 << 18;
        /// Supervisor-mode execution prevention: the kernel cannot execute
        /// user pages.
        const SMEP = 1 << 20;
        /// Supervisor-mode access prevention: the kernel cannot access user
        /// pages, unless [`Rflags::AC`] is set.
        const SMAP = 1 << 21;
        /// Protection keys for user pages: the PKRU register restricts
        /// access to pages by the key in their entries.
        const PKE = 1 << 22;
        /// Control-flow enforcement: shadow stacks and checks of indirect
        /// branch targets.
        const CET = 1 << 23;
        /// Protection keys for supervisor pages: the PKRS MSR restricts
        /// access to pages by the key in their entries.
        const PKS = 1 << 24;
    }
}

impl Cr4 {
    /// Reads CR4.
    pub fn read() -> Self {
        let value;
        // SAFETY: Reading CR4 has no side effects.
        unsafe { asm!("mov {}, cr4", out(reg) value, options(nomem, nostack, preserves_flags)) };
        Self::from_bits_retain(value)
    }

    /// Writes CR4.
    ///
    /// # Safety
    ///
    /// The caller ensures that the CPU supports the value, as others raise a
    /// general protection fault, and that it does not violate memory safety,
    /// e.g. by changing how addresses are translated.
    pub unsafe fn write(self) {
        // Not marked `nomem`, as memory accesses must not move across a
        // change of how memory is accessed.
        //
        // SAFETY: Ensured by the caller.
        unsafe { asm!("mov cr4, {}", in(reg) self.bits(), options(nostack, preserves_flags)) };
    }

    /// Reads CR4, changes the value with `f` and writes it back.
    ///
    /// # Safety
    ///
    /// See [`Self::write`].
    pub unsafe fn update(f: impl FnOnce(&mut Self)) {
        let mut value = Self::read();
        f(&mut value);
        // SAFETY: Ensured by the caller.
        unsafe { value.write() };
    }
}

bitflags::bitflags! {
    /// The extended feature enable register, an MSR.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Efer: u64 {
        /// `syscall` and `sysret`.
        const SCE = 1 << 0;
        /// Long mode enable: enabling paging switches to long mode.
        const LME = 1 << 8;
        /// Long mode active, set by the CPU.
        const LMA = 1 << 10;
        /// The no-execute bit of page table entries, which is reserved
        /// otherwise.
        const NXE = 1 << 11;
        /// Secure virtual machine, AMD's virtualization.
        const SVME = 1 << 12;
        /// Long mode segment limits: data segment limits are checked in
        /// long mode too, on older AMD CPUs.
        const LMSLE = 1 << 13;
        /// Fast `fxsave` and `fxrstor`, which skip the SSE registers.
        const FFXSR = 1 << 14;
        /// Translation cache extension: `invlpg` only flushes the cached
        /// table entries on the path to the page.
        const TCE = 1 << 15;
    }
}

impl Efer {
    /// The number of the MSR.
    const MSR: u32 = 0xc000_0080;

    /// Reads EFER.
    pub fn read() -> Self {
        // SAFETY: EFER exists on all x86-64 CPUs, and reading it has no side
        // effects.
        Self::from_bits_retain(unsafe { msr::read(Self::MSR) })
    }

    /// Writes EFER.
    ///
    /// # Safety
    ///
    /// The caller ensures that the CPU supports the value, as others raise a
    /// general protection fault, and that it does not violate memory safety,
    /// e.g. by changing what page table entries mean.
    pub unsafe fn write(self) {
        // SAFETY: Ensured by the caller.
        unsafe { msr::write(Self::MSR, self.bits()) };
    }

    /// Reads EFER, changes the value with `f` and writes it back.
    ///
    /// # Safety
    ///
    /// See [`Self::write`].
    pub unsafe fn update(f: impl FnOnce(&mut Self)) {
        let mut value = Self::read();
        f(&mut value);
        // SAFETY: Ensured by the caller.
        unsafe { value.write() };
    }
}

bitflags::bitflags! {
    /// The flags register.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Rflags: u64 {
        /// Carry: the last arithmetic operation carried out of or borrowed
        /// into the highest bit.
        const CF = 1 << 0;
        /// Parity: the lowest byte of the last result has an even number
        /// of set bits.
        const PF = 1 << 2;
        /// Auxiliary carry: the last arithmetic operation carried out of or
        /// borrowed into bit 3, for decimal arithmetic.
        const AF = 1 << 4;
        /// Zero: the last result was zero.
        const ZF = 1 << 6;
        /// Sign: the highest bit of the last result was set.
        const SF = 1 << 7;
        /// Trap flag: single-step.
        const TF = 1 << 8;
        /// Interrupt flag: external interrupts are delivered.
        const IF = 1 << 9;
        /// Direction flag: string instructions go down.
        const DF = 1 << 10;
        /// Overflow: the last signed result did not fit its operand size.
        const OF = 1 << 11;
        /// I/O privilege level, two bits.
        const IOPL = 0b11 << 12;
        /// Nested task: the current task was called by another, which `iret`
        /// returns to with hardware task switching.
        const NT = 1 << 14;
        /// Resume flag: suppresses debug faults for one instruction.
        const RF = 1 << 16;
        /// Virtual-8086 mode, which runs 16-bit code in protected mode.
        const VM = 1 << 17;
        /// Alignment check, or access to user pages with [`Cr4::SMAP`].
        const AC = 1 << 18;
        /// Virtual interrupt flag: the copy of [`Self::IF`] that
        /// [`Cr4::VME`] and [`Cr4::PVI`] change instead.
        const VIF = 1 << 19;
        /// Virtual interrupt pending: an interrupt waits for
        /// [`Self::VIF`] to be set.
        const VIP = 1 << 20;
        /// Identification: `cpuid` is supported if it can be toggled.
        const ID = 1 << 21;
    }
}

impl Rflags {
    /// Reads RFLAGS.
    pub fn read() -> Self {
        let value;
        // SAFETY: Reading RFLAGS has no side effects.
        unsafe { asm!("pushfq", "pop {}", out(reg) value, options(nomem, preserves_flags)) };
        Self::from_bits_retain(value)
    }
}
