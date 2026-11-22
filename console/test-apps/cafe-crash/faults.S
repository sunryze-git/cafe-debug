	.section .text
	.align 2
	.global demo_null_read
	.type demo_null_read, @function
demo_null_read:
	li 3, 0
	.global demo_null_fault
demo_null_fault:
	lwz 3, 4(3)
	.global demo_null_resume
demo_null_resume:
	blr
	.size demo_null_read, .-demo_null_read

	.global demo_bad_instruction
	.type demo_bad_instruction, @function
demo_bad_instruction:
	.long 0
	blr
	.size demo_bad_instruction, .-demo_bad_instruction

	.global demo_bad_fetch
	.type demo_bad_fetch, @function
demo_bad_fetch:
	li 3, 0
	mtctr 3
	bctr
	.size demo_bad_fetch, .-demo_bad_fetch
