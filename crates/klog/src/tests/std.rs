use core::{
    cell::Cell,
    fmt,
    hint::spin_loop,
    sync::atomic::{AtomicBool, Ordering},
};
use std::{format, string::String, thread, vec::Vec};

use crate::{Cursor, Level, MAX_LEN, Read, Record, Ring};

const WRITERS: usize = 4;
const ITERATIONS: usize = if cfg!(miri) { 50 } else { 10_000 };

/// Reads the next record with [`Ring::read`], without looking at its message.
fn read<const WORDS: usize>(ring: &Ring<WORDS>, cursor: &mut Cursor) -> Read {
    ring.read(cursor, &mut [0; MAX_LEN])
}

/// Reads the next record, which must be there, and returns its message.
fn next<const WORDS: usize>(ring: &Ring<WORDS>, cursor: &mut Cursor) -> (Record, String) {
    let mut buf = [0; MAX_LEN];
    match ring.read(cursor, &mut buf) {
        Read::Record(record) => {
            let message = core::str::from_utf8(&buf[..record.len]).unwrap();
            (record, message.into())
        }
        other => panic!("expected a record, got {other:?}"),
    }
}

fn record(seq: u32, level: Level, message: &str) -> (Record, String) {
    let len = message.len();
    (Record { seq, level, len }, message.into())
}

/// Formats as [`message`](Self::message), and calls [`f`](Self::f) on the
/// second pass, i.e. while the message is written into the [`Ring`].
struct OnSecondPass<F: Fn()> {
    message: &'static str,
    passes: Cell<u32>,
    f: F,
}

impl<F: Fn()> OnSecondPass<F> {
    fn new(message: &'static str, f: F) -> Self {
        Self {
            message,
            passes: Cell::new(0),
            f,
        }
    }
}

impl<F: Fn()> fmt::Display for OnSecondPass<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.passes.set(self.passes.get() + 1);
        if self.passes.get() == 2 {
            (self.f)();
        }
        f.write_str(self.message)
    }
}

#[test]
fn read_in_order() {
    let ring = Ring::<64>::new();
    let mut cursor = ring.cursor();
    assert_eq!(read(&ring, &mut cursor), Read::Empty);

    assert!(ring.write(Level::Info, format_args!("first")));
    assert!(ring.write(Level::Warn, format_args!("{} {}", 2, "second")));

    assert_eq!(next(&ring, &mut cursor), record(0, Level::Info, "first"));
    assert_eq!(next(&ring, &mut cursor), record(1, Level::Warn, "2 second"));
    assert_eq!(read(&ring, &mut cursor), Read::Empty);
}

#[test]
fn empty_message() {
    let ring = Ring::<64>::new();
    let mut cursor = ring.cursor();

    assert!(ring.write(Level::Trace, format_args!("")));
    assert_eq!(next(&ring, &mut cursor), record(0, Level::Trace, ""));
}

#[test]
fn overwritten_records_are_lost() {
    // Each record takes two words, so the ring holds four of them.
    let ring = Ring::<8>::new();
    let mut cursor = ring.cursor();

    for i in 0..6 {
        assert!(ring.write(Level::Info, format_args!("record {i}")));
    }

    assert_eq!(read(&ring, &mut cursor), Read::Lost(2));
    for i in 2..6 {
        let message = format!("record {i}");
        assert_eq!(next(&ring, &mut cursor), record(i, Level::Info, &message));
    }
    assert_eq!(read(&ring, &mut cursor), Read::Empty);
}

#[test]
fn records_wrap_around() {
    // Each record takes three words, so the third one evicts the first one
    // and wraps around from the last two words to the first one.
    let ring = Ring::<8>::new();
    for message in ["first record", "second record", "third record"] {
        assert!(ring.write(Level::Info, format_args!("{message}")));
    }

    let mut cursor = ring.cursor();
    assert_eq!(cursor.seq(), 1);
    assert_eq!(
        next(&ring, &mut cursor),
        record(1, Level::Info, "second record")
    );
    assert_eq!(
        next(&ring, &mut cursor),
        record(2, Level::Info, "third record")
    );
    assert_eq!(read(&ring, &mut cursor), Read::Empty);
}

#[test]
fn long_messages_are_truncated() {
    let ring = Ring::<256>::new();
    let mut cursor = ring.cursor();

    assert!(ring.write(Level::Info, format_args!("{}", "x".repeat(2 * MAX_LEN))));
    assert_eq!(next(&ring, &mut cursor).1, "x".repeat(MAX_LEN));
}

#[test]
fn messages_are_truncated_to_the_ring() {
    // A record must fit into the ring, which leaves seven words for the message.
    let ring = Ring::<8>::new();
    let mut cursor = ring.cursor();

    assert!(ring.write(Level::Info, format_args!("{}", "x".repeat(100))));
    assert_eq!(next(&ring, &mut cursor).1, "x".repeat(56));
}

#[test]
fn truncation_keeps_characters_whole() {
    let ring = Ring::<8>::new();
    let mut cursor = ring.cursor();

    // After the "a", every character takes two bytes, so the limit of
    // 56 bytes falls into the middle of one.
    assert!(ring.write(Level::Info, format_args!("a{}", "é".repeat(30))));
    let expected = format!("a{}", "é".repeat(27));
    assert_eq!(next(&ring, &mut cursor), record(0, Level::Info, &expected));
}

#[test]
fn records_are_pending_until_committed() {
    let ring = Ring::<64>::new();
    let message = OnSecondPass::new("message", || {
        assert_eq!(read(&ring, &mut ring.cursor()), Read::Pending);
    });

    assert!(ring.write(Level::Info, format_args!("{message}")));
    let mut cursor = ring.cursor();
    assert_eq!(next(&ring, &mut cursor), record(0, Level::Info, "message"));
}

#[test]
fn nested_records_follow_the_outer_one() {
    let ring = Ring::<64>::new();
    let outer = OnSecondPass::new("outer", || {
        assert!(ring.write(Level::Debug, format_args!("inner")));
    });

    assert!(ring.write(Level::Info, format_args!("{outer}")));
    let mut cursor = ring.cursor();
    assert_eq!(next(&ring, &mut cursor), record(0, Level::Info, "outer"));
    assert_eq!(next(&ring, &mut cursor), record(1, Level::Debug, "inner"));
    assert_eq!(read(&ring, &mut cursor), Read::Empty);
}

#[test]
fn records_are_dropped_while_the_oldest_is_written() {
    // The outer record takes six words, so the inner one only fits by evicting
    // it, which is not possible while it is still being written.
    let ring = Ring::<8>::new();
    let outer = OnSecondPass::new("forty bytes of message, to fill the ring", || {
        assert!(!ring.write(Level::Info, format_args!("inner record")));
    });

    assert!(ring.write(Level::Info, format_args!("{outer}")));
    assert_eq!(ring.dropped(), 1);

    let mut cursor = ring.cursor();
    let (record, _) = next(&ring, &mut cursor);
    assert_eq!(record.seq, 0);
    assert_eq!(read(&ring, &mut cursor), Read::Empty);
}

#[test]
fn concurrent_writers_and_reader() {
    // Small enough that records are overwritten while they are read.
    let ring = Ring::<64>::new();
    let done = AtomicBool::new(false);
    // Taken before any writes, so that every record is either read or lost.
    let mut cursor = ring.cursor();

    thread::scope(|s| {
        let writers: Vec<_> = (0..WRITERS)
            .map(|id| {
                let ring = &ring;
                s.spawn(move || {
                    for i in 0..ITERATIONS {
                        ring.write(Level::Info, format_args!("{id} {i}"));
                    }
                })
            })
            .collect();

        let (ring, done) = (&ring, &done);
        let reader = s.spawn(move || {
            let mut buf = [0; MAX_LEN];
            let mut last = [None; WRITERS];
            let mut seen = 0;

            loop {
                let finished = done.load(Ordering::Acquire);
                let expected = cursor.seq();
                match ring.read(&mut cursor, &mut buf) {
                    Read::Record(record) => {
                        assert_eq!(record.seq, expected);
                        // Records of the same writer stay in order.
                        let message = core::str::from_utf8(&buf[..record.len]).unwrap();
                        let (id, i) = message.split_once(' ').unwrap();
                        let (id, i): (usize, usize) = (id.parse().unwrap(), i.parse().unwrap());
                        assert!(last[id] < Some(i), "{message} after {:?}", last[id]);
                        last[id] = Some(i);
                        seen += 1;
                    }
                    Read::Lost(lost) => {
                        assert_eq!(cursor.seq(), expected.wrapping_add(lost));
                        seen += u64::from(lost);
                    }
                    Read::Pending => spin_loop(),
                    Read::Empty if finished => break seen,
                    Read::Empty => thread::yield_now(),
                }
            }
        });

        for writer in writers {
            writer.join().unwrap();
        }
        done.store(true, Ordering::Release);

        // Every record was either read, overwritten before it was read,
        // or dropped before it got a sequence number.
        let seen = reader.join().unwrap();
        assert_eq!(seen + ring.dropped(), (WRITERS * ITERATIONS) as u64);
    });
}
