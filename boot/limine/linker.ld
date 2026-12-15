ENTRY(_start)

PHDRS
{
    text    PT_LOAD FLAGS(5); /* R-X */
    rodata  PT_LOAD FLAGS(4); /* R-- */
    data    PT_LOAD FLAGS(6); /* RW- */
}

SECTIONS
{
    . = 0xffffffff80000000;

    .text : {
        *(.text .text.*)
    } :text

    . = ALIGN(CONSTANT(MAXPAGESIZE));

    .rodata : {
        *(.rodata .rodata.*)
        *(.srodata .srodata.*)
    } :rodata

    .data.rel.ro : {
        *(.data.rel.ro .data.rel.ro.*)
    } :rodata

    /* Built-in modules, see the `module` crate. The symbols are defined here
     * so that they exist even if no module is built in. */
    .modules : ALIGN(8) {
        __modules_begin = .;
        KEEP(*(.modules))
        __modules_end = .;
    } :rodata

    . = ALIGN(CONSTANT(MAXPAGESIZE));

    .limine_requests : {
        KEEP(*(.limine_requests_start))
        KEEP(*(.limine_requests))
        KEEP(*(.limine_requests_end))
    } :data

    .data : {
        *(.data .data.*)
        *(.sdata .sdata.*)
        *(.got .got.*)
    } :data

    /* Tasks of the initgraph, see the `init` crate. They are writable, as
     * they track whether they ran. */
    .init_tasks : ALIGN(8) {
        __init_tasks_begin = .;
        KEEP(*(.init_tasks))
        __init_tasks_end = .;
    } :data

    .bss : {
        *(.sbss .sbss.*)
        *(.bss .bss.*)
        *(COMMON)
    } :data

    /DISCARD/ : {
        /* Unwinding is not supported yet. */
        *(.eh_frame .eh_frame_hdr)
        *(.note .note.*)
    }
}
