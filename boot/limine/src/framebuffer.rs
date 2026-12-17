use display::{Channel, Framebuffer, PixelFormat};
use limine::framebuffer::FRAMEBUFFER_RGB;

use crate::requests::FRAMEBUFFER;

/// Makes the first framebuffer that the bootloader set up the boot
/// framebuffer, for a driver to show something on.
fn find_framebuffer() {
    let Some(&framebuffer) = FRAMEBUFFER
        .response()
        .and_then(|response| response.framebuffers().first())
    else {
        klog::info!("The bootloader set up no framebuffer");
        return;
    };
    if framebuffer.memory_model != FRAMEBUFFER_RGB {
        klog::warn!(
            "Ignoring the framebuffer, as its memory model {} is unknown",
            framebuffer.memory_model
        );
        return;
    }

    let format = PixelFormat {
        bits_per_pixel: framebuffer.bpp,
        red: Channel {
            shift: framebuffer.red_mask_shift,
            size: framebuffer.red_mask_size,
        },
        green: Channel {
            shift: framebuffer.green_mask_shift,
            size: framebuffer.green_mask_size,
        },
        blue: Channel {
            shift: framebuffer.blue_mask_shift,
            size: framebuffer.blue_mask_size,
        },
    };
    // SAFETY: The address is in the direct map, which is at the same place
    // as the bootloader's and maps framebuffers write-combining, see
    // `paging`, and nothing else uses the framebuffer.
    let result = unsafe {
        Framebuffer::new(
            framebuffer.address().cast(),
            framebuffer.width as usize,
            framebuffer.height as usize,
            framebuffer.pitch as usize,
            format,
        )
    };
    match result {
        Ok(framebuffer) => display::set_boot_framebuffer(framebuffer),
        Err(error) => klog::warn!("Ignoring the framebuffer, as it is unsupported: {error:?}"),
    }
}

init::task! {
    name: "limine.find-framebuffer",
    requires: [&mm::KERNEL_TABLES_READY],
    run: find_framebuffer,
}
