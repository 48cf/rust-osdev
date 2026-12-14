use core::sync::atomic::{AtomicBool, Ordering};
use std::{string::String, sync::Mutex};

use crate::{
    Level, Ring,
    console::{Console, ConsoleFlags, Consoles, Sink},
};

/// A [`Sink`] that collects everything written to it.
struct Collect(Mutex<String>);

impl Collect {
    const fn new() -> Self {
        Self(Mutex::new(String::new()))
    }

    fn take(&self) -> String {
        core::mem::take(&mut self.0.lock().unwrap())
    }
}

impl Sink for Collect {
    fn write_str(&self, s: &str) {
        self.0.lock().unwrap().push_str(s);
    }
}

/// Returns a new `&'static` [`Console`] for a `&'static` [`Sink`].
macro_rules! console {
    ($sink:expr) => {
        console!("test", ConsoleFlags::empty(), $sink)
    };
    ($name:literal, $flags:expr, $sink:expr) => {{
        static CONSOLE: Console = Console::new($name, $flags, $sink);
        &CONSOLE
    }};
}

#[test]
fn register_prints_the_backlog() {
    static RING: Ring<64> = Ring::new();
    static CONSOLES: Consoles = Consoles::new();
    static SINK: Collect = Collect::new();

    RING.write(Level::Info, format_args!("early"));
    RING.write(Level::Warn, format_args!("boot"));

    CONSOLES.register(&RING, console!(&SINK));
    let expected = "[INFO ] early\n[WARN ] boot\n[INFO ] Enabled console \"test\"\n";
    assert_eq!(SINK.take(), expected);
}

#[test]
fn flush_prints_to_all_consoles() {
    static RING: Ring<64> = Ring::new();
    static CONSOLES: Consoles = Consoles::new();
    static FIRST: Collect = Collect::new();
    static SECOND: Collect = Collect::new();

    CONSOLES.register(&RING, console!(&FIRST));
    CONSOLES.register(&RING, console!(&SECOND));
    FIRST.take();
    SECOND.take();

    RING.write(Level::Error, format_args!("oops {}", 1));
    CONSOLES.flush(&RING);

    for sink in [&FIRST, &SECOND] {
        assert_eq!(sink.take(), "[ERROR] oops 1\n");
    }
}

#[test]
fn lost_records_are_reported() {
    static RING: Ring<8> = Ring::new();
    static CONSOLES: Consoles = Consoles::new();
    static SINK: Collect = Collect::new();

    CONSOLES.register(&RING, console!(&SINK));
    SINK.take();

    // Each record takes two words, so the first two are overwritten.
    for i in 0..6 {
        RING.write(Level::Info, format_args!("{i}"));
    }
    CONSOLES.flush(&RING);

    let expected = "[2 record(s) lost]\n[INFO ] 2\n[INFO ] 3\n[INFO ] 4\n[INFO ] 5\n";
    assert_eq!(SINK.take(), expected);
}

/// A [`Sink`] that writes a record into the ring the first time it is used
/// after being armed, while its consoles are locked.
struct Nested {
    ring: &'static Ring<64>,
    consoles: &'static Consoles,
    armed: AtomicBool,
    collect: Collect,
}

impl Sink for Nested {
    fn write_str(&self, s: &str) {
        if self.armed.swap(false, Ordering::Relaxed) {
            self.ring.write(Level::Info, format_args!("nested"));
            // Fails to get the lock, so the outer flush prints the record.
            self.consoles.flush(self.ring);
        }
        self.collect.write_str(s);
    }
}

#[test]
fn records_written_while_flushing_are_printed() {
    static RING: Ring<64> = Ring::new();
    static CONSOLES: Consoles = Consoles::new();
    static FIRST: Collect = Collect::new();
    static NESTED: Nested = Nested {
        ring: &RING,
        consoles: &CONSOLES,
        armed: AtomicBool::new(false),
        collect: Collect::new(),
    };

    CONSOLES.register(&RING, console!(&FIRST));
    CONSOLES.register(&RING, console!(&NESTED));
    FIRST.take();
    NESTED.collect.take();
    NESTED.armed.store(true, Ordering::Relaxed);

    RING.write(Level::Info, format_args!("outer"));
    CONSOLES.flush(&RING);

    // The nested record is written after the first console finished, so it
    // only gets printed there because the flush checks again after unlocking.
    let expected = "[INFO ] outer\n[INFO ] nested\n";
    assert_eq!(FIRST.take(), expected);
    assert_eq!(NESTED.collect.take(), expected);
}

#[test]
#[should_panic = "already linked"]
fn register_twice() {
    static RING: Ring<64> = Ring::new();
    static CONSOLES: Consoles = Consoles::new();
    static SINK: Collect = Collect::new();

    let console = console!(&SINK);
    CONSOLES.register(&RING, console);
    CONSOLES.register(&RING, console);
}

#[test]
fn panic_flush_ignores_the_lock() {
    static RING: Ring<64> = Ring::new();
    static CONSOLES: Consoles = Consoles::new();
    static SINK: Collect = Collect::new();

    CONSOLES.register(&RING, console!(&SINK));
    SINK.take();

    CONSOLES.leak_lock();
    RING.write(Level::Error, format_args!("panicked"));
    CONSOLES.flush(&RING);
    assert_eq!(SINK.take(), "");

    // SAFETY: Nothing else uses these consoles.
    unsafe { CONSOLES.panic_flush(&RING) };
    assert_eq!(SINK.take(), "[ERROR] panicked\n");
}

#[test]
fn unregister_stops_printing() {
    static RING: Ring<64> = Ring::new();
    static CONSOLES: Consoles = Consoles::new();
    static FIRST: Collect = Collect::new();
    static SECOND: Collect = Collect::new();

    let first = console!(&FIRST);
    CONSOLES.register(&RING, first);
    CONSOLES.register(&RING, console!(&SECOND));
    assert!(CONSOLES.unregister(first));
    assert!(!CONSOLES.unregister(first));
    FIRST.take();
    SECOND.take();

    RING.write(Level::Info, format_args!("after"));
    CONSOLES.flush(&RING);
    assert_eq!(FIRST.take(), "");
    assert_eq!(SECOND.take(), "[INFO ] after\n");
}

#[test]
fn registering_again_prints_the_backlog_again() {
    static RING: Ring<64> = Ring::new();
    static CONSOLES: Consoles = Consoles::new();
    static SINK: Collect = Collect::new();

    let console = console!(&SINK);
    RING.write(Level::Info, format_args!("early"));
    CONSOLES.register(&RING, console);
    assert!(CONSOLES.unregister(console));
    SINK.take();

    // Prints the line from registering it the first time too.
    CONSOLES.register(&RING, console);
    let expected = "[INFO ] early\n\
                    [INFO ] Enabled console \"test\"\n\
                    [INFO ] Enabled console \"test\"\n";
    assert_eq!(SINK.take(), expected);
}

#[test]
fn boot_consoles_are_disabled_by_a_real_console() {
    static RING: Ring<64> = Ring::new();
    static CONSOLES: Consoles = Consoles::new();
    static FIRST: Collect = Collect::new();
    static SECOND: Collect = Collect::new();
    static REAL: Collect = Collect::new();

    CONSOLES.register(&RING, console!("first", ConsoleFlags::BOOT, &FIRST));
    CONSOLES.register(&RING, console!("second", ConsoleFlags::BOOT, &SECOND));
    RING.write(Level::Info, format_args!("early"));
    CONSOLES.register(&RING, console!("real", ConsoleFlags::empty(), &REAL));
    RING.write(Level::Info, format_args!("late"));
    CONSOLES.flush(&RING);

    // The boot consoles print the record that was not flushed yet.
    let boot = "[INFO ] Enabled boot console \"first\"\n\
                [INFO ] Enabled boot console \"second\"\n\
                [INFO ] early\n";
    for sink in [&FIRST, &SECOND] {
        assert_eq!(sink.take(), boot);
    }
    let expected = "[INFO ] Enabled boot console \"first\"\n\
                    [INFO ] Enabled boot console \"second\"\n\
                    [INFO ] early\n\
                    [INFO ] Disabled boot console \"first\"\n\
                    [INFO ] Disabled boot console \"second\"\n\
                    [INFO ] Enabled console \"real\"\n\
                    [INFO ] late\n";
    assert_eq!(REAL.take(), expected);
}

#[test]
fn boot_consoles_are_ignored_after_a_real_console() {
    static RING: Ring<64> = Ring::new();
    static CONSOLES: Consoles = Consoles::new();
    static BOOT: Collect = Collect::new();
    static REAL: Collect = Collect::new();

    CONSOLES.register(&RING, console!("real", ConsoleFlags::empty(), &REAL));
    let boot = console!("boot", ConsoleFlags::BOOT, &BOOT);
    CONSOLES.register(&RING, boot);
    RING.write(Level::Info, format_args!("late"));
    CONSOLES.flush(&RING);

    assert_eq!(BOOT.take(), "");
    assert_eq!(
        REAL.take(),
        "[INFO ] Enabled console \"real\"\n\
         [INFO ] Ignored boot console \"boot\"\n\
         [INFO ] late\n"
    );
    assert!(!CONSOLES.unregister(boot));
}
