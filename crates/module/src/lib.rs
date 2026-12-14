#![no_std]

#[cfg(test)]
extern crate std;

// Miri does not support the symbols the linker defines around the section.
#[cfg(all(test, not(miri)))]
mod tests;

/// A module.
#[derive(Debug)]
pub struct Module {
    pub name: &'static str,
    pub version: &'static str,
    pub description: &'static str,
    /// The authors, separated by colons.
    pub authors: &'static str,
    pub license: &'static str,
    /// Initializes the module.
    pub entry: fn() -> base::Result,
}

// The linker script of the kernel aligns the section to 8 bytes.
base::static_assert!(align_of::<Module>() <= 8);

/// Declares the crate as a [`Module`] with the given entry point.
///
/// Built-in modules are placed into a section of the kernel image, so that
/// [`init_builtin`] finds them. The kernel image still has to depend on the
/// crate and refer to it, e.g. with `use nvme as _;`, for it to be linked.
///
/// ```no_run
/// fn init() -> base::Result {
///     Ok(())
/// }
///
/// module::module!(init);
/// ```
#[macro_export]
macro_rules! module {
    ($entry:path) => {
        // Statics cannot be unnamed, but one in an unnamed constant is
        // still emitted, without its name clashing with anything.
        const _: () = {
            #[used]
            #[unsafe(link_section = ".modules")]
            static MODULE: $crate::Module = $crate::Module {
                name: ::core::env!("CARGO_PKG_NAME"),
                version: ::core::env!("CARGO_PKG_VERSION"),
                description: ::core::env!("CARGO_PKG_DESCRIPTION"),
                authors: ::core::env!("CARGO_PKG_AUTHORS"),
                license: ::core::env!("CARGO_PKG_LICENSE"),
                entry: $entry,
            };
        };
    };
}

unsafe extern "C" {
    // The start and end of the section, defined by the linker script of the
    // kernel, or by `tests.ld` in tests. Only their addresses are used.
    static __modules_begin: u8;
    static __modules_end: u8;
}

/// Returns the modules built into the kernel.
pub fn builtin() -> &'static [Module] {
    let begin = (&raw const __modules_begin).cast::<Module>();
    let end = (&raw const __modules_end).cast::<Module>();
    // SAFETY: The symbols mark the start and end of the same section, which
    // holds a whole number `Module`s.
    let len = unsafe { end.offset_from_unsigned(begin) };
    // SAFETY: The section is an array of `Module`s: every input section only
    // holds statics of that type from `module!`, so the linker aligns them as
    // a `Module` without padding in between, as a type's size is a multiple of
    // its alignment. The statics are immutable.
    unsafe { core::slice::from_raw_parts(begin, len) }
}

/// Calls the entry points of all [built-in](builtin) modules.
pub fn init_builtin() {
    for module in builtin() {
        klog::info!("Initializing module {} {}", module.name, module.version);

        if let Err(error) = (module.entry)() {
            klog::error!("Module {} failed to initialize: {error}", module.name);
        }
    }
}
