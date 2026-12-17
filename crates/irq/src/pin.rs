use core::sync::atomic::{AtomicPtr, Ordering};

use intrusive::{Links, List, Node};
use sync::IrqSpinlock;

use crate::{Configuration, ConfigureError, Polarity, Strategy, TriggerMode};

/// Controls a pin on its interrupt controller, for an [`IrqPin`].
///
/// The methods other than [`Self::program`] are only called if the strategy
/// that it returned allows them, so a controller that never does so need not
/// implement them.
pub trait PinOps: Sync {
    /// Sets the pin up with `configuration`, and returns how it is handled.
    ///
    /// It is called once, when the pin is first configured. The pin is masked
    /// until then, and stays masked if the strategy is [`Strategy::MASKABLE`],
    /// as the pin unmasks it.
    fn program(&self, configuration: Configuration) -> Result<Strategy, ConfigureError>;

    /// Masks the pin, so that it is no longer raised.
    ///
    /// The pin may still be raised once more, if the controller delivered an
    /// interrupt before it was masked.
    fn mask(&self) {
        unreachable!("the pin cannot be masked");
    }

    /// Unmasks the pin, so that it is raised again.
    fn unmask(&self) {
        unreachable!("the pin cannot be masked");
    }

    /// Tells the controller that an interrupt of the pin was dispatched, e.g.
    /// by an EOI to the local APIC.
    fn end_of_interrupt(&self) {
        unreachable!("the pin has no end of interrupt");
    }
}

/// A source of interrupts on an interrupt controller, which dispatches them
/// to the [`IrqSink`]s attached to it.
///
/// Pins are static, so that the architecture can find them, e.g. by vector,
/// without counting references.
pub struct IrqPin {
    name: &'static str,
    ops: &'static dyn PinOps,
    state: IrqSpinlock<State>,
}

struct State {
    sinks: List<IrqSink>,
    /// The configuration the pin was programmed with, if any.
    configuration: Option<Configuration>,
    /// The strategy that the controller chose when it was programmed.
    strategy: Strategy,
    /// Whether no sink acknowledged the last interrupt, so the pin is masked.
    stalled: bool,
}

/// SAFETY: The sinks are static, and are only used with the lock held.
unsafe impl Send for State {}

impl IrqPin {
    /// Returns a pin that is not configured yet, which `ops` controls.
    pub const fn new(name: &'static str, ops: &'static dyn PinOps) -> Self {
        Self {
            name,
            ops,
            state: IrqSpinlock::new(State {
                sinks: List::new(),
                configuration: None,
                strategy: Strategy::empty(),
                stalled: false,
            }),
        }
    }

    /// Returns the name of the pin, for diagnostics.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Programs the pin with `configuration` and unmasks it, the first time.
    /// Later, it only succeeds if the configuration is the same, e.g. for
    /// another device on a shared line.
    pub fn configure(&self, configuration: Configuration) -> Result<(), ConfigureError> {
        let mut state = self.state.lock();
        if let Some(active) = state.configuration {
            return if active == configuration {
                Ok(())
            } else {
                Err(ConfigureError::Incompatible)
            };
        }
        klog::info!(
            "Configuring IRQ {}, {}-triggered with {} polarity",
            self.name(),
            match configuration.trigger() {
                TriggerMode::Edge => "edge",
                TriggerMode::Level => "level",
            },
            match configuration.polarity() {
                Polarity::High => "high",
                Polarity::Low => "low",
            }
        );
        state.strategy = self.ops.program(configuration)?;
        state.configuration = Some(configuration);
        if state.strategy.contains(Strategy::MASKABLE) {
            self.ops.unmask();
        }
        Ok(())
    }

    /// Attaches `sink` to the pin, after the sinks that are already attached.
    ///
    /// If the pin is stalled, it is unmasked, as the new sink may be the one
    /// that handles its interrupts.
    ///
    /// # Panics
    ///
    /// Panics if the sink is already attached to a pin.
    pub fn attach(&'static self, sink: &'static IrqSink) {
        let mut state = self.state.lock();
        sink.pin
            .compare_exchange(
                core::ptr::null_mut(),
                core::ptr::from_ref(self).cast_mut(),
                Ordering::AcqRel,
                Ordering::Relaxed,
            )
            .expect("the sink is already attached");
        // SAFETY: Sinks are static, and the sink was in no list of a pin, as
        // it was not attached.
        unsafe { state.sinks.push_back(sink.into()) };
        if state.stalled {
            state.stalled = false;
            self.ops.unmask();
        }
    }

    /// Detaches `sink` from the pin, see [`IrqSink::detach`].
    fn detach(&self, sink: &IrqSink) {
        let mut state = self.state.lock();
        sink.pin
            .compare_exchange(
                core::ptr::from_ref(self).cast_mut(),
                core::ptr::null_mut(),
                Ordering::AcqRel,
                Ordering::Relaxed,
            )
            .expect("the sink is not attached");
        // SAFETY: The sink was attached to this pin, so it is in its list.
        unsafe { state.sinks.unlink(sink) };
    }

    /// Dispatches an interrupt of the pin to all of its sinks, and stalls the
    /// pin if none of them acknowledges it.
    ///
    /// Called by the architecture, with interrupts disabled.
    ///
    /// # Panics
    ///
    /// Panics if the pin is not configured.
    pub fn raise(&self) {
        let mut state = self.state.lock();
        assert!(
            state.configuration.is_some(),
            "{} was raised before it was configured",
            self.name
        );

        // A stalled pin can still be raised once, see `PinOps::mask`.
        if !state.stalled {
            // Every sink handles the interrupt, as several devices on a
            // shared line may need it.
            let mut acked = false;
            for sink in state.sinks.iter() {
                acked |= sink.handler.handle() == IrqStatus::Acked;
            }
            if !acked {
                if state.strategy.contains(Strategy::MASKABLE) {
                    klog::warn!("No sink acknowledged {}, masking it", self.name);
                    state.stalled = true;
                    self.ops.mask();
                } else {
                    klog::warn!("No sink acknowledged {}, which cannot be masked", self.name);
                }
            }
        }

        if state.strategy.contains(Strategy::END_OF_INTERRUPT) {
            self.ops.end_of_interrupt();
        }
    }
}

/// Whether a sink handled an interrupt, see [`IrqHandler::handle`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrqStatus {
    /// The interrupt was meant for the sink, which handled it.
    Acked,
    /// The interrupt was not meant for the sink, e.g. on a shared line.
    Nacked,
}

/// Handles the interrupts of an [`IrqSink`].
pub trait IrqHandler: Sync {
    /// Handles an interrupt of the pin that the sink is attached to.
    ///
    /// It runs with interrupts disabled and the lock of the pin held, so it
    /// must not block or switch to another thread, e.g. to preempt, but
    /// only ask for that to happen once the interrupt is handled. It must
    /// not attach or detach sinks of its pin, which would deadlock.
    fn handle(&self) -> IrqStatus;
}

impl<F: Fn() -> IrqStatus + Sync> IrqHandler for F {
    fn handle(&self) -> IrqStatus {
        self()
    }
}

/// A consumer of the interrupts of an [`IrqPin`], which several of them can
/// share.
pub struct IrqSink {
    links: Links<IrqSink>,
    name: &'static str,
    handler: &'static dyn IrqHandler,
    /// The pin the sink is attached to, or null. Only changed with the lock
    /// of a pin held: from null when attaching to it, and to null when
    /// detaching from it.
    pin: AtomicPtr<IrqPin>,
}

/// SAFETY: The links are only used with the lock of the pin held, which the
/// sink is attached to.
unsafe impl Sync for IrqSink {}

/// SAFETY: The links are only returned for the default tag.
unsafe impl Node for IrqSink {
    fn links(&self) -> &Links<Self> {
        &self.links
    }
}

impl IrqSink {
    /// Returns a sink that is not attached to any pin, which hands its
    /// interrupts to `handler`.
    pub const fn new(name: &'static str, handler: &'static dyn IrqHandler) -> Self {
        Self {
            links: Links::new(),
            name,
            handler,
            pin: AtomicPtr::new(core::ptr::null_mut()),
        }
    }

    /// Returns the name of the sink, for diagnostics.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Detaches the sink from its pin, see [`IrqPin::attach`].
    ///
    /// # Panics
    ///
    /// Panics if the sink is not attached.
    pub fn detach(&self) {
        let pin = self.pin.load(Ordering::Acquire);
        // SAFETY: Pins are static.
        let pin = unsafe { pin.as_ref() }.expect("the sink is not attached");
        pin.detach(self);
    }
}
