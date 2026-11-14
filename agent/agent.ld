/* The toolkit's code region in IOS-MCP (TOOLKIT_TEXT_START and TOOLKIT_TEXT_LENGTH in the fork's
 * instant_patches_common.h), mapped read/write and executable */
OUTPUT_ARCH(arm)
ENTRY(run)
SECTIONS
{
	. = 0x05120000;
	.text : {
		*(.text.entry)
		*(.text*)
	}
	.rodata : { *(.rodata*) }
	. = ALIGN(64);
	.bss : {
		__bss_start = .;
		*(.bss*) *(COMMON)
		. = ALIGN(4);
		__bss_end = .;
	}
	.stack (NOLOAD) : {
		. = ALIGN(8);
		__stack_start = .;
		. += 0x2000;
		__stack_end = .;
	}
	.server_stack (NOLOAD) : {
		. = ALIGN(8);
		__server_stack_start = .;
		. += 0x2000;
		__server_stack_end = .;
	}
	.led_stack (NOLOAD) : {
		. = ALIGN(8);
		__led_stack_start = .;
		. += 0x1000;
		__led_stack_end = .;
	}
	/DISCARD/ : { *(*) }
}
ASSERT(. <= 0x05140000, "the agent does not fit the toolkit's region")
