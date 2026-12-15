//! A lock-free ring buffer of variable-length log records.
//!
//! Records are written without taking any locks, so they can be written from
//! any context, including interrupt handlers and NMIs, and from any number of
//! CPUs at the same time.
//!
//! Readers never hold up writers: a record that is overwritten while it is
//! read is reported as [lost](Read::Lost) instead.
//!
//! # Layout
//!
//! The ring is an array of words. Each record is a header word, a word with
//! its timestamp, and the message, and may wrap around the end of the array.
//! The header repeats the sequence number of the record, which tells a valid
//! header apart from stale data left behind by an older record.
//!
//! The head and the tail each pack a sequence number and a word position into
//! a single atomic, so that reserving a record assigns its sequence number and
//! its place in one step. This keeps the records ordered the same way by both,
//! which lets readers resume from a sequence number.
//!
//! Positions only ever grow (wrapping around at 2^32 words), and the offset
//! into the array is the position modulo its size. This way, the distance
//! between a tail and a head is never underestimated, even if the tail was
//! loaded long before the head and the ring wrapped around in between.
//!
//! # Writing
//!
//! [`Ring::write`] works in five steps:
//!
//! 1. The message is formatted once to measure its length.
//! 2. The oldest records are evicted from the tail until the new record fits.
//!    If the oldest record is still being written, the new record is
//!    [dropped](Ring::dropped), as nothing can wait for it to be committed.
//! 3. The record is reserved by advancing the head.
//! 4. The message is formatted again, directly into the ring.
//! 5. The header is marked as committed.
//!
//! # Reading
//!
//! A [`Cursor`] tracks the next record to read. [`Ring::read`] copies the
//! message out, then checks that the tail has not moved past the record, which
//! would mean that the record was overwritten while it was copied.

mod format;

use core::sync::atomic::Ordering;

use time::Instant;

use crate::{
    Level,
    ring::format::{Counter, RecordWriter},
    shim::{AtomicU64, const_fn, fence},
};

/// The maximum length of a message in bytes, longer ones are truncated.
pub const MAX_LEN: usize = 1024;

// The length has to fit into its field of the header.
base::static_assert!(MAX_LEN <= Header::LEN_MASK as usize);

/// Returns whether sequence number `a` comes before `b`, taking into account
/// that sequence numbers wrap around.
pub(crate) fn seq_before(a: u32, b: u32) -> bool {
    (b.wrapping_sub(a) as i32) > 0
}

/// A sequence number and the word position of the record it belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Position {
    seq: u32,
    /// The number of words written before the record, which wraps around
    /// at 2^32 words, not at the size of the ring.
    pos: u32,
}

impl Position {
    fn unpack(raw: u64) -> Self {
        Self {
            seq: (raw >> 32) as u32,
            pos: raw as u32,
        }
    }

    fn pack(self) -> u64 {
        (u64::from(self.seq) << 32) | u64::from(self.pos)
    }
}

/// The first word of a record.
///
/// | Bits  | Field                                |
/// |-------|--------------------------------------|
/// | 0-31  | Sequence number                      |
/// | 32-47 | Size of the record in words          |
/// | 48-58 | Length of the message in bytes       |
/// | 59-61 | [`Level`]                            |
/// | 63    | Whether the record is committed      |
#[derive(Clone, Copy)]
struct Header(u64);

impl Header {
    const SIZE_SHIFT: u32 = 32;
    const SIZE_MASK: u64 = (1 << 16) - 1;
    const LEN_SHIFT: u32 = 48;
    const LEN_MASK: u64 = (1 << 11) - 1;
    const LEVEL_SHIFT: u32 = 59;
    const LEVEL_MASK: u64 = (1 << 3) - 1;
    const COMMITTED: u64 = 1 << 63;

    fn new(seq: u32, size: usize, len: usize, level: Level, committed: bool) -> Self {
        let mut raw = u64::from(seq)
            | ((size as u64) << Self::SIZE_SHIFT)
            | ((len as u64) << Self::LEN_SHIFT)
            | ((level as u64) << Self::LEVEL_SHIFT);
        if committed {
            raw |= Self::COMMITTED;
        }
        Self(raw)
    }

    fn get(self) -> u64 {
        self.0
    }

    fn seq(self) -> u32 {
        self.0 as u32
    }

    fn size(self) -> usize {
        ((self.0 >> Self::SIZE_SHIFT) & Self::SIZE_MASK) as usize
    }

    fn len(self) -> usize {
        ((self.0 >> Self::LEN_SHIFT) & Self::LEN_MASK) as usize
    }

    fn level(self) -> Level {
        Level::from_bits(((self.0 >> Self::LEVEL_SHIFT) & Self::LEVEL_MASK) as u8)
    }

    fn is_committed(self) -> bool {
        self.0 & Self::COMMITTED != 0
    }

    /// Returns whether this is the committed header of the record at `seq`, rather
    /// than the header of a record that is still being written, or stale data.
    fn is_committed_record(self, seq: u32) -> bool {
        self.is_committed() && self.seq() == seq
    }
}

/// A ring buffer of log records, `WORDS` words in size.
///
/// See the [module documentation](self) for how it works.
pub struct Ring<const WORDS: usize> {
    /// The packed [`Position`] of the next record to reserve.
    head: AtomicU64,
    /// The packed [`Position`] of the oldest record that was not evicted.
    tail: AtomicU64,
    /// See [`Self::dropped`].
    dropped: AtomicU64,
    words: [AtomicU64; WORDS],
}

impl<const WORDS: usize> Ring<WORDS> {
    /// Ensures that offsets stay continuous when [positions](Position::pos)
    /// wrap around, and that the distance between them fits into an [`i32`].
    const VALID: () = assert!(WORDS.is_power_of_two() && WORDS >= 2 && WORDS <= 1 << 31);

    /// The words of a record before its message: the header and the
    /// timestamp.
    const PREFIX: usize = 2;

    /// The maximum length of a message in this ring: [`MAX_LEN`], unless that
    /// is too large for the ring, as a record must fit into it.
    const MAX_LEN: usize = if (WORDS - Self::PREFIX) * 8 < MAX_LEN {
        (WORDS - Self::PREFIX) * 8
    } else {
        MAX_LEN
    };

    const_fn! {
        pub const fn new() -> Self {
            #[allow(clippy::let_unit_value)]
            let () = Self::VALID;
            Self {
                head: AtomicU64::new(0),
                tail: AtomicU64::new(0),
                dropped: AtomicU64::new(0),
                #[cfg(not(loom))]
                words: [const { AtomicU64::new(0) }; WORDS],
                #[cfg(loom)]
                words: core::array::from_fn(|_| AtomicU64::new(0)),
            }
        }
    }

    /// Writes a record with a timestamp, returns whether it was written or
    /// [dropped](Self::dropped).
    ///
    /// The message is formatted twice, once to measure it and once to write
    /// it. It is truncated to [`Self::MAX_LEN`] bytes, and if the second pass
    /// comes out longer than the first, to the length of the first.
    pub fn write(&self, level: Level, timestamp: Instant, args: core::fmt::Arguments<'_>) -> bool {
        let mut counter = Counter::new(Self::MAX_LEN);
        // An error only means that the message is truncated.
        let _ = core::fmt::write(&mut counter, args);
        let len = counter.len();
        let size = Self::PREFIX + len.div_ceil(8);

        let Some(position) = self.reserve(size) else {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return false;
        };

        // Pairs with the fence in `read`: a reader that sees any of the stores
        // below also sees that the record it was reading was evicted, which
        // happened before we could reserve its words.
        fence(Ordering::Release);

        let header = &self.words[Self::offset(position)];
        header.store(
            Header::new(position.seq, size, 0, level, false).get(),
            Ordering::Relaxed,
        );

        // Published along with the message by committing the header.
        self.words[(Self::offset(position) + 1) % WORDS]
            .store(timestamp.as_nanos(), Ordering::Relaxed);

        let start = Self::offset(position) + Self::PREFIX;
        let mut writer = RecordWriter::new(&self.words, start, len);
        // An error only means that the message is truncated.
        let _ = core::fmt::write(&mut writer, args);
        let written = writer.finish();

        // Pairs with the `Acquire` loads of the header in `read` and `evict`,
        // which then see the message.
        header.store(
            Header::new(position.seq, size, written, level, true).get(),
            Ordering::Release,
        );

        true
    }

    /// Reserves `size` words, returns the [`Position`] of the new record or
    /// [`None`] if the oldest record is still being written.
    fn reserve(&self, size: usize) -> Option<Position> {
        loop {
            // The tail is loaded first and with `Acquire`, so the head we load
            // next is never behind it: the tail only moves past a record after
            // its committed header was seen, and the header is only committed
            // after the head moved past the record.
            let tail = Position::unpack(self.tail.load(Ordering::Acquire));
            let head = Position::unpack(self.head.load(Ordering::Relaxed));

            // If the tail is out of date, this is more than the words in use,
            // possibly even more than the size of the ring.
            let used = head.pos.wrapping_sub(tail.pos) as usize;
            if used + size > WORDS {
                if !self.evict(tail) {
                    return None;
                }
                continue;
            }

            // The reservation itself publishes nothing, the record is
            // published by committing its header.
            let next = Self::advance(head, size);
            if self
                .head
                .compare_exchange_weak(
                    head.pack(),
                    next.pack(),
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                )
                .is_ok()
            {
                return Some(head);
            }
        }
    }

    /// Evicts the oldest record at `tail`, returns false if it is still
    /// being written. Returns true if someone else moved the tail in the
    /// meantime.
    fn evict(&self, tail: Position) -> bool {
        // Pairs with the `Release` store that committed the header.
        let header = Header(self.words[Self::offset(tail)].load(Ordering::Acquire));
        if !header.is_committed_record(tail.seq) {
            // The header may also be stale because the tail moved on since we
            // loaded it, in which case the caller tries again.
            return self.tail.load(Ordering::Relaxed) != tail.pack();
        }

        // Pairs with the `Acquire` loads of the tail in `reserve` and `read`.
        // Failure means that someone else evicted the record already.
        let next = Self::advance(tail, header.size());
        let _ = self.tail.compare_exchange(
            tail.pack(),
            next.pack(),
            Ordering::Release,
            Ordering::Relaxed,
        );
        true
    }

    /// Returns a [`Cursor`] at the oldest record in the ring.
    pub fn cursor(&self) -> Cursor {
        Cursor(Position::unpack(self.tail.load(Ordering::Acquire)))
    }

    /// Reads the record at `cursor` and advances it, see [`Read`].
    ///
    /// The message of the record is copied into the beginning of `buf`,
    /// its length is [`Record::len`].
    pub fn read(&self, cursor: &mut Cursor, buf: &mut [u8; MAX_LEN]) -> Read {
        let position = cursor.0;

        // Pairs with the `Release` in `evict`, so that the head we load next
        // is not behind the tail, see `reserve`.
        let tail = Position::unpack(self.tail.load(Ordering::Acquire));
        if seq_before(position.seq, tail.seq) {
            cursor.0 = tail;
            return Read::Lost(tail.seq.wrapping_sub(position.seq));
        }

        let head = Position::unpack(self.head.load(Ordering::Relaxed));
        if position.seq == head.seq {
            return Read::Empty;
        }

        // Pairs with the `Release` store that committed the header. If the
        // record was overwritten instead, the next read reports it as lost.
        let header = Header(self.words[Self::offset(position)].load(Ordering::Acquire));
        if !header.is_committed_record(position.seq) {
            return Read::Pending;
        }

        let timestamp = self.words[(Self::offset(position) + 1) % WORDS].load(Ordering::Relaxed);
        let timestamp = Instant::from_nanos(timestamp);

        let len = header.len().min(MAX_LEN);
        let start = Self::offset(position) + Self::PREFIX;
        let mut word = 0;
        for (i, byte) in buf[..len].iter_mut().enumerate() {
            if i % 8 == 0 {
                word = self.words[(start + i / 8) % WORDS].load(Ordering::Relaxed);
            }
            *byte = (word >> (i % 8 * 8)) as u8;
        }

        // Pairs with the fence in `write`: if any of the words we loaded were
        // overwritten, the tail we load next shows that the record was evicted.
        fence(Ordering::Acquire);
        let tail = Position::unpack(self.tail.load(Ordering::Relaxed));
        if seq_before(position.seq, tail.seq) {
            cursor.0 = tail;
            return Read::Lost(tail.seq.wrapping_sub(position.seq));
        }

        cursor.0 = Self::advance(position, header.size());
        Read::Record(Record {
            seq: position.seq,
            level: header.level(),
            timestamp,
            len,
        })
    }

    /// Returns whether [`Self::read`] at `cursor` would return a
    /// [record](Read::Record) or report [lost](Read::Lost) records, rather
    /// than [`Read::Pending`] or [`Read::Empty`].
    pub fn ready(&self, cursor: &Cursor) -> bool {
        let position = cursor.0;

        // The same checks as in `read`, see there.
        let tail = Position::unpack(self.tail.load(Ordering::Acquire));
        if seq_before(position.seq, tail.seq) {
            return true;
        }

        let head = Position::unpack(self.head.load(Ordering::Relaxed));
        if position.seq == head.seq {
            return false;
        }

        let header = Header(self.words[Self::offset(position)].load(Ordering::Acquire));
        header.is_committed_record(position.seq)
    }

    /// Returns the number of records that [`Self::write`] dropped because the
    /// ring was full of records that were still being written.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Returns the index of the first word of the record at `position`.
    fn offset(position: Position) -> usize {
        position.pos as usize % WORDS
    }

    /// Returns the position of the record after the one at `position`.
    fn advance(position: Position, size: usize) -> Position {
        Position {
            seq: position.seq.wrapping_add(1),
            pos: position.pos.wrapping_add(size as u32),
        }
    }
}

impl<const WORDS: usize> Default for Ring<WORDS> {
    fn default() -> Self {
        Self::new()
    }
}

/// The position of a reader in a [`Ring`].
///
/// Created by [`Ring::cursor`] and advanced by [`Ring::read`].
#[derive(Clone, Copy, Debug)]
pub struct Cursor(Position);

impl Cursor {
    /// Returns the sequence number of the next record to read.
    pub fn seq(&self) -> u32 {
        self.0.seq
    }
}

/// The outcome of [`Ring::read`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    /// A [`Record`], whose message was copied into the buffer.
    Record(Record),
    /// This many records were overwritten before they could be read,
    /// the [`Cursor`] was moved to the oldest record that is left.
    Lost(u32),
    /// The next record is still being written.
    Pending,
    /// There are no more records.
    Empty,
}

/// A record that was read from a [`Ring`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    pub seq: u32,
    pub level: Level,
    /// When the record was written.
    pub timestamp: Instant,
    /// The length of the message in bytes.
    pub len: usize,
}
