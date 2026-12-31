ENTRY(_start)
SECTIONS
{
  . = 0;
  .text : { KEEP(*(.head)) *(.text .text.*) }
  .rodata : ALIGN(16) { *(.rodata .rodata.*) *(.data.rel.ro .data.rel.ro.*) }
  .data : ALIGN(16) { *(.data .data.*) }
  /* No writable globals: the only memory this program writes is its stack and the UART registers. */
  .bss (NOLOAD) : ALIGN(16) { *(.bss .bss.*) *(COMMON) }
  ASSERT(SIZEOF(.bss) == 0 && SIZEOF(.data) == 0, "no writable globals allowed")
  . = ALIGN(4096);
  __stack_start = .;
  . += 0x10000;
  __stack_end = .;
  __image_size = ABSOLUTE(.);
  /DISCARD/ : { *(.eh_frame*) *(.comment) *(.got .got.*) }
}
