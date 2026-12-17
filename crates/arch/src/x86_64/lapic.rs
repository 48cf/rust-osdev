use base::PhysicalAddress;
use cpu::x86_64::msr;
use irq::{
    Configuration, ConfigureError, IrqPin, IrqSink, IrqStatus, PinOps, Polarity, Strategy,
    TriggerMode,
};
use mm::Mapping;
use sync::Once;

use crate::x86_64::interrupts;

/// The CPUID leaf with the basic features.
const CPUID_FEATURES: u32 = 1;
/// Set if the CPU has a local APIC.
const CPUID_FEATURES_EDX_APIC: u32 = 1 << 9;
/// Set if the local APIC supports x2APIC mode.
const CPUID_FEATURES_ECX_X2APIC: u32 = 1 << 21;

/// The MSR with the physical address and the mode of the local APIC.
const MSR_APIC_BASE: u32 = 0x1b;
/// x2APIC mode, which needs [`APIC_BASE_ENABLE`] to be set first.
const APIC_BASE_X2APIC: u64 = 1 << 10;
const APIC_BASE_ENABLE: u64 = 1 << 11;
/// The physical address of the registers in xAPIC mode.
const APIC_BASE_ADDRESS: u64 = 0x000f_ffff_ffff_f000;

/// The size of the registers in xAPIC mode.
const XAPIC_SIZE: usize = 0x1000;
/// The MSR of the register at offset 0 in x2APIC mode. The register at
/// offset `n` in xAPIC mode is the MSR `n / 16` after it.
const MSR_X2APIC: u32 = 0x800;

// The registers, by their offset in xAPIC mode.
const ID: u32 = 0x20;
const VERSION: u32 = 0x30;
/// The task priority, below which interrupts are held back.
const TPR: u32 = 0x80;
const EOI: u32 = 0xb0;
/// The spurious interrupt vector, which also enables the local APIC.
const SVR: u32 = 0xf0;
const LVT_CMCI: u32 = 0x2f0;
const LVT_TIMER: u32 = 0x320;
const LVT_THERMAL: u32 = 0x330;
const LVT_PERFORMANCE: u32 = 0x340;
const LVT_LINT0: u32 = 0x350;
const LVT_LINT1: u32 = 0x360;
const LVT_ERROR: u32 = 0x370;

const SVR_ENABLE: u32 = 1 << 8;
const LVT_MASKED: u32 = 1 << 16;

/// The vector of spurious interrupts. Its low four bits are set, as older
/// CPUs force them to 1.
const SPURIOUS_VECTOR: u8 = 0xff;

/// How the registers of the local APICs are accessed, which is the same on
/// all CPUs.
enum Mode {
    /// Through MSRs.
    X2Apic,
    /// Through memory, where each CPU finds its own local APIC.
    XApic(Mapping),
}

static MODE: Once<Mode> = Once::new();

/// Reads the register at `offset`.
///
/// # Safety
///
/// The caller ensures that the register exists, as reading another one
/// faults in x2APIC mode.
unsafe fn read(offset: u32) -> u32 {
    match MODE.get() {
        // SAFETY: Ensured by the caller, and the registers are only
        // accessed through MSRs in x2APIC mode.
        Mode::X2Apic => unsafe { msr::read(MSR_X2APIC + offset / 16) as u32 },
        // SAFETY: The register is in the mapping, ensured by the caller.
        Mode::XApic(mapping) => unsafe {
            mapping
                .as_ptr()
                .add(offset as usize)
                .cast::<u32>()
                .read_volatile()
        },
    }
}

/// Writes `value` to the register at `offset`.
///
/// # Safety
///
/// The caller ensures that the register exists and accepts the value, as
/// writing another one faults in x2APIC mode, and that the write does not
/// break code that relies on the register, e.g. by masking an interrupt.
unsafe fn write(offset: u32, value: u32) {
    match MODE.get() {
        // SAFETY: Ensured by the caller.
        Mode::X2Apic => unsafe { msr::write(MSR_X2APIC + offset / 16, value.into()) },
        // SAFETY: The register is in the mapping, ensured by the caller.
        Mode::XApic(mapping) => unsafe {
            mapping
                .as_ptr()
                .add(offset as usize)
                .cast::<u32>()
                .write_volatile(value)
        },
    }
}

/// Returns the ID of the current CPU's local APIC.
pub fn id() -> u32 {
    // SAFETY: The register always exists.
    let id = unsafe { read(ID) };
    match MODE.get() {
        Mode::X2Apic => id,
        Mode::XApic(_) => id >> 24,
    }
}

/// Ends the interrupt that the current CPU is handling, so that its local
/// APIC delivers interrupts of the same or a lower priority again.
#[expect(dead_code)]
pub fn end_of_interrupt() {
    // SAFETY: The register always exists, and only accepts 0 in x2APIC mode.
    unsafe { write(EOI, 0) };
}

/// The spurious interrupts of a local APIC, which arrive when an interrupt
/// goes away before the CPU accepts it, and need no EOI.
struct Spurious;

impl PinOps for Spurious {
    fn program(&self, configuration: Configuration) -> Result<Strategy, ConfigureError> {
        match configuration.trigger() {
            TriggerMode::Edge => Ok(Strategy::empty()),
            TriggerMode::Level => Err(ConfigureError::Unsupported),
        }
    }
}

/// Acknowledges an interrupt that needs no handling.
fn acknowledge_spurious() -> IrqStatus {
    IrqStatus::Acked
}

percpu::percpu! {
    /// The spurious interrupts of the current CPU's local APIC.
    static SPURIOUS_PIN: IrqPin = IrqPin::new("lapic.spurious", &Spurious);

    /// Acknowledges the spurious interrupts of the current CPU, see
    /// [`SPURIOUS_PIN`].
    static SPURIOUS_SINK: IrqSink = IrqSink::new("lapic.spurious", &acknowledge_spurious);
}

/// Enables the local APIC of the current CPU, with all of its local
/// interrupts masked, and dispatches its spurious interrupts.
fn init_this_cpu() {
    // SAFETY: Every x86-64 CPU has the MSR, see `init`.
    let base = unsafe { msr::read(MSR_APIC_BASE) } | APIC_BASE_ENABLE;
    // SAFETY: Enabling the local APIC does not access memory. x2APIC mode
    // is only entered from xAPIC mode, and the CPU supports it, see `init`.
    unsafe {
        msr::write(MSR_APIC_BASE, base);
        if let Mode::X2Apic = MODE.get()
            && base & APIC_BASE_X2APIC == 0
        {
            msr::write(MSR_APIC_BASE, base | APIC_BASE_X2APIC);
        }
    }

    // The local interrupts that the local APIC has, after the timer, LINT0,
    // LINT1 and error ones that all of them have, see the version register.
    // SAFETY: The register always exists.
    let max_lvt = unsafe { read(VERSION) } >> 16 & 0xff;
    let optional = [(LVT_PERFORMANCE, 4), (LVT_THERMAL, 5), (LVT_CMCI, 6)];
    for offset in [LVT_TIMER, LVT_LINT0, LVT_LINT1, LVT_ERROR]
        .into_iter()
        .chain(
            optional
                .into_iter()
                .filter(|&(_, min_lvt)| max_lvt >= min_lvt)
                .map(|(offset, _)| offset),
        )
    {
        // SAFETY: The register exists, and nothing uses the interrupt yet.
        unsafe { write(offset, LVT_MASKED) };
    }
    // SAFETY: The register always exists. Interrupts of all priorities are
    // accepted.
    unsafe { write(TPR, 0) };

    let pin = SPURIOUS_PIN.get();
    pin.configure(Configuration::new(TriggerMode::Edge, Polarity::High))
        .expect("the spurious interrupts cannot be configured");
    pin.attach(SPURIOUS_SINK.get());
    interrupts::link_local(SPURIOUS_VECTOR, pin);
    // SAFETY: The register always exists, and its vector is linked.
    unsafe { write(SVR, SVR_ENABLE | u32::from(SPURIOUS_VECTOR)) };
}

/// Chooses how the local APICs are accessed, and enables the one of the boot
/// CPU.
fn init() {
    let features = core::arch::x86_64::__cpuid(CPUID_FEATURES);
    assert!(
        features.edx & CPUID_FEATURES_EDX_APIC != 0,
        "the CPU has no local APIC"
    );

    if features.ecx & CPUID_FEATURES_ECX_X2APIC != 0 {
        MODE.set(Mode::X2Apic);
    } else {
        // SAFETY: The CPU has a local APIC, so it has the MSR.
        let base = unsafe { msr::read(MSR_APIC_BASE) };
        let address = PhysicalAddress::new(base & APIC_BASE_ADDRESS);
        // SAFETY: The registers are device memory, which nothing else maps.
        let mapping = unsafe { Mapping::new_mmio(address, XAPIC_SIZE) }
            .expect("the registers of the local APIC cannot be mapped");
        MODE.set(Mode::XApic(mapping));
    }
    interrupts::allocate_fixed(SPURIOUS_VECTOR);

    init_this_cpu();
    let mode = match MODE.get() {
        Mode::X2Apic => "x2APIC",
        Mode::XApic(_) => "xAPIC",
    };
    klog::info!("Using the local APIC in {mode} mode, with ID {}", id());
}

init::task! {
    name: "x86_64.lapic",
    requires: [&mm::MAPPINGS_READY],
    entails: [&irq::CONTROLLERS_READY],
    run: init,
}
