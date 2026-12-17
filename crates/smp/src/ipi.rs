use core::sync::atomic::{AtomicBool, Ordering};

use cpu::{Arch, Cpu};
use percpu::Cpus;
use sync::Once;
use time::Duration;

/// How long [`stop_others`] waits for the other CPUs to stop.
const STOP_TIMEOUT: Duration = Duration::from_millis(100);

/// What an inter-processor interrupt asks the CPUs it is sent to to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ipi {
    /// Remove cached translations, with the [handler](set_handler) that the
    /// memory management sets.
    Shootdown,
    /// Stop for good, e.g. as another CPU panics, see [`stop_others`].
    /// Only once [`is_stopping`], as architectures may send it like other
    /// interrupts that they have to tell apart, e.g. NMIs on x86-64.
    ///
    /// This is a best effort: on some architectures, a CPU only stops once
    /// it enables interrupts.
    Stop,
}

impl Ipi {
    /// The IPIs that need a [handler](set_handler).
    const HANDLED: usize = 1;

    /// Returns the position of the handler of `ipi` in [`HANDLERS`].
    ///
    /// # Panics
    ///
    /// Panics for [`Self::Stop`], which has no handler.
    fn handler_index(self) -> usize {
        match self {
            Ipi::Shootdown => 0,
            Ipi::Stop => panic!("stopping needs no handler"),
        }
    }
}

/// The CPUs that an IPI is sent to, of the ones that are [online](crate::online).
///
/// Each architecture can address all of them, and may send some more
/// efficiently than to each CPU on its own.
#[derive(Clone, Copy)]
pub enum Target<'a> {
    /// The current CPU.
    This,
    /// The CPU with this index.
    Cpu(usize),
    /// The CPUs in the set. A set that changes while the IPI is sent, e.g.
    /// an [`AtomicCpuSet`](percpu::AtomicCpuSet), may be read at any time
    /// until then, so that CPUs that are removed meanwhile may be skipped.
    Set(&'a dyn Cpus),
    /// All CPUs, including the current one.
    All,
    /// All CPUs, except the current one.
    Others,
}

impl Target<'_> {
    /// Returns whether the target includes the CPU with `index`, whether or
    /// not it is online.
    pub fn contains(&self, index: usize) -> bool {
        match *self {
            Self::This => index == percpu::index(),
            Self::Cpu(cpu) => index == cpu,
            Self::Set(set) => set.contains(index),
            Self::All => true,
            Self::Others => index != percpu::index(),
        }
    }

    /// Returns the online CPUs that the target includes.
    pub fn cpus(&self) -> impl Iterator<Item = usize> {
        crate::online()
            .load()
            .into_iter()
            .filter(|&index| self.contains(index))
    }
}

/// Sends IPIs, which [`send_ipi`] uses once it is [registered](register_ipi_source).
pub trait IpiSource: Sync {
    /// Sends `ipi` to the [CPUs](Target::cpus) of `target`, which then call
    /// [`received`]. May also send [`Ipi::Stop`] to CPUs that are not online.
    fn send(&self, target: Target<'_>, ipi: Ipi);
}

static SOURCE: Once<&'static dyn IpiSource> = Once::new();

/// Called by [`received`] for each IPI but [`Ipi::Stop`], by its position.
static HANDLERS: [Once<fn()>; Ipi::HANDLED] = [const { Once::new() }];

/// Set once a CPU sends [`Ipi::Stop`].
static STOPPING: AtomicBool = AtomicBool::new(false);

/// Makes [`send_ipi`] use `source`.
///
/// # Panics
///
/// Panics if a source is already registered.
pub fn register_ipi_source(source: &'static dyn IpiSource) {
    SOURCE.set(source);
}

/// Makes [`received`] call `handler` for `ipi`.
///
/// # Panics
///
/// Panics if `ipi` is [`Ipi::Stop`], which needs no handler, or if it
/// already has one.
pub fn set_handler(ipi: Ipi, handler: fn()) {
    HANDLERS[ipi.handler_index()].set(handler);
}

/// Sends `ipi` to the [CPUs](Target::cpus) of `target`, without waiting for
/// them to handle it.
///
/// # Panics
///
/// Panics if `target` includes online CPUs and no source is
/// [registered](register_ipi_source).
pub fn send_ipi(target: Target<'_>, ipi: Ipi) {
    if ipi == Ipi::Stop {
        STOPPING.store(true, Ordering::SeqCst);
    }
    if target.cpus().next().is_none() {
        return;
    }
    SOURCE
        .try_get()
        .expect("IPIs are sent without an IPI source")
        .send(target, ipi);
}

/// Sends [`Ipi::Stop`] to the other CPUs, and waits until the online ones
/// stopped, or for a while if some do not.
pub fn stop_others() {
    send_ipi(Target::Others, Ipi::Stop);
    let deadline = time::now() + STOP_TIMEOUT;
    while !crate::others().is_empty() && time::now() < deadline {
        core::hint::spin_loop();
    }
}

/// Returns whether a CPU sent [`Ipi::Stop`], so that a CPU that receives
/// one stops.
pub fn is_stopping() -> bool {
    STOPPING.load(Ordering::SeqCst)
}

/// Handles `ipi`, which the current CPU received. Called by the
/// architecture.
///
/// Never returns for [`Ipi::Stop`], which takes the CPU offline.
///
/// # Panics
///
/// Panics if `ipi` has no [handler](set_handler).
pub fn received(ipi: Ipi) {
    if ipi == Ipi::Stop {
        Arch::disable_interrupts();
        crate::online().remove(percpu::index());
        Arch::halt_loop();
    }
    let handler = HANDLERS[ipi.handler_index()]
        .try_get()
        .unwrap_or_else(|| panic!("{ipi:?} was received without a handler"));
    handler();
}
