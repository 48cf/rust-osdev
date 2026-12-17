use core::sync::atomic::{AtomicU64, Ordering};

/// The most CPUs there can be, as [`CpuSet`]s have a fixed size.
pub const MAX_CPUS: usize = 1024;

/// The words of a set, with one bit per CPU.
const WORDS: usize = MAX_CPUS / 64;

/// Returns the position of the word with the bit of the CPU with `index`,
/// and the bit.
///
/// # Panics
///
/// Panics if the index is not below [`MAX_CPUS`].
fn bit(index: usize) -> (usize, u64) {
    assert!(index < MAX_CPUS, "CPU {index} is beyond the maximum");
    (index / 64, 1 << (index % 64))
}

/// Either kind of set of CPUs, for code that only reads it, e.g. to send
/// interrupts to the CPUs in it.
pub trait Cpus: Sync {
    /// Returns whether the CPU with `index` is in the set, which is never
    /// the case for an index that is not below [`MAX_CPUS`].
    fn contains(&self, index: usize) -> bool;

    /// Returns the CPUs in the set. CPUs that are added or removed meanwhile
    /// may or may not be included.
    fn load(&self) -> CpuSet;
}

/// A set of CPUs, by their index.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuSet {
    words: [u64; WORDS],
}

impl CpuSet {
    /// Returns an empty set.
    pub const fn new() -> Self {
        Self { words: [0; WORDS] }
    }

    /// Adds the CPU with `index`, returns whether it was not in the set.
    ///
    /// # Panics
    ///
    /// Panics if the index is not below [`MAX_CPUS`].
    pub fn insert(&mut self, index: usize) -> bool {
        let (position, bit) = bit(index);
        let word = &mut self.words[position];
        let inserted = *word & bit == 0;
        *word |= bit;
        inserted
    }

    /// Removes the CPU with `index`, returns whether it was in the set.
    ///
    /// # Panics
    ///
    /// Panics if the index is not below [`MAX_CPUS`].
    pub fn remove(&mut self, index: usize) -> bool {
        let (position, bit) = bit(index);
        let word = &mut self.words[position];
        let removed = *word & bit != 0;
        *word &= !bit;
        removed
    }

    /// Returns whether the CPU with `index` is in the set, which is never
    /// the case for an index that is not below [`MAX_CPUS`].
    pub fn contains(&self, index: usize) -> bool {
        index < MAX_CPUS && {
            let (position, bit) = bit(index);
            self.words[position] & bit != 0
        }
    }

    /// Returns whether the set is empty.
    pub fn is_empty(&self) -> bool {
        self.words.iter().all(|&word| word == 0)
    }
}

impl Cpus for CpuSet {
    fn contains(&self, index: usize) -> bool {
        CpuSet::contains(self, index)
    }

    fn load(&self) -> CpuSet {
        *self
    }
}

impl IntoIterator for CpuSet {
    type Item = usize;
    type IntoIter = Iter;

    /// Returns the indices of the CPUs in the set, in ascending order.
    fn into_iter(self) -> Iter {
        Iter {
            words: self.words,
            position: 0,
        }
    }
}

/// The indices of the CPUs in a [`CpuSet`], see [`CpuSet::into_iter`].
pub struct Iter {
    words: [u64; WORDS],
    /// The word that the next CPU is searched in, whose CPUs before it are
    /// cleared.
    position: usize,
}

impl Iterator for Iter {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        while let Some(word) = self.words.get_mut(self.position) {
            if *word != 0 {
                let bit = word.trailing_zeros() as usize;
                *word &= *word - 1;
                return Some(self.position * 64 + bit);
            }
            self.position += 1;
        }
        None
    }
}

/// A [`CpuSet`] that can be changed while others read it.
///
/// Adding or removing a CPU releases what the context did before, and
/// finding the change acquires that.
#[derive(Debug, Default)]
pub struct AtomicCpuSet {
    words: [AtomicU64; WORDS],
}

impl AtomicCpuSet {
    /// Returns an empty set.
    pub const fn new() -> Self {
        Self {
            words: [const { AtomicU64::new(0) }; WORDS],
        }
    }

    /// Adds the CPU with `index`, returns whether it was not in the set.
    ///
    /// # Panics
    ///
    /// Panics if the index is not below [`MAX_CPUS`].
    pub fn insert(&self, index: usize) -> bool {
        let (position, bit) = bit(index);
        self.words[position].fetch_or(bit, Ordering::AcqRel) & bit == 0
    }

    /// Removes the CPU with `index`, returns whether it was in the set.
    ///
    /// # Panics
    ///
    /// Panics if the index is not below [`MAX_CPUS`].
    pub fn remove(&self, index: usize) -> bool {
        let (position, bit) = bit(index);
        self.words[position].fetch_and(!bit, Ordering::AcqRel) & bit != 0
    }

    /// Returns whether the CPU with `index` is in the set, which is never
    /// the case for an index that is not below [`MAX_CPUS`].
    pub fn contains(&self, index: usize) -> bool {
        index < MAX_CPUS && {
            let (position, bit) = bit(index);
            self.words[position].load(Ordering::Acquire) & bit != 0
        }
    }

    /// Returns whether the set is empty.
    pub fn is_empty(&self) -> bool {
        self.words
            .iter()
            .all(|word| word.load(Ordering::Acquire) == 0)
    }

    /// Returns the CPUs in the set. CPUs that are added or removed meanwhile
    /// may or may not be included.
    pub fn load(&self) -> CpuSet {
        CpuSet {
            words: core::array::from_fn(|position| self.words[position].load(Ordering::Acquire)),
        }
    }

    /// Adds the CPUs in `set`.
    pub fn insert_all(&self, set: &CpuSet) {
        for (word, &bits) in self.words.iter().zip(&set.words) {
            word.fetch_or(bits, Ordering::AcqRel);
        }
    }
}

impl Cpus for AtomicCpuSet {
    fn contains(&self, index: usize) -> bool {
        AtomicCpuSet::contains(self, index)
    }

    fn load(&self) -> CpuSet {
        AtomicCpuSet::load(self)
    }
}
