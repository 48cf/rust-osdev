/* Adds the section of initgraph tasks to the default layout when linking
 * the tests of this crate on the host, like the linker script of the kernel
 * does. The tasks are written to, so the section goes after `.data`. */
SECTIONS
{
    .init_tasks : ALIGN(8) {
        __init_tasks_begin = .;
        KEEP(*(.init_tasks))
        __init_tasks_end = .;
    }
}
INSERT AFTER .data;
