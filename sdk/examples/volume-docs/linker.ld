OUTPUT_FORMAT(elf64-x86-64)
OUTPUT_ARCH(i386:x86-64)
ENTRY(_start)
PHDRS { text PT_LOAD FLAGS(5); data PT_LOAD FLAGS(6); readonly PT_LOAD FLAGS(4); }
SECTIONS {
  . = 0x40000000;
  .text : ALIGN(4096) { KEEP(*(.text.entry)) *(.text .text.*) } :text
  /* 128 KiB text window: the startup page moved from 0x40010000 to 0x40020000
     because the volume service with the KEY1 seal path linked measured
     67,795-68,531 bytes of .text, above the former 64 KiB bound (#1067).
     The bound stays enforced here and by tools/tests/test_app_startup_layout.py. */
  ASSERT(SIZEOF(.text) > 0 && SIZEOF(.text) <= 0x20000, "app text exceeds startup boundary")
  . = 0x40020000;
  .data : ALIGN(4096) { KEEP(*(.app.startup)) *(.data .data.*) *(.got .got.*) } :data
  .bss (NOLOAD) : { *(.bss .bss.*) *(COMMON) } :data
  ASSERT(app_startup == 0x40020000, "existing startup layout moved")
  /* The volume service keeps its state here: with table v7 it is larger than
     its 64 KiB stack can hold beside the deepest commit path. */
  ASSERT(. <= 0x40040000, "app data exceeds 128 KiB")
  . = 0x40040000;
  .rodata : ALIGN(4096) { *(.rodata .rodata.*) } :readonly
  /* The v2 volume service carries more read-only tables than the catalog
     example, mostly the empty table that recovery starts from (34 KiB in v7);
     64 KiB keeps rodata well inside the 0x40040000..0x60000000 window. */
  ASSERT(SIZEOF(.rodata) <= 0x10000, "app rodata exceeds bounded budget")
  /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) *(.llvm_addrsig) }
}
