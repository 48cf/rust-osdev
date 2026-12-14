#![no_std]
#![no_main]

mod requests;

use core::panic::PanicInfo;

use arch::{Arch, Cpu};

use crate::requests::BASE_REVISION;

#[unsafe(no_mangle)]
extern "C" fn _start() -> ! {
    assert!(BASE_REVISION.is_supported());

    Arch::halt_loop();
}

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    Arch::halt_loop();
}
