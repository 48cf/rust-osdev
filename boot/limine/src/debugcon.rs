use arch::x86_64::port::Port;
use klog::console::{Console, ConsoleFlags, Sink};

// SAFETY: Writing to the debug port only prints a character, if anything.
const PORT: Port<u8> = unsafe { Port::new(0xe9) };

struct DebugCon;

impl Sink for DebugCon {
    fn write_str(&self, s: &str) {
        for byte in s.bytes() {
            PORT.write(byte);
        }
    }
}

static CONSOLE: Console = Console::new("debugcon", ConsoleFlags::BOOT, &DebugCon);

/// Registers the debugcon console.
pub fn register() {
    klog::console::register(&CONSOLE);
}
