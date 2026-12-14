use core::sync::atomic::Ordering;

use crate::shim::AtomicU64;

/// Measures the length of a message, up to [`limit`](Self::limit).
pub struct Counter {
    len: usize,
    limit: usize,
}

impl Counter {
    pub fn new(limit: usize) -> Self {
        Self { len: 0, limit }
    }

    /// Returns the length of the message, at most [`limit`](Self::limit).
    pub fn len(&self) -> usize {
        self.len.min(self.limit)
    }
}

impl core::fmt::Write for Counter {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.len += s.len();
        // Stop formatting once the message is truncated anyway.
        if self.len >= self.limit {
            return Err(core::fmt::Error);
        }
        Ok(())
    }
}

/// Writes a message into the words of a record reserved in a
/// [`Ring`](crate::ring::Ring), up to [`limit`](Self::limit) bytes.
pub struct RecordWriter<'a, const WORDS: usize> {
    words: &'a [AtomicU64; WORDS],
    /// The index of the first word of the message, may be past the end.
    start: usize,
    /// The number of bytes written so far.
    len: usize,
    limit: usize,
    /// The bytes of the current word that were not stored yet.
    word: u64,
    truncated: bool,
}

impl<'a, const WORDS: usize> RecordWriter<'a, WORDS> {
    /// Creates a writer for a message that starts at word `start` of `words`,
    /// where indices past the end wrap around.
    pub fn new(words: &'a [AtomicU64; WORDS], start: usize, limit: usize) -> Self {
        Self {
            words,
            start,
            len: 0,
            limit,
            word: 0,
            truncated: false,
        }
    }

    /// Stores the current word, which holds byte `len - 1`.
    fn store(&mut self) {
        let index = (self.start + (self.len - 1) / 8) % WORDS;
        self.words[index].store(self.word, Ordering::Relaxed);
        self.word = 0;
    }

    /// Stores the last partial word, returns the length of the message.
    pub fn finish(mut self) -> usize {
        if self.len % 8 != 0 {
            self.store();
        }
        self.len
    }
}

impl<const WORDS: usize> core::fmt::Write for RecordWriter<'_, WORDS> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        if self.truncated {
            return Err(core::fmt::Error);
        }

        let mut end = s.len().min(self.limit - self.len);
        if end < s.len() {
            // Truncate to whole characters, so the message stays valid UTF-8.
            while !s.is_char_boundary(end) {
                end -= 1;
            }
            self.truncated = true;
        }

        for &byte in &s.as_bytes()[..end] {
            self.word |= (byte as u64) << (self.len % 8 * 8);
            self.len += 1;
            if self.len % 8 == 0 {
                self.store();
            }
        }

        if self.truncated {
            return Err(core::fmt::Error);
        }
        Ok(())
    }
}
