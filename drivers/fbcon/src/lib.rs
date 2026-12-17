#![no_std]

#[cfg(test)]
extern crate std;

mod console;
mod font;
#[cfg(test)]
mod tests;

use core::cell::UnsafeCell;

use base::Errno;
use klog::console::{Console as KlogConsole, ConsoleFlags, Sink};
use mm::{HEAP, Heap};
use sync::Once;

use crate::{console::Console, font::Font};

/// The font of screens narrower than [`LARGE_WIDTH`].
static SMALL_FONT: &[u8] = include_bytes!("../fonts/spleen-8x16.psfu");
/// The font of screens at least [`LARGE_WIDTH`] wide.
static LARGE_FONT: &[u8] = include_bytes!("../fonts/spleen-16x32.psfu");
/// The width in pixels from which [`LARGE_FONT`] is used.
const LARGE_WIDTH: usize = 2560;

/// The console that `init` sets up.
struct Shared(Once<UnsafeCell<Console<&'static Heap>>>);

// SAFETY: klog only calls the sink from one context at a time, see `Sink`,
// so the console is never accessed concurrently.
unsafe impl Sync for Shared {}

impl Sink for Shared {
    fn write_str(&self, s: &str) {
        if let Some(console) = self.0.try_get() {
            // SAFETY: Nothing else accesses the console, see above.
            unsafe { (*console.get()).write_str(s) };
        }
    }

    fn flush(&self) {
        if let Some(console) = self.0.try_get() {
            // SAFETY: See `write_str`.
            unsafe { (*console.get()).draw() };
        }
    }
}

static SHARED: Shared = Shared(Once::new());

static CONSOLE: KlogConsole = KlogConsole::new("fbcon", ConsoleFlags::empty(), &SHARED);

/// Shows the log on the boot framebuffer, as a console that prints all
/// records left in the log first.
fn init() -> base::Result {
    let framebuffer = display::take_boot_framebuffer().ok_or(Errno::ENODEV)?;
    let font = if framebuffer.width() >= LARGE_WIDTH {
        LARGE_FONT
    } else {
        SMALL_FONT
    };
    let font = Font::parse(font).expect("the built-in font is valid");
    let (width, height) = (framebuffer.width(), framebuffer.height());
    let console = Console::new(framebuffer, font, &HEAP).map_err(|_| Errno::ENOMEM)?;
    klog::info!(
        "Using the {width}x{height} framebuffer as a console of {}x{} characters",
        console.columns(),
        console.rows(),
    );
    SHARED.0.set(UnsafeCell::new(console));
    klog::console::register(&CONSOLE);
    Ok(())
}

module::module!(init);
