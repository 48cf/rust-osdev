#![no_std]

#[cfg(test)]
extern crate std;

// Miri does not support the symbols the linker defines around the sections.
#[cfg(all(test, not(miri)))]
mod tests;

mod cpu_set;

pub use cpu_set::{AtomicCpuSet, CpuSet, Cpus, Iter, MAX_CPUS};

use core::{
    cell::{Cell, UnsafeCell},
    marker::PhantomData,
    mem::MaybeUninit,
};

use cpu::{Arch, Cpu, LocalValue};

// Every CPU has a region with its own copy of the per-CPU variables, laid out
// like the `.percpu` section of the kernel image, which is the region of the
// boot CPU. The section is the last one of the image, so that the regions of
// the other CPUs can follow it.
//
// A CPU's local offset is the distance of its region from the section, so
// that adding it to the address of a variable in the section gives the
// address of the CPU's copy. This way, a [`Local`] variable is accessed with
// a single instruction, which cannot be split by moving to another CPU.

unsafe extern "C" {
    // The start and end of the sections, defined by the linker script of the
    // kernel, or by `tests.ld` in tests. Only their addresses are used.
    static __percpu_start: u8;
    static __percpu_end: u8;
    static __percpu_init_start: u8;
    static __percpu_init_end: u8;
}

/// A variable that every CPU has its own copy of, declared with [`percpu!`].
pub struct PerCpu<T> {
    /// Never used itself, only its copies in the regions.
    storage: UnsafeCell<MaybeUninit<T>>,
}

// SAFETY: The variable in the section is never accessed itself, and each CPU
// only accesses its own copy: through `get`, which requires `T: Sync` as the
// reference may outlive the CPU's use of it, or through `Local` accesses.
unsafe impl<T> Sync for PerCpu<T> {}

impl<T> PerCpu<T> {
    #[doc(hidden)]
    pub const fn uninit() -> Self {
        Self {
            storage: UnsafeCell::new(MaybeUninit::uninit()),
        }
    }

    /// Returns the offset of the variable in a region.
    fn offset(&'static self) -> usize {
        self.storage.get().addr() - (&raw const __percpu_start).addr()
    }

    /// Returns the copy of the variable in `region`.
    #[doc(hidden)]
    pub fn slot(&'static self, region: *mut u8) -> *mut T {
        region.wrapping_add(self.offset()).cast()
    }
}

impl<T: Sync> PerCpu<T> {
    /// Returns the current CPU's copy of the variable.
    ///
    /// The reference stays valid if the caller moves to another CPU later,
    /// but then refers to the copy of the CPU it was returned on.
    #[inline]
    pub fn get(&'static self) -> &'static T {
        let address = self.storage.get().addr().wrapping_add(OFFSET.read());
        // SAFETY: Every CPU sets up its region with `init_cpu` before running
        // any other code, which is required by `init_cpu`, and which
        // initialized the copy. The region is never freed, and the copy is
        // only accessed through shared references.
        unsafe { &*core::ptr::with_exposed_provenance::<T>(address) }
    }

    /// Returns the copy of the variable of the CPU with `index`, or [`None`]
    /// if that CPU's region is not set up.
    pub fn get_on(&'static self, index: usize) -> Option<&'static T> {
        if !SET_UP.contains(index) {
            return None;
        }
        // SAFETY: The CPU's region is set up, and the copy initialized, as
        // `init_cpu` added the CPU to `SET_UP` afterwards, which the acquiring
        // check above pairs with. The region is never freed, and the copy is
        // only accessed through shared references.
        Some(unsafe { &*self.slot(region(index)) })
    }
}

/// A value that the current CPU reads and writes with a single instruction,
/// see [`PerCpu::read`].
///
/// Not [`Sync`], so that there are no references to it.
#[repr(transparent)]
pub struct Local<T: LocalValue> {
    value: T,
    not_sync: PhantomData<Cell<()>>,
}

impl<T: LocalValue> Local<T> {
    pub const fn new(value: T) -> Self {
        Self {
            value,
            not_sync: PhantomData,
        }
    }
}

impl<T: LocalValue> PerCpu<Local<T>> {
    /// Reads the current CPU's copy of the variable.
    ///
    /// The read is a single instruction, so the value is the current CPU's
    /// even if the caller moves to another CPU right before or after it.
    #[inline]
    pub fn read(&'static self) -> T {
        // SAFETY: Every CPU sets up its region with `init_cpu` before running
        // any other code, which is required by `init_cpu`, and which
        // initialized the copy. Other CPUs never access it, and `Local` is
        // not `Sync`, so there are no references to it.
        unsafe { T::local_read(self.storage.get().cast()) }
    }

    /// Writes the current CPU's copy of the variable, with a single
    /// instruction like [`Self::read`].
    #[inline]
    pub fn write(&'static self, value: T) {
        // SAFETY: See `read`.
        unsafe { T::local_write(self.storage.get().cast(), value) };
    }
}

/// Declares variables that every CPU has its own copy of, see [`PerCpu`].
///
/// The initial value is written to the copy of each CPU when its region is
/// set up. Values in a [`Local`] are read and written with a single
/// instruction, see [`PerCpu::read`], others through a reference, see
/// [`PerCpu::get`].
///
/// ```no_run
/// use core::sync::atomic::{AtomicUsize, Ordering};
///
/// use percpu::Local;
///
/// struct Thread;
///
/// percpu::percpu! {
///     /// The thread running on the CPU.
///     static CURRENT: Local<*const Thread> = Local::new(core::ptr::null());
///
///     /// How often the CPU was interrupted.
///     static INTERRUPTS: AtomicUsize = AtomicUsize::new(0);
/// }
///
/// let current = CURRENT.read();
/// INTERRUPTS.get().fetch_add(1, Ordering::Relaxed);
/// ```
#[macro_export]
macro_rules! percpu {
    ($($(#[$attr:meta])* $vis:vis static $name:ident: $type:ty = $init:expr;)*) => {$(
        $(#[$attr])*
        #[unsafe(link_section = ".percpu")]
        $vis static $name: $crate::PerCpu<$type> = $crate::PerCpu::uninit();

        // See `module::module!` for why the static is in a constant.
        const _: () = {
            #[used]
            #[unsafe(link_section = ".percpu_init")]
            static INIT: $crate::Initializer = $crate::Initializer::new(|region| {
                // Outside of the `unsafe` block, so that it is checked.
                let value: $type = $init;
                // SAFETY: Ensured by the caller.
                unsafe { $name.slot(region).write(value) };
            });
        };
    )*};
}

/// Writes the initial value of a [`PerCpu`] variable to a region.
#[doc(hidden)]
pub struct Initializer {
    /// # Safety
    ///
    /// The caller ensures that the region is set up by `init_cpu`.
    init: unsafe fn(region: *mut u8),
}

// The linker scripts align the section to 8 bytes.
base::static_assert!(align_of::<Initializer>() <= 8);

impl Initializer {
    pub const fn new(init: unsafe fn(region: *mut u8)) -> Self {
        Self { init }
    }
}

/// The current CPU's local offset, see the start of this file.
#[unsafe(link_section = ".percpu")]
static OFFSET: PerCpu<Local<usize>> = PerCpu::uninit();

#[unsafe(link_section = ".percpu")]
static INDEX: PerCpu<Local<usize>> = PerCpu::uninit();

/// The CPUs whose regions are set up.
static SET_UP: AtomicCpuSet = AtomicCpuSet::new();

/// Returns the size of a region, which is a multiple of the page size.
pub fn region_size() -> usize {
    (&raw const __percpu_end).addr() - (&raw const __percpu_start).addr()
}

/// Returns where the region of the CPU with `index` is: the `.percpu` section
/// for the boot CPU, and right after it, in order of their indices, for the
/// other CPUs, so that the copies of any CPU can be found by its index.
///
/// Only the boot CPU's region is part of the kernel image, the others are
/// mapped before they are set up, see [`init_cpu`].
///
/// # Panics
///
/// Panics if the region would be beyond the end of the address space.
pub fn region(index: usize) -> *mut u8 {
    let address = index
        .checked_mul(region_size())
        .and_then(|offset| (&raw const __percpu_start).addr().checked_add(offset))
        .expect("the per-CPU region is beyond the address space");
    core::ptr::with_exposed_provenance_mut(address)
}

/// Returns the index of the current CPU.
pub fn index() -> usize {
    INDEX.read()
}

/// Sets up the [region](region()) of the CPU with `index`, and makes it the
/// current CPU's region. The boot CPU has index 0, whose region is the
/// `.percpu` section.
///
/// # Safety
///
/// The caller ensures that:
/// - the CPU's region is mapped to writable memory that stays mapped and is
///   not used otherwise, which holds for the boot CPU's in the kernel image,
/// - no other CPU uses the index, and
/// - this is called before the CPU runs any code that uses per-CPU variables,
///   and not again for this CPU.
///
/// # Panics
///
/// Panics if the index is not below [`MAX_CPUS`].
pub unsafe fn init_cpu(index: usize) {
    assert!(index < MAX_CPUS, "CPU {index} is beyond the maximum");
    let region = region(index);
    let offset = region
        .addr()
        .wrapping_sub((&raw const __percpu_start).addr());
    // SAFETY: The region is writable and not used otherwise, ensured by the
    // caller.
    unsafe {
        OFFSET.slot(region).write(Local::new(offset));
        INDEX.slot(region).write(Local::new(index));
    }

    let begin = (&raw const __percpu_init_start).cast::<Initializer>();
    let end = (&raw const __percpu_init_end).cast::<Initializer>();
    // SAFETY: The symbols mark the start and end of the same section, which
    // holds a whole number of `Initializer`s.
    let len = unsafe { end.offset_from_unsigned(begin) };
    // SAFETY: The section is an array of `Initializer`s: it only holds
    // statics of that type from `percpu!`, which the linker places without
    // padding, as a type's size is a multiple of its alignment.
    let initializers = unsafe { core::slice::from_raw_parts(begin, len) };
    for initializer in initializers {
        // SAFETY: The region is set up, ensured by the caller.
        unsafe { (initializer.init)(region) };
    }

    // The copies are found through addresses computed from the offset.
    region.expose_provenance();
    // SAFETY: No code on this CPU uses per-CPU variables yet, ensured by the
    // caller.
    unsafe { Arch::set_local_offset(offset) };
    SET_UP.insert(index);
}
