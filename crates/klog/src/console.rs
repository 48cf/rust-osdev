use core::{
    cell::UnsafeCell,
    fmt::Write,
    ptr::NonNull,
    sync::atomic::{Ordering, fence},
};

use intrusive::{Links, List, Node};
use sync::Spinlock;
use time::Instant;

use crate::{Cursor, LOG, Level, MAX_LEN, Read, Ring, ring::seq_before};

/// An output device that a [`Console`] prints records to.
pub trait Sink: Sync {
    /// Writes a string, where lines end with `\n`.
    ///
    /// Only called by one context at a time, but possibly from interrupt
    /// handlers. Writing a record from here is fine, it is printed after
    /// the current one.
    fn write_str(&self, s: &str);

    /// Shows what was written since the last call, for a sink that buffers
    /// writes. Called after each batch of records, by the same contexts as
    /// [`Self::write_str`].
    fn flush(&self) {}
}

bitflags::bitflags! {
    /// Options of a [`Console`].
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ConsoleFlags: u8 {
        /// The console is only used while booting: it is disabled once a
        /// console without this flag is registered, and not registered if
        /// there already is one.
        const BOOT = 1 << 0;
    }
}

/// A [`Sink`] that can be [registered](register) to print [`LOG`].
pub struct Console {
    name: &'static str,
    flags: ConsoleFlags,
    links: Links<Console>,
    /// The next record to print, set when registering.
    cursor: UnsafeCell<Option<Cursor>>,
    sink: &'static dyn Sink,
}

/// SAFETY: The links and the cursor are only accessed while holding the
/// lock of the `Consoles` that the console is registered with. There is
/// only one outside of tests, as the type is private to the crate, so a
/// console is registered with at most one. The sink is [`Sync`] by itself.
unsafe impl Sync for Console {}

/// SAFETY: [`Self::links`] are only returned for the default tag.
unsafe impl Node for Console {
    fn links(&self) -> &Links<Self> {
        &self.links
    }
}

impl Console {
    pub const fn new(name: &'static str, flags: ConsoleFlags, sink: &'static dyn Sink) -> Self {
        Self {
            name,
            flags,
            links: Links::new(),
            cursor: UnsafeCell::new(None),
            sink,
        }
    }

    /// Returns the name of the console, e.g. `"com1"`.
    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn flags(&self) -> ConsoleFlags {
        self.flags
    }

    fn is_boot(&self) -> bool {
        self.flags.contains(ConsoleFlags::BOOT)
    }
}

/// The consoles that [`LOG`] is printed to.
static CONSOLES: Consoles = Consoles::new();

/// Registers a console, which then prints all records left in [`LOG`].
///
/// Registering a console without [`ConsoleFlags::BOOT`] disables all boot
/// consoles, after they printed all records so far. A boot console is not
/// registered if there already is a console that is not one.
///
/// Waits for the lock if another context is flushing, so this must not be
/// called from interrupt handlers or from a [`Sink`], which would deadlock.
///
/// # Panics
///
/// Panics if the console is already registered.
pub fn register(console: &'static Console) {
    CONSOLES.register(&LOG, console);
}

/// Unregisters a console, returns whether it was registered.
///
/// Once this returns, the sink of the console is no longer written to.
/// The console can be registered again later, and then prints all records
/// left in [`LOG`] again.
///
/// Waits for the lock like [`register`], with the same restrictions.
pub fn unregister(console: &'static Console) -> bool {
    CONSOLES.unregister(console)
}

/// Prints all records that are left in [`LOG`] to all consoles, unless
/// another context is already doing so, which then prints them instead.
///
/// Called by [`log`](fn@crate::log) after writing a record.
pub fn flush() {
    CONSOLES.flush(&LOG);
}

/// Prints all records that are left in [`LOG`] to all consoles, even if
/// another context is printing, for when that context may never finish.
///
/// # Safety
///
/// The caller ensures that no other context accesses the consoles while
/// this runs or afterwards: the context that holds the lock, if any, never
/// runs again, and no other context logs, flushes or registers a console.
/// This holds when panicking with all other CPUs stopped.
pub unsafe fn panic_flush() {
    // SAFETY: Ensured by the caller.
    unsafe { CONSOLES.panic_flush(&LOG) };
}

/// A list of [`Console`]s, which is only ever used with one [`Ring`].
pub(crate) struct Consoles(Spinlock<State>);

struct State {
    consoles: List<Console>,
    /// The message of the record that is being printed.
    buf: [u8; MAX_LEN],
}

/// SAFETY: The list only links `&'static` [`Console`]s, which are [`Sync`].
unsafe impl Send for State {}

impl Consoles {
    pub(crate) const fn new() -> Self {
        Self(Spinlock::new(State {
            consoles: List::new(),
            buf: [0; MAX_LEN],
        }))
    }

    /// See [`register`].
    pub(crate) fn register<const WORDS: usize>(
        &self,
        ring: &Ring<WORDS>,
        console: &'static Console,
    ) {
        'locked: {
            let mut state = self.0.lock();

            // Records written while holding the lock are printed by the
            // flush below, including to the new console.
            if console.is_boot() {
                if state.consoles.iter().any(|console| !console.is_boot()) {
                    ring.write(
                        Level::Info,
                        time::now(),
                        format_args!("Ignored boot console \"{}\"", console.name()),
                    );
                    break 'locked;
                }
            } else {
                // Let the boot consoles catch up before disabling them.
                state.print(ring);
                while let Some(boot) = state.consoles.iter().find(|console| console.is_boot()) {
                    // SAFETY: Only `&'static` consoles are registered.
                    let boot = unsafe { &*core::ptr::from_ref(boot) };
                    state.unlink(boot);
                    ring.write(
                        Level::Info,
                        time::now(),
                        format_args!("Disabled boot console \"{}\"", boot.name()),
                    );
                }
            }

            // SAFETY: The console lives forever and is only borrowed immutably.
            unsafe { state.consoles.push_back(NonNull::from(console)) };
            // SAFETY: We hold the lock, and the console is registered only
            // with us.
            unsafe { *console.cursor.get() = Some(ring.cursor()) };
            ring.write(
                Level::Info,
                time::now(),
                format_args!(
                    "Enabled {}console \"{}\"",
                    if console.is_boot() { "boot " } else { "" },
                    console.name(),
                ),
            );
        }
        self.flush(ring);
    }

    /// See [`unregister`].
    pub(crate) fn unregister(&self, console: &'static Console) -> bool {
        self.0.lock().unlink(console)
    }

    /// Takes the lock and never releases it, like a context that stopped
    /// while printing.
    #[cfg(test)]
    pub(crate) fn leak_lock(&self) {
        core::mem::forget(self.0.lock());
    }

    /// See [`panic_flush`].
    ///
    /// # Safety
    ///
    /// See [`panic_flush`].
    pub(crate) unsafe fn panic_flush<const WORDS: usize>(&self, ring: &Ring<WORDS>) {
        // SAFETY: Nothing else accesses the consoles, ensured by the caller.
        // A context that held the lock is left with its borrow of the state,
        // but never uses it again.
        let state = unsafe { &mut *self.0.data_ptr() };
        state.print(ring);
    }

    /// See [`flush`].
    pub(crate) fn flush<const WORDS: usize>(&self, ring: &Ring<WORDS>) {
        loop {
            // Pairs with the fence below: either we get the lock, or the
            // context that holds it sees our record after unlocking.
            fence(Ordering::SeqCst);
            let Some(mut state) = self.0.try_lock() else {
                return;
            };
            let slowest = state.print(ring);
            drop(state);

            // A record may have been committed after its console stopped at
            // it, by a context that then failed to get the lock. The slowest
            // console is enough to check: if its next record is still being
            // written, its writer flushes later, which prints the records
            // after it too.
            fence(Ordering::SeqCst);
            match slowest {
                Some(cursor) if ring.ready(&cursor) => {}
                _ => return,
            }
        }
    }
}

impl State {
    /// Unlinks a console, returns whether it was registered.
    fn unlink(&mut self, console: &'static Console) -> bool {
        // SAFETY: The console can only be linked into our list, as it is
        // registered with us if at all.
        let unlinked = unsafe { self.consoles.unlink(console) };
        // SAFETY: We hold the lock, and the console was registered only
        // with us, if at all.
        unsafe { *console.cursor.get() = None };
        unlinked
    }

    /// Prints all records that are ready to all consoles, returns the
    /// cursor of the console that is furthest behind, if any.
    fn print<const WORDS: usize>(&mut self, ring: &Ring<WORDS>) -> Option<Cursor> {
        let mut slowest: Option<Cursor> = None;
        for console in self.consoles.iter() {
            // SAFETY: We hold the lock, and the console is registered only with us.
            let cursor = unsafe { &mut *console.cursor.get() };
            let cursor = cursor.as_mut().expect("registered console has a cursor");

            let mut out = SinkWriter(console.sink);
            let mut printed = false;
            loop {
                // Errors only come from formatting, and sinks cannot fail.
                let _ = match ring.read(cursor, &mut self.buf) {
                    Read::Record(record) => {
                        let message = core::str::from_utf8(&self.buf[..record.len])
                            .unwrap_or("<invalid UTF-8>");
                        let since_boot = record.timestamp.duration_since(Instant::BOOT);
                        let (seconds, micros) = (since_boot.as_secs(), since_boot.subsec_micros());
                        let color = match record.level {
                            Level::Error => "\x1b[31m",
                            Level::Warn => "\x1b[33m",
                            Level::Info => "",
                            Level::Debug => "\x1b[36m",
                            Level::Trace => "\x1b[90m",
                        };
                        let reset = if color.is_empty() { "" } else { "\x1b[0m" };
                        writeln!(out, "[{seconds:>3}.{micros:06}] {color}{message}{reset}")
                    }
                    Read::Lost(count) => writeln!(out, "[{count} record(s) lost]"),
                    Read::Pending | Read::Empty => break,
                };
                printed = true;
            }
            if printed {
                console.sink.flush();
            }

            if slowest.is_none_or(|slowest| seq_before(cursor.seq(), slowest.seq())) {
                slowest = Some(*cursor);
            }
        }
        slowest
    }
}

/// Formats into a [`Sink`].
struct SinkWriter(&'static dyn Sink);

impl core::fmt::Write for SinkWriter {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.0.write_str(s);
        Ok(())
    }
}
