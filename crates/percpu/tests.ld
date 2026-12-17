/* Adds the per-CPU sections to the default layout when linking the tests of
 * this crate on the host, like the linker script of the kernel does, with
 * room for the regions of 31 more CPUs right after the boot CPU's, where the
 * kernel maps them. The regions are written to, so they go after `.data`. */
SECTIONS
{
    .percpu_init : ALIGN(8) {
        __percpu_init_start = .;
        KEEP(*(.percpu_init))
        __percpu_init_end = .;
    }
    .percpu : ALIGN(4096) {
        __percpu_start = .;
        KEEP(*(.percpu))
        . = ALIGN(4096);
        __percpu_end = .;
        . += 31 * (__percpu_end - __percpu_start);
    }
}
INSERT AFTER .data;
