use core::sync::atomic::{AtomicUsize, Ordering};

use base::Errno;

static CALLS: AtomicUsize = AtomicUsize::new(0);

fn init() -> base::Result {
    CALLS.fetch_add(1, Ordering::Relaxed);
    Err(Errno::ENODEV)
}

crate::module!(init);

#[test]
fn builtin_modules_are_found() {
    let modules = crate::builtin();
    assert_eq!(modules.len(), 1);

    let module = &modules[0];
    assert_eq!(module.name, "module");
    assert_eq!(module.version, env!("CARGO_PKG_VERSION"));
    assert_eq!((module.entry)(), Err(Errno::ENODEV));
}

#[test]
fn init_builtin_calls_the_entry_points() {
    let before = CALLS.load(Ordering::Relaxed);
    crate::init_builtin();
    assert!(CALLS.load(Ordering::Relaxed) > before);
}
