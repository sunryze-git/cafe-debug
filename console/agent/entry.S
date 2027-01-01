/* minute loads the file verbatim and owns the next-plugin pointer at entry + 16. */
.syntax unified
.arm
.section .ipx,"ax",%progbits
.global kern_entry, mcp_entry
.type kern_entry, %function
.type mcp_entry, %function
kern_entry:
	b .Linit
mcp_entry:
	b cafe_start
	.space 8
	.word 0
.Lrelocated:
	.word 0
.Lbase:
	.word 0
	.word 0

/* The four limits are link-time differences, usable before the GOT is ready.
 * The build rejects dynamic relocations other than R_ARM_RELATIVE. */
.Linit:
	adr r0, kern_entry
	sub r0, r0, #0x200
	ldr r1, .Lrelocated
	cmp r1, #0
	bxne lr
	str r0, .Lbase
	adr r3, .Llimits
	ldmia r3, {r1,r2,r3}
	mov ip, #0
.Lzero:
	cmp r1, r2
	strlo ip, [r0, r1]
	addlo r1, r1, #4
	blo .Lzero
	ldr r2, .Lrel_end
.Lfixup:
	cmp r3, r2
	bhs .Lready
	ldr r1, [r0, r3]
	ldr ip, [r0, r1]
	add ip, ip, r0
	str ip, [r0, r1]
	add r3, r3, #8
	b .Lfixup
.Lready:
	mov r1, #1
	str r1, .Lrelocated
#ifdef CAFE_SMOKE
	bx lr
#else
	b cafe_kernel
#endif
.Llimits:
	.word __bss_start - kern_entry + 0x200
	.word __bss_end - kern_entry + 0x200
	.word __rel_start - kern_entry + 0x200
.Lrel_end:
	.word __rel_end - kern_entry + 0x200

.section .note.GNU-stack,"",%progbits
