use cpu::x86_64::port::Port;

use crate::x86_64::exceptions::EXCEPTIONS;

// SAFETY: Programming the PICs does not access memory.
const PRIMARY_COMMAND: Port<u8> = unsafe { Port::new(0x20) };
// SAFETY: See `PRIMARY_COMMAND`.
const PRIMARY_DATA: Port<u8> = unsafe { Port::new(0x21) };
// SAFETY: See `PRIMARY_COMMAND`.
const SECONDARY_COMMAND: Port<u8> = unsafe { Port::new(0xa0) };
// SAFETY: See `PRIMARY_COMMAND`.
const SECONDARY_DATA: Port<u8> = unsafe { Port::new(0xa1) };

/// Starts initialization, which is followed by the three data words below.
const ICW1_INIT: u8 = 0x11;
/// The line of the primary PIC that the secondary one is cascaded to, as a
/// mask for the primary and as a number for the secondary.
const ICW3_PRIMARY: u8 = 1 << 2;
const ICW3_SECONDARY: u8 = 2;
/// 8086 mode, with normal EOIs.
const ICW4_8086: u8 = 0x01;

/// Where the PICs raise spurious interrupts, on their lines 7 and 15, once
/// they are remapped after the exceptions, see [`disable`].
pub const PIC_SPURIOUS_VECTORS: [u8; 2] = [EXCEPTIONS as u8 + 7, EXCEPTIONS as u8 + 15];

/// Remaps the PICs to the vectors right after the exceptions, and masks all
/// of their lines.
///
/// Firmware leaves the primary PIC on the vectors of exceptions, and masked
/// PICs still raise spurious interrupts on their lines 7 and 15, which then
/// arrive on [`PIC_SPURIOUS_VECTORS`] instead.
pub fn disable() {
    PRIMARY_COMMAND.write(ICW1_INIT);
    PRIMARY_DATA.write(EXCEPTIONS as u8);
    PRIMARY_DATA.write(ICW3_PRIMARY);
    PRIMARY_DATA.write(ICW4_8086);

    SECONDARY_COMMAND.write(ICW1_INIT);
    SECONDARY_DATA.write(EXCEPTIONS as u8 + 8);
    SECONDARY_DATA.write(ICW3_SECONDARY);
    SECONDARY_DATA.write(ICW4_8086);

    // Masks all lines.
    PRIMARY_DATA.write(0xff);
    SECONDARY_DATA.write(0xff);
}
