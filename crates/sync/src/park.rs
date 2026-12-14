/// Hooks into the scheduler, used by blocking primitives to put
/// the current thread to sleep and to wake it up again.
///
/// # Safety
///
/// The implementation ensures that once [`Self::unpark`] is called with a clone
/// of a token returned by [`Self::prepare_park`], [`Self::park`] with that
/// token returns, even if the call to [`Self::unpark`] happened before it.
///
/// [`Self::park`] may also return spuriously.
pub unsafe trait Park {
    /// Identifies a thread that is about to park.
    type Token: Clone + Sync;

    /// Prepares the current thread for parking.
    fn prepare_park() -> Self::Token;

    /// Blocks the current thread until it is unparked.
    fn park(token: Self::Token);

    /// Wakes up the thread identified by the token.
    ///
    /// This may be called while holding the lock of a wait queue,
    /// so it must neither block nor touch any wait queue.
    fn unpark(token: &Self::Token);
}
