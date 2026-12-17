mod ipi;
mod timer;

use core::sync::atomic::{AtomicU32, Ordering};

use base::PhysicalAddress;
use cpu::x86_64::{
    cpuid::{FeatureEcx, FeatureEdx},
    msr,
};
use irq::{
    Configuration, ConfigureError, IrqPin, IrqSink, IrqStatus, PinOps, Polarity, Strategy,
    TriggerMode,
};
use mm::Mapping;
use sync::Once;

use crate::x86_64::interrupts;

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
/// The interrupt command register, which sends interrupts to other local
/// APICs. A single 64-bit MSR in x2APIC mode.
const ICR: u32 = 0x300;
/// The destination of the interrupt command register in xAPIC mode.
const ICR_DESTINATION: u32 = 0x310;
const LVT_TIMER: u32 = 0x320;
const LVT_THERMAL: u32 = 0x330;
const LVT_PERFORMANCE: u32 = 0x340;
const LVT_LINT0: u32 = 0x350;
const LVT_LINT1: u32 = 0x360;
const LVT_ERROR: u32 = 0x370;

const SVR_ENABLE: u32 = 1 << 8;
const LVT_MASKED: u32 = 1 << 16;

/// Delivers an NMI instead of the vector.
const ICR_NMI: u32 = 0b100 << 8;
/// Set while the interrupt is not delivered yet, in xAPIC mode.
const ICR_PENDING: u32 = 1 << 12;
/// Required for all interrupts but INIT deasserts.
const ICR_ASSERT: u32 = 1 << 14;
/// Sends the interrupt to the sending local APIC, ignoring the destination.
const ICR_SELF: u32 = 0b01 << 18;
/// Sends the interrupt to all local APICs but the sending one, ignoring the
/// destination.
const ICR_ALL_EXCLUDING_SELF: u32 = 0b11 << 18;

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

/// Sends the interrupt that `command` describes to the local APIC with ID
/// `destination`, or to the ones that a shorthand in `command` picks.
fn send(destination: u32, command: u32) {
    // Interrupts are disabled, so that no handler sends in between the
    // writes in xAPIC mode.
    cpu::without_interrupts(|| match MODE.get() {
        // SAFETY: The register exists, and sending an interrupt does not
        // access memory.
        Mode::X2Apic => unsafe {
            msr::write(
                MSR_X2APIC + ICR / 16,
                u64::from(destination) << 32 | u64::from(command),
            );
        },
        // SAFETY: See above. Writing the low half sends the interrupt.
        Mode::XApic(_) => unsafe {
            write(ICR_DESTINATION, destination << 24);
            write(ICR, command);
            while read(ICR) & ICR_PENDING != 0 {
                core::hint::spin_loop();
            }
        },
    });
}

/// Ends the interrupt that the current CPU is handling, so that its local
/// APIC delivers interrupts of the same or a lower priority again.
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

    /// The ID of the current CPU's local APIC, for other CPUs to send
    /// interrupts to it, set once it is enabled.
    static APIC_ID: AtomicU32 = AtomicU32::new(0);
}

/// Enables the local APIC of the current CPU, with all of its local
/// interrupts masked, dispatches its spurious interrupts and IPIs, sets up
/// its timer if the timers are set up already, and marks the CPU online.
pub fn init_this_cpu() {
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

    // Published to other CPUs as this one comes online.
    APIC_ID.get().store(id(), Ordering::Relaxed);
    ipi::init_this_cpu();
    timer::init_this_cpu();
    smp::set_online();
}

/// Chooses how the local APICs are accessed, and enables the one of the boot
/// CPU.
fn init() {
    assert!(
        FeatureEdx::read().contains(FeatureEdx::APIC),
        "the CPU has no local APIC"
    );

    if FeatureEcx::read().contains(FeatureEcx::X2APIC) {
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
    ipi::init();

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
