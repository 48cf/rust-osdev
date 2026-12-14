use std::{sync::Mutex, vec::Vec};

use klog::console::Sink;

use crate::{DIVISOR, LCR_DLAB, LSR_DATA_READY, LSR_THR_EMPTY, MCR_LOOPBACK, Registers, Uart, reg};

/// A simulated UART, which transmits instantly.
#[derive(Default)]
struct Fake(Mutex<State>);

#[derive(Default)]
struct State {
    lcr: u8,
    mcr: u8,
    divisor: [u8; 2],
    /// The byte sent to itself in loopback mode.
    received: Option<u8>,
    sent: Vec<u8>,
}

impl Registers for Fake {
    fn read(&self, reg: u8) -> u8 {
        let mut state = self.0.lock().unwrap();
        match reg {
            reg::DATA => state.received.take().unwrap_or(0),
            reg::LSR => {
                let ready = if state.received.is_some() {
                    LSR_DATA_READY
                } else {
                    0
                };
                LSR_THR_EMPTY | ready
            }
            _ => 0,
        }
    }

    fn write(&self, reg: u8, value: u8) {
        let mut state = self.0.lock().unwrap();
        let dlab = state.lcr & LCR_DLAB != 0;
        match reg {
            reg::DLL if dlab => state.divisor[0] = value,
            reg::DLM if dlab => state.divisor[1] = value,
            reg::DATA if state.mcr & MCR_LOOPBACK != 0 => state.received = Some(value),
            reg::DATA => state.sent.push(value),
            reg::LCR => state.lcr = value,
            reg::MCR => state.mcr = value,
            _ => {}
        }
    }
}

/// Nothing at the registers: reads return all ones, writes are ignored.
struct Missing;

impl Registers for Missing {
    fn read(&self, _reg: u8) -> u8 {
        0xff
    }

    fn write(&self, _reg: u8, _value: u8) {}
}

#[test]
fn init_sets_up_a_working_uart() {
    let uart = Uart::new(Fake::default());
    assert!(uart.init());

    let state = uart.regs.0.lock().unwrap();
    assert_eq!(u16::from_le_bytes(state.divisor), DIVISOR);
    assert_eq!(state.lcr & LCR_DLAB, 0);
    assert_eq!(state.mcr & MCR_LOOPBACK, 0);
    // The byte sent in loopback mode is not transmitted.
    assert!(state.sent.is_empty());
}

#[test]
fn init_fails_without_a_uart() {
    assert!(!Uart::new(Missing).init());
}

#[test]
fn lines_end_with_a_carriage_return() {
    let uart = Uart::new(Fake::default());
    assert!(uart.init());
    uart.write_str("a\nb\n");
    assert_eq!(uart.regs.0.lock().unwrap().sent, b"a\r\nb\r\n");
}
