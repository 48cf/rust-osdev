#![no_std]

#[cfg(test)]
extern crate std;

mod pin;
#[cfg(test)]
mod tests;

pub use pin::{IrqHandler, IrqPin, IrqSink, IrqStatus, PinOps};

/// Reached once the interrupt controllers known at boot are set up, so that
/// their pins can be configured and sinks attached to them. Every task that
/// sets up such a controller entails it.
pub static CONTROLLERS_READY: init::Stage = init::Stage::new("irq.controllers-ready");

/// What changes in the signal of a pin raises it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerMode {
    /// A change to the active level raises the pin once.
    Edge,
    /// The pin is raised for as long as the signal is at the active level.
    Level,
}

/// Which level of the signal of a pin is active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Polarity {
    High,
    Low,
}

/// How a pin is set up, see [`IrqPin::configure`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Configuration {
    trigger: TriggerMode,
    polarity: Polarity,
}

impl Configuration {
    /// Returns a configuration of a pin that is raised by `trigger` of a
    /// signal with `polarity`.
    pub const fn new(trigger: TriggerMode, polarity: Polarity) -> Self {
        Self { trigger, polarity }
    }

    /// Returns what changes in the signal raise the pin.
    pub const fn trigger(self) -> TriggerMode {
        self.trigger
    }

    /// Returns which level of the signal is active.
    pub const fn polarity(self) -> Polarity {
        self.polarity
    }
}

bitflags::bitflags! {
    /// How a pin is handled, which its controller chooses when the pin is
    /// configured, see [`PinOps::program`].
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Strategy: u8 {
        /// The pin can be masked, so that it stalls if no sink acknowledges
        /// it, see [`PinOps::mask`].
        const MASKABLE = 1 << 0;
        /// The controller is told every time the pin was raised, see
        /// [`PinOps::end_of_interrupt`].
        const END_OF_INTERRUPT = 1 << 1;
    }
}

/// Why [`IrqPin::configure`] failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigureError {
    /// The controller does not support the configuration.
    Unsupported,
    /// The pin is already configured differently.
    Incompatible,
}
