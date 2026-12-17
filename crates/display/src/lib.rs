#![no_std]

#[cfg(test)]
extern crate std;

mod framebuffer;
#[cfg(test)]
mod tests;

use sync::Spinlock;

pub use framebuffer::{Channel, Framebuffer, FramebufferError, PixelFormat};

/// The framebuffer that the firmware or bootloader set up, until a driver
/// takes it.
static BOOT_FRAMEBUFFER: Spinlock<Option<Framebuffer>> = Spinlock::new(None);

/// Makes `framebuffer` the one that was set up at boot, for a driver to
/// [take](take_boot_framebuffer), e.g. to show the log on it.
///
/// # Panics
///
/// Panics if there already is one.
pub fn set_boot_framebuffer(framebuffer: Framebuffer) {
    let mut boot = BOOT_FRAMEBUFFER.lock();
    assert!(boot.is_none(), "there already is a boot framebuffer");
    *boot = Some(framebuffer);
}

/// Returns the framebuffer that was set up at boot, if there is one and no
/// driver took it already.
pub fn take_boot_framebuffer() -> Option<Framebuffer> {
    BOOT_FRAMEBUFFER.lock().take()
}
