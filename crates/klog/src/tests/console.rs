use core::sync::atomic::{AtomicBool, Ordering};
use std::{string::String, sync::Mutex};

use time::Instant;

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

    RING.write(Level::Info, Instant::BOOT, format_args!("early"));
    RING.write(Level::Warn, Instant::BOOT, format_args!("boot"));

    CONSOLES.register(&RING, console!(&SINK));
    let expected = "[  0.000000] early\n[  0.000000] \x1b[33mboot\x1b[0m\n[  0.000000] Enabled console \"test\"\n";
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

    RING.write(Level::Error, Instant::BOOT, format_args!("oops {}", 1));
    CONSOLES.flush(&RING);

    for sink in [&FIRST, &SECOND] {
        assert_eq!(sink.take(), "[  0.000000] \x1b[31moops 1\x1b[0m\n");
    }
}

/// A [`Sink`] that marks where it is flushed.
struct Flushed(Collect);

impl Sink for Flushed {
    fn write_str(&self, s: &str) {
        self.0.write_str(s);
    }

    fn flush(&self) {
        self.0.write_str("<flush>");
    }
}

#[test]
fn sinks_are_flushed_after_each_batch() {
    static RING: Ring<64> = Ring::new();
    static CONSOLES: Consoles = Consoles::new();
    static SINK: Flushed = Flushed(Collect::new());

    CONSOLES.register(&RING, console!(&SINK));
    SINK.0.take();

    RING.write(Level::Info, Instant::BOOT, format_args!("one"));
    RING.write(Level::Info, Instant::BOOT, format_args!("two"));
    CONSOLES.flush(&RING);
    CONSOLES.flush(&RING);

    assert_eq!(SINK.0.take(), "[  0.000000] one\n[  0.000000] two\n<flush>");
}

#[test]
fn lost_records_are_reported() {
    static RING: Ring<8> = Ring::new();
    static CONSOLES: Consoles = Consoles::new();
    static SINK: Collect = Collect::new();

    CONSOLES.register(&RING, console!(&SINK));
    SINK.take();

    // Each record takes three words, so the first four are overwritten.
    for i in 0..6 {
        RING.write(Level::Info, Instant::BOOT, format_args!("{i}"));
    }
    CONSOLES.flush(&RING);

    let expected = "[4 record(s) lost]\n[  0.000000] 4\n[  0.000000] 5\n";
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
            self.ring
                .write(Level::Info, Instant::BOOT, format_args!("nested"));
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

    RING.write(Level::Info, Instant::BOOT, format_args!("outer"));
    CONSOLES.flush(&RING);

    // The nested record is written after the first console finished, so it
    // only gets printed there because the flush checks again after unlocking.
    let expected = "[  0.000000] outer\n[  0.000000] nested\n";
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
    RING.write(Level::Error, Instant::BOOT, format_args!("panicked"));
    CONSOLES.flush(&RING);
    assert_eq!(SINK.take(), "");

    // SAFETY: Nothing else uses these consoles.
    unsafe { CONSOLES.panic_flush(&RING) };
    assert_eq!(SINK.take(), "[  0.000000] \x1b[31mpanicked\x1b[0m\n");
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

    RING.write(Level::Info, Instant::BOOT, format_args!("after"));
    CONSOLES.flush(&RING);
    assert_eq!(FIRST.take(), "");
    assert_eq!(SECOND.take(), "[  0.000000] after\n");
}

#[test]
fn registering_again_prints_the_backlog_again() {
    static RING: Ring<64> = Ring::new();
    static CONSOLES: Consoles = Consoles::new();
    static SINK: Collect = Collect::new();

    let console = console!(&SINK);
    RING.write(Level::Info, Instant::BOOT, format_args!("early"));
    CONSOLES.register(&RING, console);
    assert!(CONSOLES.unregister(console));
    SINK.take();

    // Prints the line from registering it the first time too.
    CONSOLES.register(&RING, console);
    let expected = "[  0.000000] early\n\
                    [  0.000000] Enabled console \"test\"\n\
                    [  0.000000] Enabled console \"test\"\n";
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
    RING.write(Level::Info, Instant::BOOT, format_args!("early"));
    CONSOLES.register(&RING, console!("real", ConsoleFlags::empty(), &REAL));
    RING.write(Level::Info, Instant::BOOT, format_args!("late"));
    CONSOLES.flush(&RING);

    // The boot consoles print the record that was not flushed yet.
    let boot = "[  0.000000] Enabled boot console \"first\"\n\
                [  0.000000] Enabled boot console \"second\"\n\
                [  0.000000] early\n";
    for sink in [&FIRST, &SECOND] {
        assert_eq!(sink.take(), boot);
    }
    let expected = "[  0.000000] Enabled boot console \"first\"\n\
                    [  0.000000] Enabled boot console \"second\"\n\
                    [  0.000000] early\n\
                    [  0.000000] Disabled boot console \"first\"\n\
                    [  0.000000] Disabled boot console \"second\"\n\
                    [  0.000000] Enabled console \"real\"\n\
                    [  0.000000] late\n";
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
    RING.write(Level::Info, Instant::BOOT, format_args!("late"));
    CONSOLES.flush(&RING);

    assert_eq!(BOOT.take(), "");
    assert_eq!(
        REAL.take(),
        "[  0.000000] Enabled console \"real\"\n\
         [  0.000000] Ignored boot console \"boot\"\n\
         [  0.000000] late\n"
    );
    assert!(!CONSOLES.unregister(boot));
}

#[test]
fn records_show_their_time_and_level() {
    static RING: Ring<64> = Ring::new();
    static CONSOLES: Consoles = Consoles::new();
    static SINK: Collect = Collect::new();

    CONSOLES.register(&RING, console!(&SINK));
    SINK.take();

    RING.write(
        Level::Error,
        Instant::from_nanos(1_234_567_890),
        format_args!("error"),
    );
    RING.write(
        Level::Warn,
        Instant::from_nanos(12_000_999),
        format_args!("warn"),
    );
    RING.write(
        Level::Info,
        Instant::from_nanos(999_999_999_999),
        format_args!("info"),
    );
    RING.write(
        Level::Debug,
        Instant::from_nanos(1_000),
        format_args!("debug"),
    );
    RING.write(
        Level::Trace,
        Instant::from_nanos(5_000_000_000_000),
        format_args!("trace"),
    );
    CONSOLES.flush(&RING);

    let expected = "[  1.234567] \x1b[31merror\x1b[0m\n\
                    [  0.012000] \x1b[33mwarn\x1b[0m\n\
                    [999.999999] info\n\
                    [  0.000001] \x1b[36mdebug\x1b[0m\n\
                    [5000.000000] \x1b[90mtrace\x1b[0m\n";
    assert_eq!(SINK.take(), expected);
}
