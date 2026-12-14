#![no_std]
#![no_main]

#[cfg(target_arch = "x86_64")]
mod debugcon;
mod requests;

use core::panic::PanicInfo;

use arch::{Arch, Cpu};

use crate::requests::BASE_REVISION;

#[unsafe(no_mangle)]
extern "C" fn _start() -> ! {
    klog::info!("printed before the register call :)");

    #[cfg(target_arch = "x86_64")]
    debugcon::register();

    assert!(BASE_REVISION.is_supported());

    klog::info!("kernel booting");

    Arch::halt_loop();
}

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    Arch::halt_loop();
}
