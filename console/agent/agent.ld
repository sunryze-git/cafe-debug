/* minute reserves the largest segment end. wafel_core scans the dynamic
 * symbols up to the start of the string table. */
OUTPUT_ARCH(arm)
ENTRY(kern_entry)
PHDRS {
	image PT_LOAD FILEHDR PHDRS FLAGS(7);
	metadata PT_DYNAMIC FLAGS(6);
}
SECTIONS {
	. = 0x200;
	.text : { KEEP(*(.ipx)) *(.text .text.*) } :image
	.rodata : { *(.rodata .rodata.*) } :image
	.dynsym : { *(.dynsym) } :image
	.dynstr : { *(.dynstr) } :image
	.hash : { *(.hash) } :image
	.gnu.hash : { *(.gnu.hash) } :image
	.dynamic : { *(.dynamic) } :image :metadata
	.rel.dyn : { __rel_start = .; *(.rel.*) __rel_end = .; } :image
	.got : { *(.got .got.*) } :image
	.data : { *(.data .data.*) } :image
	.bss (NOLOAD) : ALIGN(64) {
		__bss_start = .;
		*(.bss .bss.* COMMON)
		. = ALIGN(8);
		__bss_end = .;
	} :image
	/DISCARD/ : { *(.ARM.exidx* .ARM.extab* .comment .note.* .eh_frame*) }
}
ASSERT(kern_entry == 0x200 && mcp_entry == 0x204, "bad IPX entry vector")
ASSERT(ADDR(.dynstr) == ADDR(.dynsym) + SIZEOF(.dynsym), "IPX symbol table padding")
