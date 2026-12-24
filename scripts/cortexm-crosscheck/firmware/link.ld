ENTRY(start)
SECTIONS {
  .text 0x08000000 : { KEEP(*(.vectors)) *(.text .text.*) *(.rodata .rodata.*) }
  /DISCARD/ : { *(.ARM.*) *(.comment) }
}
