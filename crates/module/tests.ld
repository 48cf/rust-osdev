/* Adds the section of built-in modules to the default layout when linking
 * the tests of this crate on the host, like the linker script of the kernel
 * does. */
SECTIONS
{
    .modules : ALIGN(8) {
        __modules_begin = .;
        KEEP(*(.modules))
        __modules_end = .;
    }
}
INSERT AFTER .data.rel.ro;
