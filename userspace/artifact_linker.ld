OUTPUT_FORMAT(elf64-x86-64)
OUTPUT_ARCH(i386:x86-64)
ENTRY(_start)
/* L01 S1 artifact probe: text, one report/command page at DATA, 18 RW buffer
   pages (an unaligned 64 KiB range spans 17), then one read-only guard page
   whose position makes "17th page not writable" testable. */
PHDRS {
  text PT_LOAD FLAGS(5);
  data PT_LOAD FLAGS(6);
  guard PT_LOAD FLAGS(4);
}
SECTIONS {
  . = 0x40000000;
  .text : ALIGN(4096) { KEEP(*(.text.entry)) *(.text .text.*) } :text
  /* Compiler constants stay in the RX image; the guard page holds only the guard. */
  .rodata : { *(.rodata .rodata.*) } :text
  ASSERT(. <= 0x40010000, "artifact probe text overlaps DATA")
  . = 0x40010000;
  .data : ALIGN(4096) { KEEP(*(.data.report)) *(.data .data.*) *(.got .got.*) } :data
  ASSERT(artifact_report == 0x40010000, "artifact probe DATA ABI moved")
  ASSERT(. <= 0x40011000, "artifact probe report exceeds one page")
  . = 0x40011000;
  .bss (NOLOAD) : { KEEP(*(.bss.buffer)) *(.bss .bss.*) *(COMMON) } :data
  ASSERT(artifact_buffer == 0x40011000, "artifact probe buffer moved")
  ASSERT(. == 0x40023000, "artifact probe buffer must end at the guard page")
  . = 0x40023000;
  .guard : ALIGN(4096) { KEEP(*(.artifact_guard)) } :guard
  ASSERT(artifact_guard == 0x40023000, "artifact probe guard page moved")
  ASSERT(SIZEOF(.guard) == 0x1000, "artifact probe guard is exactly one page")
  /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) *(.llvm_addrsig) }
}
