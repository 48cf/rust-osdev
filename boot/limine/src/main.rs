#![no_std]
#![no_main]

#[cfg(target_arch = "x86_64")]
mod debugcon;
mod framebuffer;
mod memory;
#[cfg(target_arch = "x86_64")]
mod mp;
mod paging;
mod requests;

// Built-in modules, which are only linked if referred to.
use fbcon as _;
use ns16550 as _;

use core::{
    panic::PanicInfo,
    sync::atomic::{AtomicBool, Ordering},
};

use cpu::{Arch, Cpu};

use crate::requests::{BASE_REVISION, HHDM};

#[unsafe(no_mangle)]
extern "C" fn _start() -> ! {
    // SAFETY: This is the boot CPU, and nothing ran before.
    unsafe { percpu::init_cpu(0) };
    // SAFETY: This is the boot CPU, the per-CPU region was just set up.
    unsafe { arch::init_boot_cpu() };

    #[cfg(target_arch = "x86_64")]
    debugcon::register();

    assert!(BASE_REVISION.is_supported());

    let hhdm = HHDM
        .response()
        .expect("the bootloader did not report the HHDM");
    // SAFETY: Limine maps all RAM at the HHDM, see the base revision, and
    // nothing used the direct map yet.
    unsafe { mm::set_direct_map(hhdm.offset as usize) };

    init::run(None);
    module::init_builtin();

    Arch::halt_loop();
}

#[panic_handler]
fn panic_handler(info: &PanicInfo) -> ! {
    static PANICKING: AtomicBool = AtomicBool::new(false);

    Arch::disable_interrupts();

    // A panic while handling a panic, e.g. in a console, would only recurse.
    if PANICKING.swap(true, Ordering::Relaxed) {
        Arch::halt_loop();
    }

    smp::stop_others();

    klog::error!("{}", info.message());
    if let Some(location) = info.location() {
        klog::error!("Kernel panic at {}:{}", location.file(), location.line());
    } else {
        klog::error!("Kernel panic at unknown location");
    }

    // SAFETY: Interrupts are disabled, and the other CPUs are stopped, so
    // nothing else runs from here on. A CPU that did not stop in time may
    // still print, which is the lesser evil than printing nothing.
    unsafe { klog::console::panic_flush() };

    Arch::halt_loop();
}
