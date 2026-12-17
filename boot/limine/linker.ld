ENTRY(_start)

PHDRS
{
    text    PT_LOAD FLAGS(5); /* R-X */
    rodata  PT_LOAD FLAGS(4); /* R-- */
    data    PT_LOAD FLAGS(6); /* RW- */
    percpu  PT_LOAD FLAGS(6); /* RW- */
}

SECTIONS
{
    . = 0xffffffff80000000;

    /* The boundaries of the segments, which are mapped with the permissions
     * of their segment, see `paging.rs`. */
    __text_start = .;
    .text : {
        *(.text .text.*)
    } :text
    __text_end = .;

    . = ALIGN(CONSTANT(MAXPAGESIZE));
    __rodata_start = .;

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

    /* Initial values of per-CPU variables, see the `percpu` crate. */
    .percpu_init : ALIGN(8) {
        __percpu_init_start = .;
        KEEP(*(.percpu_init))
        __percpu_init_end = .;
    } :rodata
    __rodata_end = .;

    . = ALIGN(CONSTANT(MAXPAGESIZE));
    __data_start = .;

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
    __data_end = .;

    /* The per-CPU region of the boot CPU, see the `percpu` crate. It is the
     * last section, so that the regions of the other CPUs can follow it, and
     * in its own segment, as `.bss` would be written to the file if a section
     * with contents followed it in the same segment. */
    . = ALIGN(CONSTANT(MAXPAGESIZE));
    .percpu : {
        __percpu_start = .;
        KEEP(*(.percpu))
        . = ALIGN(CONSTANT(MAXPAGESIZE));
        __percpu_end = .;
    } :percpu

    /DISCARD/ : {
        /* Unwinding is not supported yet. */
        *(.eh_frame .eh_frame_hdr)
        *(.note .note.*)
    }
}
