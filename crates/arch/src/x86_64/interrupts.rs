use core::{
    arch::naked_asm,
    sync::atomic::{AtomicPtr, Ordering},
};

use irq::IrqPin;
use sync::IrqSpinlock;

use crate::x86_64::{entry::entry, exceptions::EXCEPTIONS, pic::PIC_SPURIOUS_VECTORS};

/// The number of interrupt vectors, which follow the exceptions.
const VECTORS: usize = 256 - EXCEPTIONS;

/// The vector of spurious interrupts of the local APIC. Its low four bits
/// are set, as older CPUs force them to 1.
const SPURIOUS_VECTOR: u8 = 0xff;

macro_rules! stub {
    ($high:literal, $low:literal) => {{
        #[unsafe(naked)]
        unsafe extern "C" fn stub() {
            naked_asm!(
                "push 0",
                concat!("push 0x", $high, $low),
                "jmp {entry}",
                entry = sym entry,
            );
        }
        stub as unsafe extern "C" fn()
    }};
}

macro_rules! row {
    ($high:literal) => {
        [
            stub!($high, "0"),
            stub!($high, "1"),
            stub!($high, "2"),
            stub!($high, "3"),
            stub!($high, "4"),
            stub!($high, "5"),
            stub!($high, "6"),
            stub!($high, "7"),
            stub!($high, "8"),
            stub!($high, "9"),
            stub!($high, "a"),
            stub!($high, "b"),
            stub!($high, "c"),
            stub!($high, "d"),
            stub!($high, "e"),
            stub!($high, "f"),
        ]
    };
}

/// The entry stubs of the interrupt vectors, in rows of 16.
pub static STUBS: [[unsafe extern "C" fn(); 16]; VECTORS / 16] = [
    row!("2"),
    row!("3"),
    row!("4"),
    row!("5"),
    row!("6"),
    row!("7"),
    row!("8"),
    row!("9"),
    row!("a"),
    row!("b"),
    row!("c"),
    row!("d"),
    row!("e"),
    row!("f"),
];

/// What a vector is used for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    Free,
    /// Allocated, but not linked to a pin yet.
    Allocated,
    /// Linked to a pin that any CPU may raise, see [`link_global`].
    Global,
    /// Linked to a pin of each CPU, see [`link_local`].
    Local,
}

/// What the vectors are used for, by index, see [`index`].
static USES: IrqSpinlock<[Use; VECTORS]> = IrqSpinlock::new([Use::Free; VECTORS]);

/// The pins of the vectors that any CPU may raise, by index.
static GLOBAL_PINS: [AtomicPtr<IrqPin>; VECTORS] =
    [const { AtomicPtr::new(core::ptr::null_mut()) }; VECTORS];

percpu::percpu! {
    /// The pins of the vectors that only this CPU raises, by index.
    static LOCAL_PINS: [AtomicPtr<IrqPin>; VECTORS] =
        [const { AtomicPtr::new(core::ptr::null_mut()) }; VECTORS];
}

/// Returns the index of the interrupt vector `vector` in the tables.
///
/// # Panics
///
/// Panics if the vector is an exception.
fn index(vector: u8) -> usize {
    usize::from(vector)
        .checked_sub(EXCEPTIONS)
        .expect("the vector is an exception")
}

/// Allocates the lowest free vector, or returns [`None`] if all are in use.
///
/// The vector is reserved on all CPUs, which the EOI of level-triggered
/// interrupts needs, as the local APIC broadcasts it to the I/O APICs by
/// vector.
#[expect(dead_code)]
pub fn allocate() -> Option<u8> {
    let mut uses = USES.lock();
    let index = uses.iter().position(|&use_| use_ == Use::Free)?;
    uses[index] = Use::Allocated;
    Some((index + EXCEPTIONS) as u8)
}

/// Allocates `vector` on all CPUs, for interrupts whose vector matters, e.g.
/// because of its priority.
///
/// # Panics
///
/// Panics if the vector is an exception or already allocated.
pub fn allocate_fixed(vector: u8) {
    let mut uses = USES.lock();
    let use_ = &mut uses[index(vector)];
    assert!(
        *use_ == Use::Free,
        "vector {vector:#x} is already allocated"
    );
    *use_ = Use::Allocated;
}

/// Links the allocated `vector` to `pin` on all CPUs, for a pin that any CPU
/// may receive, e.g. a pin of an I/O APIC.
///
/// # Panics
///
/// Panics if the vector is not allocated, or already linked.
#[expect(dead_code)]
pub fn link_global(vector: u8, pin: &'static IrqPin) {
    let mut uses = USES.lock();
    let use_ = &mut uses[index(vector)];
    assert!(
        *use_ == Use::Allocated,
        "vector {vector:#x} is not allocated or is already linked"
    );
    *use_ = Use::Global;
    // Release, so that a CPU that finds the pin sees it initialized.
    GLOBAL_PINS[index(vector)].store(core::ptr::from_ref(pin).cast_mut(), Ordering::Release);
}

/// Links the allocated `vector` to `pin` on the current CPU, for a pin that
/// every CPU has its own of, e.g. a timer of its local APIC. Every CPU that
/// receives the vector links its own pin.
///
/// # Panics
///
/// Panics if the vector is not allocated, linked on all CPUs, or already
/// linked on the current CPU.
#[expect(dead_code)]
pub fn link_local(vector: u8, pin: &'static IrqPin) {
    let mut uses = USES.lock();
    let use_ = &mut uses[index(vector)];
    assert!(
        matches!(*use_, Use::Allocated | Use::Local),
        "vector {vector:#x} is not allocated or is linked globally"
    );
    *use_ = Use::Local;
    LOCAL_PINS.get()[index(vector)]
        .compare_exchange(
            core::ptr::null_mut(),
            core::ptr::from_ref(pin).cast_mut(),
            Ordering::Release,
            Ordering::Relaxed,
        )
        .expect("the vector is already linked on this CPU");
}

/// Reserves the vectors that are not allocated dynamically.
pub fn init() {
    for vector in PIC_SPURIOUS_VECTORS {
        allocate_fixed(vector);
    }
    allocate_fixed(SPURIOUS_VECTOR);
}

/// Dispatches an interrupt on `vector` to its pin.
///
/// Called by the entry stubs, with interrupts disabled.
pub fn handle(vector: u8) {
    let mut pin = LOCAL_PINS.get()[index(vector)].load(Ordering::Acquire);
    if pin.is_null() {
        pin = GLOBAL_PINS[index(vector)].load(Ordering::Acquire);
    }
    // SAFETY: Pins are static.
    match unsafe { pin.as_ref() } {
        Some(pin) => pin.raise(),
        None if PIC_SPURIOUS_VECTORS.contains(&vector) => {
            klog::debug!("Spurious interrupt of the legacy PIC on vector {vector:#x}");
        }
        None => klog::warn!("Interrupt on vector {vector:#x} has no pin"),
    }
}
