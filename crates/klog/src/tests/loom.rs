//! Exhaustive interleaving tests, run with:
//!
//! ```sh
//! RUSTFLAGS="--cfg loom" cargo test -p klog --profile loom --lib
//! ```
//!
//! The preemption bound can be raised with `LOOM_MAX_PREEMPTIONS`,
//! see [`loom::model::Builder::preemption_bound`].

use loom::{sync::Arc, thread};
use time::Instant;

use crate::{Level, MAX_LEN, Read, Ring};

/// Runs `f` under every interleaving with at most a few preemptions.
fn model(f: impl Fn() + Send + Sync + 'static) {
    let mut builder = loom::model::Builder::new();
    builder.preemption_bound.get_or_insert(3);
    builder.check(f);
}

/// Spawns a thread that writes `message`.
fn spawn_writer<const WORDS: usize>(
    ring: &Arc<Ring<WORDS>>,
    message: &'static str,
) -> thread::JoinHandle<()> {
    let ring = ring.clone();
    thread::spawn(move || {
        assert!(ring.write(Level::Info, Instant::BOOT, format_args!("{message}")))
    })
}

#[test]
fn records_are_published() {
    model(|| {
        let ring = Arc::new(Ring::<4>::new());
        let mut cursor = ring.cursor();
        let writer = spawn_writer(&ring, "message");

        let mut buf = [0; MAX_LEN];
        loop {
            match ring.read(&mut cursor, &mut buf) {
                Read::Record(record) => {
                    assert_eq!(record.seq, 0);
                    assert_eq!(&buf[..record.len], b"message");
                    break;
                }
                Read::Pending | Read::Empty => thread::yield_now(),
                Read::Lost(_) => panic!("nothing was overwritten"),
            }
        }

        writer.join().unwrap();
    });
}

#[test]
fn overwritten_records_are_not_read() {
    // Each record takes three words, so the ring holds two of them, and the
    // second writer has to evict the first record, possibly while it is read.
    model(|| {
        let ring = Arc::new(Ring::<8>::new());
        let mut cursor = ring.cursor();
        assert!(ring.write(Level::Info, Instant::BOOT, format_args!("XXXXXXXX")));

        let writers = [
            spawn_writer(&ring, "AAAAAAAA"),
            spawn_writer(&ring, "BBBBBBBB"),
        ];

        let mut buf = [0; MAX_LEN];
        let mut seen = 0;
        while seen < 3 {
            let expected = cursor.seq();
            match ring.read(&mut cursor, &mut buf) {
                Read::Record(record) => {
                    assert_eq!(record.seq, expected);
                    let message = &buf[..record.len];
                    // A torn read would mix up the messages, or the first
                    // record with a later one.
                    match record.seq {
                        0 => assert_eq!(message, b"XXXXXXXX"),
                        _ => assert!(message == b"AAAAAAAA" || message == b"BBBBBBBB"),
                    }
                    seen += 1;
                }
                Read::Lost(lost) => seen += lost,
                Read::Pending | Read::Empty => thread::yield_now(),
            }
        }

        for writer in writers {
            writer.join().unwrap();
        }
        assert_eq!(ring.dropped(), 0);
    });
}

#[test]
fn reservations_do_not_overlap() {
    // A writer may load the tail, and only load the head after the other
    // writer has gone once around the ring. The records must still all fit.
    // Each record takes three words, so the ring holds two of them.
    model(|| {
        let ring = Arc::new(Ring::<8>::new());
        let mut cursor = ring.cursor();
        assert!(ring.write(Level::Info, Instant::BOOT, format_args!("XXXXXXXX")));

        // Records may be dropped here, when the oldest one is still written.
        let first = {
            let ring = ring.clone();
            thread::spawn(move || {
                ring.write(Level::Info, Instant::BOOT, format_args!("AAAAAAAA"));
            })
        };
        let second = {
            let ring = ring.clone();
            thread::spawn(move || {
                for _ in 0..2 {
                    ring.write(Level::Info, Instant::BOOT, format_args!("BBBBBBBB"));
                }
            })
        };
        first.join().unwrap();
        second.join().unwrap();

        // Everything is committed now, so every record is either intact
        // or reported as lost.
        let mut buf = [0; MAX_LEN];
        let mut seen = 0;
        loop {
            match ring.read(&mut cursor, &mut buf) {
                Read::Record(record) => {
                    let message = &buf[..record.len];
                    assert!(message == b"AAAAAAAA" || message == b"BBBBBBBB");
                    seen += 1;
                }
                Read::Lost(lost) => seen += lost,
                Read::Empty => break,
                Read::Pending => panic!("a committed record was overwritten"),
            }
        }
        assert_eq!(u64::from(seen) + ring.dropped(), 4);
    });
}
