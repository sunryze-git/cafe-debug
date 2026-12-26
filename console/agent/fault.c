#include "fault.h"
#include "config.h"
#include "mcp.h"

/* The kernel's handlers of data aborts (0x0812a1ac), instruction fetch aborts (0x0812a134), illegal
 * instructions (0x08129e50) and bad stacks at a system call (0x08129df8) panic when the process's bit is
 * set here. Otherwise the thread stays stopped. */
#define PANIC_MASK 0x081430c4
#define PANIC_MASK_DEFAULT 0xffffffff
/* IOS-MCP (1) to IOS-TEST (13). The kernel's own bit stays set, and it panics for any pid above 13. */
#define PROCESSES 0x3ffe
#define PID_MCP 1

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

#define CURRENT_THREAD 0x08173ba0
/* The kernel's thread table: a thread's id is its slot, and a slot stays in use while its thread is stopped */
#define THREAD_TABLE 0xffff4d78
#define CONTEXT_SIZE 0xc8
#define THREADS 180
enum {
	/* r0 to r12, sp, lr and pc follow the status register */
	R0 = 0x04,
	PC = 0x40,
	STATE = 0x50,
	PID = 0x54,
	ID = 0x58,
	/* The registers at the last system call or illegal instruction, laid out as at the context's start.
	 * Its sp, at 0xa4, is the one the kernel's own panic message prints. */
	CALL = 0x6c,
};
#define STOPPED_BY_FAULT 6

/* The illegal instruction handler looks for a system call first, and leaves the instruction it compares
 * with in r8, the faulting one in r10 and that without its call number in r9 */
#define SYSTEM_CALL 0xe7f000f0
#define CALL_NUMBER 0xff00
#define THUMB_STATE 0x20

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
	int known = handlers_known ();
	if (!own || mask != PANIC_MASK_DEFAULT || !known) {
		mcp_printf ("cafe-debug: IOSU fault screen off: thread %08x, panic mask %08x, handlers %d\n", own,
			    mask, known);
		return 0;
	}
	screen_thread = own;
	restore_handlers ();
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

void fault_read (uint32_t context, FaultReport *report)
{
	*report = (FaultReport) { 0 };
	uint32_t illegal = kernel_read (context + R0 + 4 * 10);
	if (kernel_read (context + R0 + 4 * 8) == SYSTEM_CALL
	    && kernel_read (context + R0 + 4 * 9) == (illegal & ~CALL_NUMBER))
		report->illegal = 1;
	uint32_t saved = context + (report->illegal ? CALL : 0);
	report->process = kernel_read (context + PID);
	report->thread = kernel_read (context + ID);
	for (uint32_t i = 0; i < FAULT_REGISTERS; i++)
		report->registers[i] = kernel_read (saved + (i < FAULT_R0 ? PC - 4 * i : R0 + 4 * (i - FAULT_R0)));
	if (report->illegal)
		report->instruction = report->registers[FAULT_PC] - (kernel_read (saved) & THUMB_STATE ? 2 : 4);
}

void fault_check_screen_thread (void)
{
	if (watching && kernel_read (screen_thread + STATE) == STOPPED_BY_FAULT)
		mcp_panic ("cafe-debug: the screen thread was stopped by a fault: pc=0x%08x\n",
			   kernel_read (screen_thread + PC));
}
