use arch::x86_64::port::Port;
use klog::console::{Console, ConsoleFlags};

use crate::{Registers, Uart};

/// Registers at consecutive I/O ports.
pub struct PortRegisters {
    base: u16,
}

impl PortRegisters {
    /// # Safety
    ///
    /// The caller ensures that the 8 ports from `base` on belong to a
    /// UART, or to nothing, so that accessing them cannot violate
    /// memory safety.
    const unsafe fn new(base: u16) -> Self {
        Self { base }
    }

    fn port(&self, reg: u8) -> Port<u8> {
        // SAFETY: The register is one of the ports ensured by the caller of
        // `new`.
        unsafe { Port::new(self.base + u16::from(reg)) }
    }
}

impl Registers for PortRegisters {
    fn read(&self, reg: u8) -> u8 {
        self.port(reg).read()
    }

    fn write(&self, reg: u8, value: u8) {
        self.port(reg).write(value);
    }
}

/// Returns the UART of a legacy COM port at `base`.
const fn com(base: u16) -> Uart<PortRegisters> {
    // SAFETY: The legacy COM ports either belong to a UART or nothing.
    Uart::new(unsafe { PortRegisters::new(base) })
}

static UARTS: [Uart<PortRegisters>; 4] = [com(0x3f8), com(0x2f8), com(0x3e8), com(0x2e8)];
static CONSOLES: [Console; 4] = [
    Console::new("com1", ConsoleFlags::empty(), &UARTS[0]),
    Console::new("com2", ConsoleFlags::empty(), &UARTS[1]),
    Console::new("com3", ConsoleFlags::empty(), &UARTS[2]),
    Console::new("com4", ConsoleFlags::empty(), &UARTS[3]),
];

/// Sets up the COM ports that work and registers their consoles, returns
/// how many there are.
pub fn probe() -> usize {
    let mut found = 0;
    for (uart, console) in UARTS.iter().zip(&CONSOLES) {
        if uart.init() {
            klog::console::register(console);
            found += 1;
        }
    }
    found
}
