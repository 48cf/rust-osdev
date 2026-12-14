#![no_std]

#[cfg(test)]
extern crate std;

#[cfg(all(target_arch = "x86_64", target_os = "none"))]
mod legacy;
#[cfg(test)]
mod tests;

use base::Errno;
use klog::console::Sink;

/// The registers, as offsets from the first one.
mod reg {
    /// Receive and transmit holding register.
    pub const DATA: u8 = 0;
    /// Interrupt enable register.
    pub const IER: u8 = 1;
    /// Low byte of the baud rate divisor, while [`LCR_DLAB`] is set.
    ///
    /// [`LCR_DLAB`]: super::LCR_DLAB
    pub const DLL: u8 = 0;
    /// High byte of the baud rate divisor, while [`LCR_DLAB`] is set.
    ///
    /// [`LCR_DLAB`]: super::LCR_DLAB
    pub const DLM: u8 = 1;
    /// FIFO control register.
    pub const FCR: u8 = 2;
    /// Line control register.
    pub const LCR: u8 = 3;
    /// Modem control register.
    pub const MCR: u8 = 4;
    /// Line status register.
    pub const LSR: u8 = 5;
}

/// Makes [`reg::DLL`] and [`reg::DLM`] accessible.
const LCR_DLAB: u8 = 1 << 7;
/// 8 data bits, no parity, one stop bit.
const LCR_8N1: u8 = 0b11;
/// Enables and clears the FIFOs, with an interrupt after 14 bytes.
const FCR_ENABLE: u8 = 0xc7;
/// Sets DTR, RTS and both auxiliary outputs, of which OUT2 enables IRQs.
const MCR_NORMAL: u8 = 0x0f;
/// Loops the output back to the input, for testing the UART.
const MCR_LOOPBACK: u8 = 1 << 4;
/// A received byte is ready.
const LSR_DATA_READY: u8 = 1 << 0;
/// The transmit holding register is empty.
const LSR_THR_EMPTY: u8 = 1 << 5;

/// The baud rate divisor for 115200 baud.
const DIVISOR: u16 = 1;

/// How often to poll for the byte sent in loopback mode before giving up.
const LOOPBACK_POLLS: usize = 1000;

/// Access to the registers of a UART, e.g. through I/O ports or MMIO.
pub trait Registers: Sync {
    fn read(&self, reg: u8) -> u8;
    fn write(&self, reg: u8, value: u8);
}

/// An NS16550-compatible UART.
pub struct Uart<R> {
    regs: R,
}

impl<R: Registers> Uart<R> {
    pub const fn new(regs: R) -> Self {
        Self { regs }
    }

    /// Sets the UART up for 115200 baud, 8N1, with FIFOs and interrupts
    /// disabled. Returns false if the UART does not work, as checked by
    /// sending a byte to itself.
    pub fn init(&self) -> bool {
        self.regs.write(reg::IER, 0);
        self.regs.write(reg::LCR, LCR_DLAB);
        let [low, high] = DIVISOR.to_le_bytes();
        self.regs.write(reg::DLL, low);
        self.regs.write(reg::DLM, high);
        self.regs.write(reg::LCR, LCR_8N1);
        self.regs.write(reg::FCR, FCR_ENABLE);

        self.regs.write(reg::MCR, MCR_NORMAL | MCR_LOOPBACK);
        let works = self.loopback(0xae);
        self.regs.write(reg::MCR, MCR_NORMAL);
        works
    }

    /// Sends a byte in loopback mode, returns whether it came back.
    fn loopback(&self, byte: u8) -> bool {
        self.regs.write(reg::DATA, byte);
        for _ in 0..LOOPBACK_POLLS {
            if self.regs.read(reg::LSR) & LSR_DATA_READY != 0 {
                return self.regs.read(reg::DATA) == byte;
            }
            core::hint::spin_loop();
        }
        false
    }

    /// Waits until the UART can take a byte, then sends it.
    pub fn write_byte(&self, byte: u8) {
        while self.regs.read(reg::LSR) & LSR_THR_EMPTY == 0 {
            core::hint::spin_loop();
        }
        self.regs.write(reg::DATA, byte);
    }
}

impl<R: Registers> Sink for Uart<R> {
    fn write_str(&self, s: &str) {
        for byte in s.bytes() {
            // Terminals expect a carriage return before a line feed.
            if byte == b'\n' {
                self.write_byte(b'\r');
            }
            self.write_byte(byte);
        }
    }
}

fn init() -> base::Result {
    #[cfg(all(target_arch = "x86_64", target_os = "none"))]
    if legacy::probe() > 0 {
        return Ok(());
    }

    Err(Errno::ENODEV)
}

module::module!(init);
