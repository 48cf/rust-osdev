use core::{arch::asm, marker::PhantomData};

/// A value that can be read from and written to an I/O port.
///
/// Implemented for [`u8`], [`u16`] and [`u32`], the sizes of `in` and `out`.
pub trait PortValue: Copy + private::Sealed {
    /// Reads a value from the port.
    ///
    /// # Safety
    ///
    /// See [`Port::new`].
    unsafe fn read(port: u16) -> Self;

    /// Writes a value to the port.
    ///
    /// # Safety
    ///
    /// See [`Port::new`].
    unsafe fn write(port: u16, value: Self);
}

mod private {
    pub trait Sealed {}

    impl Sealed for u8 {}
    impl Sealed for u16 {}
    impl Sealed for u32 {}
}

// Port I/O is not marked `nomem`, as devices may access memory in response,
// so the compiler must not move memory accesses across it.
macro_rules! impl_port_value {
    ($type:ty, $reg:tt) => {
        impl PortValue for $type {
            unsafe fn read(port: u16) -> Self {
                let value;
                // SAFETY: Ensured by the caller.
                unsafe {
                    asm!(
                        concat!("in ", $reg, ", dx"),
                        out($reg) value,
                        in("dx") port,
                        options(nostack, preserves_flags),
                    )
                };
                value
            }

            unsafe fn write(port: u16, value: Self) {
                // SAFETY: Ensured by the caller.
                unsafe {
                    asm!(
                        concat!("out dx, ", $reg),
                        in("dx") port,
                        in($reg) value,
                        options(nostack, preserves_flags),
                    )
                };
            }
        }
    };
}

impl_port_value!(u8, "al");
impl_port_value!(u16, "ax");
impl_port_value!(u32, "eax");

/// An I/O port that is read and written as a `T`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Port<T: PortValue> {
    port: u16,
    _value: PhantomData<fn(T) -> T>,
}

impl<T: PortValue> Port<T> {
    /// Creates a handle to the port at `port`.
    ///
    /// # Safety
    ///
    /// The caller ensures that reading and writing the port, any number of
    /// times and from any context, cannot violate memory safety, e.g. by
    /// starting DMA to arbitrary memory. Accessing a port may still change
    /// the state of a device in ways that other code does not expect.
    pub const unsafe fn new(port: u16) -> Self {
        Self {
            port,
            _value: PhantomData,
        }
    }

    /// Returns the address of the port.
    pub const fn port(self) -> u16 {
        self.port
    }

    /// Reads a value from the port.
    pub fn read(self) -> T {
        // SAFETY: Ensured by the caller of `new`.
        unsafe { T::read(self.port) }
    }

    /// Writes a value to the port.
    pub fn write(self, value: T) {
        // SAFETY: Ensured by the caller of `new`.
        unsafe { T::write(self.port, value) }
    }
}
