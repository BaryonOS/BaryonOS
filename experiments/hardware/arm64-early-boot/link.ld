ENTRY(_start)
SECTIONS
{
  . = 0;
  .text : { KEEP(*(.head)) *(.text .text.*) }
  .rodata : ALIGN(16) { *(.rodata .rodata.*) }
  /* Any absolute pointer the compiler would need to relocate lands here; there must be none,
     so a silent absolute reference in an otherwise PC-relative image is caught at link time. */
  .data.rel.ro : ALIGN(16) { *(.data.rel.ro .data.rel.ro.*) }
  ASSERT(SIZEOF(.data.rel.ro) == 0, "no absolute-address pointers (.data.rel.ro) allowed")
  .data : ALIGN(16) { *(.data .data.*) }
  /* No writable globals: the only memory this program writes is its stack and the UART registers. */
  .bss (NOLOAD) : ALIGN(16) { *(.bss .bss.*) *(COMMON) }
  ASSERT(SIZEOF(.bss) == 0 && SIZEOF(.data) == 0, "no writable globals allowed")
  . = ALIGN(4096);
  __stack_start = .;
  . += 0x10000;
  __stack_end = .;
  . += 9 * 4096;    /* map::TABLES pages */
  __tables_end = .;
  __image_size = ABSOLUTE(.);
  /DISCARD/ : { *(.eh_frame*) *(.comment) *(.got .got.*) }
}
