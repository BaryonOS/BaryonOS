OUTPUT_FORMAT(elf64-x86-64)
OUTPUT_ARCH(i386:x86-64)
ENTRY(_start)
PHDRS { entry PT_LOAD FLAGS(5); startup PT_LOAD FLAGS(6); readonly PT_LOAD FLAGS(4); data PT_LOAD FLAGS(6); code PT_LOAD FLAGS(5); }
SECTIONS {
  . = 0x40000000;
  .text.entry : ALIGN(4096) { KEEP(*(.text.entry)) } :entry
  ASSERT(SIZEOF(.text.entry) > 0 && SIZEOF(.text.entry) <= 0x1000, "entry exceeds one page")
  . = 0x40020000;
  .startup : ALIGN(4096) { KEEP(*(.app.startup)) } :startup
  ASSERT(app_startup == 0x40020000 && SIZEOF(.startup) == 1024, "startup ABI moved")
  . = 0x40030000;
  /* Consume static font pointer tables before the later writable wildcard. */
  .rodata : ALIGN(4096) { *(.data.rel.ro .data.rel.ro.*) *(.rodata .rodata.*) } :readonly
  ASSERT(SIZEOF(.rodata) <= 0x80000, "readonly exceeds 512 KiB")
  . = 0x400b0000;
  .data : ALIGN(4096) { *(.data .data.*) *(.got .got.*) } :data
  /* Pack Rust statics into the same writable pages as .data. Only the
     document buffers need a new page. Keep all zero-fill out of the file. */
  .bss (NOLOAD) : { *(.bss._*) } :data
  .buffers (NOLOAD) : ALIGN(4096) { *(.bss .bss.*) *(COMMON) } :data
  ASSERT(. <= 0x40140000, "data/BSS exceeds 576 KiB")
  . = 0x40140000;
  .text : ALIGN(4096) { *(.text .text.*) } :code
  /* Fixed RX-only budget (ADR-MATERIAL-LIBRARY-20261102, 160->176 KiB on 26 Nov
     2026; code 176->192 KiB and data 256->512 KiB on 23 Dec 2026, 512->576 KiB on
     30 Dec 2026: 22 languages of 16 bytes for each text); R, startup, entry,
     stack and kernel per-process quotas stay unchanged. */
  ASSERT(SIZEOF(.text) <= 0x30000, "code exceeds 192 KiB")
  /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) *(.llvm_addrsig) }
}
