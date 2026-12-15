/// A counter that counts up at a fixed rate, which
/// [`now`](crate::now) is read from once it is [registered](crate::register).
pub trait ClockSource: Sync {
    /// Returns the name of the clock, e.g. `"tsc"`.
    fn name(&self) -> &'static str;

    /// Reads the counter, which may wrap around.
    ///
    /// Must work in any context, including NMIs, so it must not take locks.
    fn read(&self) -> u64;

    /// Returns how good the clock is. A clock only replaces the current one
    /// if it has a higher priority, e.g. the TSC replaces the PIT.
    fn priority(&self) -> u32;
}
