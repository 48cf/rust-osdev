#![no_std]

#[cfg(test)]
extern crate std;

mod shim;

pub mod irq_spinlock;
pub mod lock;
pub mod mutex;
pub mod once;
pub mod park;
pub mod spinlock;
pub mod wait_queue;

pub use irq_spinlock::{IrqSpinlock, RawIrqSpinlock};
pub use lock::{LockGuard, Lockable, Locked};
pub use mutex::{Mutex, RawMutex};
pub use once::Once;
pub use park::Park;
pub use spinlock::{RawSpinlock, Spinlock};
pub use wait_queue::WaitQueue;

#[cfg(test)]
mod tests;
