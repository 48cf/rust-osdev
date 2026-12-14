/// Logs a message at the given [`Level`](crate::Level), with the same
/// arguments as [`format_args!`].
///
/// Nothing is evaluated if the level is more verbose than
/// [`MAX_LEVEL`](crate::MAX_LEVEL), and as both are constants for the
/// other macros, such calls are compiled out.
#[macro_export]
macro_rules! log {
    ($level:expr, $($arg:tt)+) => {{
        let level: $crate::Level = $level;
        if level <= $crate::MAX_LEVEL {
            $crate::log(level, ::core::format_args!($($arg)+));
        }
    }};
}

/// Logs a message at [`Level::Error`](crate::Level::Error), see [`log!`].
#[macro_export]
macro_rules! error {
    ($($arg:tt)+) => {
        $crate::log!($crate::Level::Error, $($arg)+)
    };
}

/// Logs a message at [`Level::Warn`](crate::Level::Warn), see [`log!`].
#[macro_export]
macro_rules! warn {
    ($($arg:tt)+) => {
        $crate::log!($crate::Level::Warn, $($arg)+)
    };
}

/// Logs a message at [`Level::Info`](crate::Level::Info), see [`log!`].
#[macro_export]
macro_rules! info {
    ($($arg:tt)+) => {
        $crate::log!($crate::Level::Info, $($arg)+)
    };
}

/// Logs a message at [`Level::Debug`](crate::Level::Debug), see [`log!`].
#[macro_export]
macro_rules! debug {
    ($($arg:tt)+) => {
        $crate::log!($crate::Level::Debug, $($arg)+)
    };
}

/// Logs a message at [`Level::Trace`](crate::Level::Trace), see [`log!`].
#[macro_export]
macro_rules! trace {
    ($($arg:tt)+) => {
        $crate::log!($crate::Level::Trace, $($arg)+)
    };
}
