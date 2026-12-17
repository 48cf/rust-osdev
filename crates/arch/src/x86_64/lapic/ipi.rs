use core::sync::atomic::Ordering;

use irq::{
    Configuration, ConfigureError, IrqPin, IrqSink, IrqStatus, PinOps, Polarity, Strategy,
    TriggerMode,
};
use smp::{Ipi, IpiSource, Target};

use crate::x86_64::{
    interrupts,
    lapic::{
        APIC_ID, ICR_ALL_EXCLUDING_SELF, ICR_ASSERT, ICR_NMI, ICR_SELF, end_of_interrupt, send,
    },
};

/// The vector of [`Ipi::Shootdown`], below the timer's, so that waiting for
/// a shootdown does not delay it.
const SHOOTDOWN_VECTOR: u8 = 0xfd;

/// Sends IPIs through the local APICs: [`Ipi::Stop`] as an NMI, so that it
/// also stops CPUs with interrupts disabled, and the others on their vector.
struct LapicIpis;

impl IpiSource for LapicIpis {
    fn send(&self, target: Target<'_>, ipi: Ipi) {
        let command = ICR_ASSERT
            | match ipi {
                Ipi::Shootdown => u32::from(SHOOTDOWN_VECTOR),
                Ipi::Stop => ICR_NMI,
            };
        // Shorthands reach all CPUs that the hardware has, so they are only
        // used where that does no harm: stopping CPUs that are not online,
        // or the current CPU, as NMIs cannot be sent with the shorthand for
        // it.
        match (target, ipi) {
            (Target::Others, Ipi::Stop) => send(0, command | ICR_ALL_EXCLUDING_SELF),
            (Target::This, Ipi::Shootdown) => send(0, command | ICR_SELF),
            _ => {
                for index in target.cpus() {
                    let id = APIC_ID
                        .get_on(index)
                        .expect("an online CPU is set up")
                        .load(Ordering::Relaxed);
                    send(id, command);
                }
            }
        }
    }
}

/// The IPIs that a local APIC receives on a vector.
struct IpiPin;

impl PinOps for IpiPin {
    fn program(&self, configuration: Configuration) -> Result<Strategy, ConfigureError> {
        match configuration.trigger() {
            TriggerMode::Edge => Ok(Strategy::END_OF_INTERRUPT),
            TriggerMode::Level => Err(ConfigureError::Unsupported),
        }
    }

    fn end_of_interrupt(&self) {
        end_of_interrupt();
    }
}

/// Handles an [`Ipi::Shootdown`] that the current CPU received.
fn handle_shootdown() -> IrqStatus {
    smp::received(Ipi::Shootdown);
    IrqStatus::Acked
}

percpu::percpu! {
    /// The [`Ipi::Shootdown`]s of the current CPU.
    static SHOOTDOWN_PIN: IrqPin = IrqPin::new("lapic.shootdown", &IpiPin);

    /// Handles the [`Ipi::Shootdown`]s of the current CPU, see
    /// `handle_shootdown`.
    static SHOOTDOWN_SINK: IrqSink = IrqSink::new("lapic.shootdown", &handle_shootdown);
}

/// Dispatches the IPIs of the current CPU.
pub fn init_this_cpu() {
    let pin = SHOOTDOWN_PIN.get();
    pin.configure(Configuration::new(TriggerMode::Edge, Polarity::High))
        .expect("the shootdown IPIs cannot be configured");
    pin.attach(SHOOTDOWN_SINK.get());
    interrupts::link_local(SHOOTDOWN_VECTOR, pin);
}

/// Allocates the vectors of the IPIs, and makes [`smp::send_ipi`] send them.
pub fn init() {
    interrupts::allocate_fixed(SHOOTDOWN_VECTOR);
    smp::register_ipi_source(&LapicIpis);
}
