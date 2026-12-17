#![no_std]

mod ipi;

use percpu::{AtomicCpuSet, CpuSet};

pub use ipi::{
    Ipi, IpiSource, Target, is_stopping, received, register_ipi_source, send_ipi, set_handler,
    stop_others,
};

/// The CPUs that take IPIs.
static ONLINE: AtomicCpuSet = AtomicCpuSet::new();

/// Returns the CPUs that are online, i.e. take IPIs.
pub fn online() -> &'static AtomicCpuSet {
    &ONLINE
}

/// Returns the CPUs that are online, except the current one.
pub fn others() -> CpuSet {
    let mut others = ONLINE.load();
    others.remove(percpu::index());
    others
}

/// Marks the current CPU as online, once it takes IPIs, so that they are
/// sent to it.
pub fn set_online() {
    ONLINE.insert(percpu::index());
}
