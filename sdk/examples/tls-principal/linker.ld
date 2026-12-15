OUTPUT_FORMAT(elf64-x86-64)
OUTPUT_ARCH(i386:x86-64)
ENTRY(_start)
PHDRS { entry PT_LOAD FLAGS(5); startup PT_LOAD FLAGS(6); readonly PT_LOAD FLAGS(4); data PT_LOAD FLAGS(6); code PT_LOAD FLAGS(5); }
SECTIONS {
  . = 0x40000000;
  .text.entry : ALIGN(4096) { KEEP(*(.text.entry)) } :entry
  ASSERT(SIZEOF(.text.entry) > 0 && SIZEOF(.text.entry) <= 0x1000, "TLS principal entry exceeds one page")
  . = 0x40020000;
  .app.startup : ALIGN(4096) { KEEP(*(.app.startup)) } :startup
  ASSERT(app_startup == 0x40020000 && SIZEOF(.app.startup) == 1024, "TLS principal startup layout moved")
  . = 0x40030000;
  .rodata : ALIGN(4096) { *(.data.rel.ro .data.rel.ro.*) *(.rodata .rodata.*) } :readonly
  ASSERT(SIZEOF(.rodata) <= 0x20000, "TLS principal readonly data exceeds 128 KiB")
  . = 0x40080000;
  .data : ALIGN(4096) { *(.data .data.*) *(.got .got.*) } :data
  .bss (NOLOAD) : { *(.bss .bss.*) *(COMMON) } :data
  ASSERT(. <= 0x40090000, "TLS principal mutable data exceeds 64 KiB")
  . = 0x40100000;
  .text : ALIGN(4096) { *(.text .text.*) } :code
  ASSERT(SIZEOF(.text) <= 0x80000, "TLS principal code exceeds 512 KiB")
  /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) *(.llvm_addrsig) }
}
