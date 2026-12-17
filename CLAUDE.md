# Conventions

## Commit messages

- Format: `<module>: <Sentence>`, with several modules separated by commas,
  e.g. `mm, limine: Keep the kernel's page tables`. No trailing period.
- After a blank line, the only trailer is `Assisted-by: Claude Code (<model>)`.
- No `Co-Authored-By` trailer, no "Generated with Claude Code" line, and no
  other attribution.
- Check `git log` before writing a message, and match it.

## Imports

Import items, never modules: no `use core::ptr;`, and no `ptr,` inside a
`use core::{...}` group. Either import the item (`use core::cell::UnsafeCell;`)
or write the full path where it is used (`core::ptr::null_mut()`).

- Free functions are written out in full rather than imported, e.g.
  `core::hint::spin_loop()`, `core::ptr::null()`, `std::env::var()`.
- `Debug`/`Display` impls import `core::fmt::{Debug, Display, Formatter}` as
  needed, but write the return type as `core::fmt::Result`.
- Exceptions:
  - `cpu::x86_64::msr` may be imported as a module and used as `msr::read(...)`.
  - Re-exports that switch implementations, like `sync`'s `shim.rs` choosing
    between `core` and `loom`, stay.

## Small helpers

Don't write functions, closures or local variables that only rename a simple
expression. Write the expression at each use instead, even if it is wordier:

- `fn page_size() -> usize { Arch::PAGE_SIZE as usize }`
- `let page = Arch::PAGE_SIZE;`
- test helpers like `fn address(x) -> VirtualAddress { VirtualAddress::new(x) }`
- `fn end(&self) { self.start + self.size }`

The same goes for comments that restate the code or note trivia, e.g.
"Present pages are always readable".

Keep these, even when they are short:

- Docs on every public function and trait member.
- Wrappers around unsafe operations, e.g. `unsafe { &*pointer }`, or a single
  `asm!` that reads a register.
- Wrappers that keep something private that shouldn't be public.
- Constructors (`new`, `with_priority`).
- Predicates and accessors in the spirit of `is_empty`, e.g. `is_boot`,
  `flags()`, `left()`.
- Functions that wrap a complex operation: formulas, walks and decodes, e.g.
  `round`, `leaf_size`, `leftmost`, `Level::from_bits`.
- Helpers that keep an easy-to-get-wrong calculation in one place, even if it
  is one expression, e.g. klog's ring `offset(position)`.
- Functions that name a step of an algorithm, e.g. `reserve` and `unreserve`.

## Init stages

`init::Stage` statics (e.g. `mm::PAGE_ALLOCATOR_READY`) are defined in their
crate's `lib.rs`, after the `pub use` lines, with their doc comment, and not in
a submodule that `lib.rs` re-exports.
