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

static int start_watching (void)
{
	uint32_t own = find_own_context ();
	uint32_t mask = kernel_read (PANIC_MASK);
	if (!own || mask != PANIC_MASK_DEFAULT) {
		mcp_printf ("cafe-debug: IOSU fault screen off: thread %08x, panic mask %08x\n", own, mask);
		return 0;
	}
	screen_thread = own;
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
