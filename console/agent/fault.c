#include "fault.h"
#include "config.h"
#include "mcp.h"
#include "kernel.h"

/* The kernel's handlers of data aborts (0x0812a1ac), instruction fetch aborts (0x0812a134), illegal
 * instructions (0x08129e50), bad stacks at a system call (0x08129df8) and swi instructions, which IOSU does
 * not use for system calls (0x08129d80), panic when the process's bit is set here. Otherwise the thread stays
 * stopped. */
#define PANIC_MASK 0x081430c4
#define PANIC_MASK_DEFAULT 0xffffffff
/* IOS-MCP (1) to IOS-TEST (13). The kernel's own bit stays set, and it panics for any pid above 13. */
#define PROCESSES 0x3ffe

/* Stroopwafel starts those handlers and the kernel's panic with a jump to code of its own, which prints to
 * a debug port and then loops forever in the kernel: all of IOSU freezes, whatever the mask says. These are
 * the instructions it replaced. */
#define HOOK_LOAD 0xe59f3000 /* ldr r3, [pc] */
#define HOOK_JUMP 0xe12fff13 /* bx r3 */
#define HOOK_WORDS 3
static const struct {
	uint32_t address, code[HOOK_WORDS];
} handlers[] = {
	{ 0x0812a1ac, { 0xe59f306c, 0xe5901054, 0xe5932000 } },
	{ 0x0812a134, { 0xe59f3064, 0xe5901054, 0xe5932000 } },
	{ 0x08129e50, { 0xe59f3048, 0xe52de004, 0xe1a0e000 } },
	{ 0x08129aa0, { 0xeb000782, 0xebffdc19, 0xebffff4a } },
};
#define HANDLERS (sizeof handlers / sizeof handlers[0])

/* IOS_Panic (0x08129ce0) copies the caller's message to the thread's kernel stack and then calls the kernel's
 * panic, without looking at the mask. This ends it like a bad stack at a system call instead, which stops the
 * thread if its bit is clear. It first saves the copy's address as the thread's status register, which no
 * fault writes and no status looks like. Interrupts are off, as one would save the real status.
 * A message that cannot be read enters at the second instruction, with an empty copy. */
static const struct {
	uint32_t address, original, patched;
} panic_exit[] = {
	{ 0x08129d5c, 0xebffff30, 0xe1a00000 }, /* nop */
	{ 0x08129d60, 0xe1a01005, 0xeb001284 }, /* bl 0x0812e778, which turns interrupts off */
	{ 0x08129d64, 0xe59f0010, 0xe59f3008 }, /* ldr r3, =CURRENT_THREAD */
	{ 0x08129d68, 0xebffff2d, 0xe5933000 }, /* ldr r3, [r3] */
	{ 0x08129d6c, 0xe28dd084, 0xe5837000 }, /* str r7, [r3] */
	{ 0x08129d70, 0xe8bd80f0, 0xea001038 }, /* b 0x0812de58 */
};
#define PANIC_EXIT_WORDS (sizeof panic_exit / sizeof panic_exit[0])
/* bl 0x08129a24, the kernel's panic, at the second instruction. r0 is the empty copy there. */
#define PANIC_DIRECTLY 0xebffff2f
/* The copy's place below the top of the thread's kernel stack. It always ends in a zero byte. */
#define MESSAGE_BELOW_TOP 0x94

/* The kernel's code. System calls run there on the thread that made them, so a fault in one stops that thread. */
#define KERNEL_CODE_START 0x08120000
#define KERNEL_CODE_END 0x08135000

/* The kernel's thread table: a thread's id is its slot, and a slot stays in use while its thread is stopped */
#define THREAD_TABLE 0xffff4d78
#define CONTEXT_SIZE 0xc8
#define THREADS 180
enum {
	/* r0 to r12, sp, lr and pc follow the status register */
	R0 = 0x04,
	PC = 0x40,
	STATE = 0x50,
	PID = THREAD_PID,
	ID = 0x58,
	/* The registers at the last system call or illegal instruction, laid out as at the context's start.
	 * Its sp, at 0xa4, is the one the kernel's own panic message prints. */
	CALL = 0x6c,
	KERNEL_STACK_TOP = 0xb0,
};
#define STOPPED_BY_FAULT 6

/* The illegal instruction handler looks for a system call first, and leaves the instruction it compares
 * with in r8, the faulting one in r10 and that without its call number in r9 */
#define SYSTEM_CALL 0xe7f000f0
#define CALL_NUMBER 0xff00
#define THUMB_STATE 0x20

/* A panic message must belong to the stopped thread that supplied it. */
int fault_word_allowed (uint32_t address, int writing, uint32_t value, uint32_t context)
{
	if (address == PANIC_MASK)
		return !writing || value == PANIC_MASK_DEFAULT || value == (PANIC_MASK_DEFAULT & ~PROCESSES);
	if (!writing && (address == CURRENT_THREAD || address - THREAD_TABLE < CONTEXT_SIZE * THREADS))
		return 1;
	for (uint32_t i = 0; i < HANDLERS; i++) {
		uint32_t offset = address - handlers[i].address;
		if (offset < 4 * HOOK_WORDS)
			return !writing || value == handlers[i].code[offset / 4];
	}
	for (uint32_t i = 0; i < PANIC_EXIT_WORDS; i++)
		if (address == panic_exit[i].address)
			return !writing || value == panic_exit[i].original || value == panic_exit[i].patched
			       || (i == 1 && value == PANIC_DIRECTLY);
	if (writing || context - THREAD_TABLE >= CONTEXT_SIZE * THREADS || (context - THREAD_TABLE) % CONTEXT_SIZE)
		return 0;
	const volatile uint32_t *thread = (const volatile uint32_t *) (uintptr_t) context;
	uint32_t message = thread[KERNEL_STACK_TOP / 4] - MESSAGE_BELOW_TOP;
	return thread[STATE / 4] == STOPPED_BY_FAULT && thread[0] == message && address - message < PANIC_MESSAGE;
}

static int watching, tried;
static uint32_t screen_thread;

static uint32_t kernel_read (uint32_t address)
{
	return kernel_command (KERNEL_READ32, address, 0, 0);
}

/* The calling thread's context, or 0 when the kernel's thread table is not laid out as expected */
static uint32_t find_own_context (void)
{
	uint32_t current = kernel_read (CURRENT_THREAD);
	for (uint32_t id = 0; id < THREADS; id++) {
		uint32_t context = THREAD_TABLE + id * CONTEXT_SIZE;
		if (context == current)
			return kernel_read (context + ID) == id && kernel_read (context + PID) == PID_MCP ? context : 0;
	}
	return 0;
}

/* Whether every handler is the kernel's own or has Stroopwafel's hook */
static int handlers_known (void)
{
	for (uint32_t i = 0; i < HANDLERS; i++) {
		uint32_t load = kernel_read (handlers[i].address), jump = kernel_read (handlers[i].address + 4);
		if ((load != HOOK_LOAD || jump != HOOK_JUMP)
		    && (load != handlers[i].code[0] || jump != handlers[i].code[1]
			|| kernel_read (handlers[i].address + 8) != handlers[i].code[2]))
			return 0;
	}
	return 1;
}

static int panic_exit_known (void)
{
	for (uint32_t i = 0; i < PANIC_EXIT_WORDS; i++)
		if (kernel_read (panic_exit[i].address) != panic_exit[i].original)
			return 0;
	return 1;
}

static void write_panic_exit (uint32_t i, uint32_t instruction)
{
	kernel_command (KERNEL_WRITE32, panic_exit[i].address, instruction, 0);
}

/* A thread may panic between two writes, so both ways in lead to the kernel's panic while the instructions
 * after them change */
static void patch_panic_exit (void)
{
	write_panic_exit (1, PANIC_DIRECTLY);
	for (uint32_t i = 2; i < PANIC_EXIT_WORDS; i++)
		write_panic_exit (i, panic_exit[i].patched);
	write_panic_exit (1, panic_exit[1].patched);
	write_panic_exit (0, panic_exit[0].patched);
}

static void restore_panic_exit (void)
{
	write_panic_exit (0, panic_exit[0].original);
	write_panic_exit (1, PANIC_DIRECTLY);
	for (uint32_t i = 2; i < PANIC_EXIT_WORDS; i++)
		write_panic_exit (i, panic_exit[i].original);
	write_panic_exit (1, panic_exit[1].original);
}

static void restore_handlers (void)
{
	for (uint32_t i = 0; i < HANDLERS; i++)
		for (uint32_t word = 0; word < HOOK_WORDS; word++)
			kernel_command (KERNEL_WRITE32, handlers[i].address + 4 * word, handlers[i].code[word], 0);
}

static int start_watching (void)
{
	uint32_t own = find_own_context ();
	uint32_t mask = kernel_read (PANIC_MASK);
	int known = handlers_known (), exit_known = panic_exit_known ();
	if (!own || mask != PANIC_MASK_DEFAULT || !known || !exit_known) {
		mcp_printf ("cafe-debug: IOSU fault screen off: thread %08x, panic mask %08x, handlers %d, IOS_Panic %d\n",
			    own, mask, known, exit_known);
		return 0;
	}
	screen_thread = own;
	restore_handlers ();
	patch_panic_exit ();
	kernel_command (KERNEL_WRITE32, PANIC_MASK, mask & ~PROCESSES, 0);
	mcp_printf ("cafe-debug: IOSU fault screen on: panic mask %08x\n", kernel_read (PANIC_MASK));
	return 1;
}

int fault_watch (void)
{
	if (!tried && config_enabled (CONFIG_IOSU_FAULT_SCREEN)) {
		tried = 1;
		watching = start_watching ();
	}
	return watching;
}

FaultScan fault_scan (void)
{
	FaultScan scan = { 0, 0, 0 };
	if (!watching)
		return scan;
	for (uint32_t id = 0; id < THREADS; id++) {
		uint32_t context = THREAD_TABLE + id * CONTEXT_SIZE;
		if (kernel_read (context + STATE) != STOPPED_BY_FAULT)
			continue;
		if (!scan.count++)
			scan.context = context;
		scan.processes |= 1u << (kernel_read (context + PID) & 31);
	}
	return scan;
}

/* Copies the message as one line of printable characters */
static void read_message (uint32_t context, uint32_t address, char *message)
{
	uint32_t length = 0, word = 0;
	for (uint32_t i = 0; i < PANIC_MESSAGE - 1; i++) {
		if (!(i & 3))
			word = kernel_command (KERNEL_READ32, address + i, 0, context);
		char c = word >> (24 - 8 * (i & 3));
		if (!c)
			break;
		message[i] = c < 0x20 || c > 0x7e ? ' ' : c;
		if (message[i] != ' ')
			length = i + 1;
	}
	message[length] = 0;
}

void fault_read (uint32_t context, FaultReport *report)
{
	*report = (FaultReport) { 0 };
	uint32_t message = kernel_read (context + KERNEL_STACK_TOP) - MESSAGE_BELOW_TOP;
	uint32_t illegal = kernel_read (context + R0 + 4 * 10);
	if (kernel_read (context) == message) {
		report->panicked = 1;
		read_message (context, message, report->message);
	} else if (kernel_read (context + R0 + 4 * 8) == SYSTEM_CALL
		   && kernel_read (context + R0 + 4 * 9) == (illegal & ~CALL_NUMBER))
		report->illegal = 1;
	uint32_t saved = context + (report->illegal || report->panicked ? CALL : 0);
	report->process = kernel_read (context + PID);
	report->thread = kernel_read (context + ID);
	for (uint32_t i = 0; i < FAULT_REGISTERS; i++)
		report->registers[i] = kernel_read (saved + (i < FAULT_R0 ? PC - 4 * i : R0 + 4 * (i - FAULT_R0)));
	report->in_kernel = report->registers[FAULT_PC] >= KERNEL_CODE_START
			    && report->registers[FAULT_PC] < KERNEL_CODE_END;
	if (report->illegal)
		report->instruction = report->registers[FAULT_PC] - (kernel_read (saved) & THUMB_STATE ? 2 : 4);
}

void fault_check_screen_thread (void)
{
	if (watching && kernel_read (screen_thread + STATE) == STOPPED_BY_FAULT) {
		/* Or it would only stop this thread too */
		restore_panic_exit ();
		kernel_command (KERNEL_WRITE32, PANIC_MASK, PANIC_MASK_DEFAULT, 0);
		mcp_panic ("cafe-debug: the screen thread was stopped by a fault: pc=0x%08x\n",
			   kernel_read (screen_thread + PC));
	}
}
