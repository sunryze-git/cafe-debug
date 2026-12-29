/* Host checks of iosu_fault_screen: screen.c and fault.c against a fake IOSU kernel with a thread table, a
 * panic mask and reset registers. The kernel fails the test on any other address, since reading one the real
 * kernel has not mapped is fatal. No file function is linked, so nothing here can wait for IOS-FS. */
#include <assert.h>
#include <setjmp.h>
#include <stdio.h>
#include <string.h>

#include "mcp.h"
#undef mcp_usleep
#undef create_thread
#undef start_thread
#undef flush_dcache
#undef shutdown_ios
#undef mcp_enable_transitions
#undef mcp_transitions_enabled
#undef mcp_request_power_off
#undef mcp_request_restart
#undef mcp_held_suspend
#undef mcp_shared_data
#undef mcp_powerpc_crashed
#undef resource_reply
#undef kernel_command
#undef mcp_printf
#undef mcp_panic
#undef mcp_stop_heartbeat
#define mcp_usleep test_usleep
#define create_thread test_create_thread
#define start_thread test_start_thread
#define flush_dcache test_flush
#define shutdown_ios test_shutdown
#define mcp_enable_transitions test_enable_transitions
#define mcp_transitions_enabled transitions_enabled
#define mcp_request_power_off test_request_power_off
#define mcp_request_restart test_request_restart
#define mcp_held_suspend held_suspend
#define mcp_shared_data shared_data
#define mcp_powerpc_crashed powerpc_crashed
#define resource_reply test_resource_reply
#define kernel_command test_kernel_command
#define mcp_printf test_printf
#define mcp_panic test_panic
#define mcp_stop_heartbeat test_stop_heartbeat

void test_usleep (uint32_t microseconds);
int test_create_thread (int (*entry) (void *), void *argument, void *stack, uint32_t size, uint32_t priority,
			uint32_t flags);
int test_start_thread (int thread);
void test_flush (const volatile void *address, uint32_t length);
void test_shutdown (uint32_t reboot);
int test_enable_transitions (int enable);
int test_request_power_off (uint32_t standby_seconds, uint32_t flags);
int test_request_restart (void);
int test_resource_reply (void *request, int result);
static uint32_t transitions_enabled;
static void *held_suspend;
static const uint8_t shared_data[4];
static uint32_t powerpc_crashed = 1;
uint32_t test_kernel_command (uint32_t command, uint32_t a, uint32_t b, uint32_t c);
int test_printf (const char *format, ...);
void test_panic (const char *format, ...);
int test_stop_heartbeat (void);

#include "fault.c"
#include "screen.c"

static int font_loaded;

int truetype_open_shared (TrueType *font, const uint8_t *shared, uint32_t length)
{
	/* Between root's splash buffers, which the displays may still show */
	assert ((uintptr_t) font == 0x17500000 + 1280 * 720 * 4);
	assert (shared == shared_data && length == SHARED_DATA_SIZE);
	return font_loaded;
}

void truetype_cache (TrueType *font, void *memory, uint32_t length)
{
	assert (memory == font + 1);
	assert ((uint32_t) (uintptr_t) memory + length == 0x178c0000);
}

/* The kernel's own limit, compared at 0x0812cb34 */
#define KERNEL_THREADS 180
#define RESET_BITS 0xffffffff
#define SCREEN_THREAD 175

volatile uint32_t config_changed;
volatile int led_last_error;
volatile uint32_t led_state;

/* The fake kernel */
static uint32_t threads[KERNEL_THREADS][CONTEXT_SIZE / 4], mask, current, hw_reset, lt_reset;
static uint32_t code[HANDLERS][HOOK_WORDS], exit_code[PANIC_EXIT_WORDS];
/* The end of a kernel stack, big-endian words */
#define STACK_TOP 0x08161000
static uint32_t kernel_stack[MESSAGE_BELOW_TOP / 4];
static uint32_t kernel_calls, mask_writes, gpu[2 * D2_OFFSET / 4], tv_draws;

/* What the screen thread did, one letter each: A silences audio, S sleeps for SETTLE_US,
 * D draws a fault, C draws a crash, H halts the PowerPC, B stops MCP's heartbeat thread, P panics, O asks MCP for
 * a power off, 0 and 1 are IOS_Shutdown */
static char events[64];
static uint32_t slept, hidden_at, drawn_at, longest_sleep, messages, bsp_reads;
static uint8_t smc_events;
static FaultReport drawn;

/* The screen thread runs until it has slept for stop_at; at_time runs once it has slept for act_at */
static jmp_buf stopped;
static uint32_t stop_at, act_at;
static void (*at_time) (void);

#define CAPACITY 256
static char data[CAPACITY];
static SyslogRing ring = { 0, 0, CAPACITY, data };

static void append (const char *text)
{
	for (; *text; text++) {
		data[ring.write_offset] = *text;
		ring.write_offset = ring.write_offset + 1 == CAPACITY ? 0 : ring.write_offset + 1;
	}
}

static void event (char c)
{
	uint32_t n = strlen (events);
	assert (n + 1 < sizeof events);
	events[n] = c;
}

static uint32_t mcp_code[PANIC_CALLS];

static uint32_t *kernel_word (uint32_t address)
{
	assert (address % 4 == 0);
	for (uint32_t i = 0; i < PANIC_CALLS; i++)
		if (address == panic_calls[i].address)
			return &mcp_code[i];
	uint32_t offset = address - THREAD_TABLE;
	if (address >= THREAD_TABLE && offset < sizeof threads)
		return &threads[offset / CONTEXT_SIZE][offset % CONTEXT_SIZE / 4];
	for (uint32_t i = 0; i < HANDLERS; i++)
		if (address >= handlers[i].address && address < handlers[i].address + 4 * HOOK_WORDS)
			return &code[i][(address - handlers[i].address) / 4];
	for (uint32_t i = 0; i < PANIC_EXIT_WORDS; i++)
		if (address == panic_exit[i].address)
			return &exit_code[i];
	/* The message only: what is above it belongs to the kernel */
	if (address >= STACK_TOP - MESSAGE_BELOW_TOP && address < STACK_TOP - MESSAGE_BELOW_TOP + PANIC_MESSAGE)
		return &kernel_stack[(address - (STACK_TOP - MESSAGE_BELOW_TOP)) / 4];
	switch (address) {
	case PANIC_MASK: return &mask;
	case CURRENT_THREAD: return &current;
	case HW_RSTCTRL: return &hw_reset;
	case LT_RSTCTRL: return &lt_reset;
	}
	fprintf (stderr, "kernel access to %08x\n", address);
	assert (0);
	return 0;
}

static uint32_t *gpu_register (uint32_t offset)
{
	return &gpu[offset % sizeof gpu / 4];
}

uint32_t test_kernel_command (uint32_t command, uint32_t a, uint32_t b, uint32_t c)
{
	(void) c;
	kernel_calls++;
	if (command == KERNEL_GPU_READ || command == KERNEL_GPU_WRITE) {
		assert (!(hw_reset & RSTB_CPU));
		assert (display_register (a, command == KERNEL_GPU_WRITE, b));
		if (command == KERNEL_GPU_WRITE && (a & ~D2_OFFSET) == GRPH_ENABLE && !b)
			hidden_at = slept;
		return command == KERNEL_GPU_READ ? *gpu_register (a) : (*gpu_register (a) = b);
	}
	if (command == KERNEL_HOLD_RESET) {
		assert (a == HW_RSTCTRL || a == LT_RSTCTRL);
		b = *kernel_word (a) & ~b;
		command = KERNEL_WRITE32;
	} else {
		assert ((a == HW_RSTCTRL && command == KERNEL_READ32) || panic_word_allowed (a, command == KERNEL_WRITE32, b) || (a >= STACK_TOP - MESSAGE_BELOW_TOP && a < STACK_TOP && c >= THREAD_TABLE) || fault_word_allowed (a, command == KERNEL_WRITE32, b, 0));
	}
	uint32_t *word = kernel_word (a);
	if (command == KERNEL_READ32)
		return *word;
	assert (command == KERNEL_WRITE32 && (a < THREAD_TABLE));
	if (a == PANIC_MASK) {
		/* A fault before the handlers are the kernel's own must not find the bits clear */
		for (uint32_t i = 0; i < HANDLERS; i++)
			assert (!memcmp (code[i], handlers[i].code, sizeof code[i]));
		mask_writes++;
	}
	/* Neither way into IOS_Panic's end may reach an instruction that is being replaced */
	for (uint32_t i = 1; i < PANIC_EXIT_WORDS; i++)
		if (a == panic_exit[i].address)
			assert (exit_code[0] == panic_exit[0].original && (i == 1 || exit_code[1] == PANIC_DIRECTLY));
	if (a == HW_RSTCTRL && *word & ~b & RSTB_CPU) {
		/* Or MCP misses the heartbeat and writes its logs */
		assert (strchr (events, 'B') && !(b & RSTB_CPU));
		event ('H');
	}
	if (a == HW_RSTCTRL && *word & ~b & RSTB_AI_I2S3)
		event ('A');
	*word = b;
	return 0;
}

void test_usleep (uint32_t microseconds)
{
	if (microseconds == SETTLE_US)
		event ('S');
	if (microseconds > longest_sleep)
		longest_sleep = microseconds;
	slept += microseconds;
	if (at_time && slept >= act_at) {
		void (*act) (void) = at_time;
		at_time = 0;
		act ();
	}
	if (slept >= stop_at)
		longjmp (stopped, 1);
}

static int (*thread_entry) (void *);
static void *thread_argument;

int test_create_thread (int (*entry) (void *), void *argument, void *stack, uint32_t size, uint32_t priority,
			uint32_t flags)
{
	(void) stack, (void) size, (void) priority, (void) flags;
	thread_entry = entry;
	thread_argument = argument;
	return 7;
}

int test_start_thread (int thread)
{
	assert (thread == 7);
	return thread_entry (thread_argument);
}

void test_flush (const volatile void *address, uint32_t length)
{
	(void) address, (void) length;
}

/* The real one does not return */
void test_shutdown (uint32_t reboot)
{
	event (reboot ? '1' : '0');
	longjmp (stopped, 1);
}

int test_enable_transitions (int enable)
{
	assert (enable == 1);
	transitions_enabled = 1;
	return 0;
}

int test_request_power_off (uint32_t standby_seconds, uint32_t flags)
{
	assert (!standby_seconds && flags == 0x10000);
	event ('O');
	return 0;
}

int test_resource_reply (void *request, int result)
{
	(void) request, (void) result;
	assert (0);
	return 0;
}

int test_request_restart (void)
{
	assert (0);
	return 0;
}

int test_printf (const char *format, ...)
{
	(void) format;
	messages++;
	return 0;
}

void test_panic (const char *format, ...)
{
	(void) format;
	/* It has to reach the kernel's panic */
	assert (mask == PANIC_MASK_DEFAULT);
	for (uint32_t i = 0; i < PANIC_EXIT_WORDS; i++)
		assert (exit_code[i] == panic_exit[i].original);
	event ('P');
}

int test_stop_heartbeat (void)
{
	event ('B');
	return 0;
}

int bsp_read_system_events (uint8_t *flags)
{
	bsp_reads++;
	*flags = smc_events;
	return 0;
}

int led_run (void *argument)
{
	(void) argument;
	return 0;
}

int server_run (void *argument)
{
	(void) argument;
	return 0;
}

void parse_report (const char *text, uint32_t length, CrashReport *report)
{
	(void) text, (void) length, (void) report;
}

/* The program's buffer is tiled, so linear pixels in it look scrambled until the display reads it as linear: it
 * has to be off, for longer than the frame in which that takes effect */
static void check_hidden (const Canvas *canvas)
{
	assert (!*gpu_register (GRPH_ENABLE + (canvas->height == 480 ? D2_OFFSET : 0)));
	assert (slept - hidden_at >= 1000000 / 50);
}

void draw_crash_screen (const Canvas *canvas, const Font *font, TrueType *outlines, const CrashReport *report)
{
	(void) font, (void) report;
	check_hidden (canvas);
	/* Neither appears before the other */
	assert (!*gpu_register (GRPH_ENABLE) && !*gpu_register (GRPH_ENABLE + D2_OFFSET));
	assert (!outlines == !font_loaded);
	event ('C');
}

void draw_fault_screen (const Canvas *canvas, const Font *font, TrueType *outlines, const FaultReport *report)
{
	(void) font;
	assert (!outlines == !font_loaded);
	check_hidden (canvas);
	tv_draws += canvas->height == 720;
	drawn = *report;
	drawn_at = slept;
	event ('D');
}

uint32_t write_fault_text (const FaultReport *report, char *out)
{
	return sprintf (out, "fault in %u, stopped %u\n", report->thread, report->stopped);
}

static void hook_handler (uint32_t i)
{
	code[i][0] = HOOK_LOAD;
	code[i][1] = HOOK_JUMP;
	code[i][2] = 0x27f01960;
}

static void reset (int setting)
{
	for (uint32_t i = 0; i < HANDLERS; i++)
		hook_handler (i);
	for (uint32_t i = 0; i < PANIC_EXIT_WORDS; i++)
		exit_code[i] = panic_exit[i].original;
	memset (kernel_stack, 0, sizeof kernel_stack);
	config_changed = setting ? CONFIG_IOSU_FAULT_SCREEN : 0;
	watching = tried = 0;
	screen_thread = crash_number = shutdown_request = kernel_calls = mask_writes = 0;
	server_thread = led_thread = -1;
	mask = PANIC_MASK_DEFAULT;
	hw_reset = lt_reset = RESET_BITS;
	memset (threads, 0, sizeof threads);
	memset (gpu, 0, sizeof gpu);
	for (uint32_t head = 0; head < 2; head++) {
		uint32_t offset = head * D2_OFFSET;
		*gpu_register (GRPH_ENABLE + offset) = 1;
		*gpu_register (GRPH_PRIMARY_SURFACE_ADDRESS + offset) = head ? 0xf5000000 : 0xf4000000;
		*gpu_register (GRPH_PITCH + offset) = head ? 896 : 1280;
		*gpu_register (GRPH_X_END + offset) = head ? 854 : 1280;
		*gpu_register (GRPH_Y_END + offset) = head ? 480 : 720;
	}
	tv_draws = 0;
	for (uint32_t id = 0; id <= SCREEN_THREAD; id++) {
		threads[id][STATE / 4] = 4;
		threads[id][PID / 4] = id % 14;
		threads[id][ID / 4] = id;
	}
	threads[SCREEN_THREAD][PID / 4] = PID_MCP;
	current = THREAD_TABLE + SCREEN_THREAD * CONTEXT_SIZE;
	memset (events, 0, sizeof events);
	memset (&drawn, 0, sizeof drawn);
	slept = longest_sleep = messages = bsp_reads = smc_events = 0;
	at_time = 0;
}

/* A thread stopped by a fault, with a different value in every word of its context */
static void stop_thread (uint32_t id, uint32_t pid)
{
	for (uint32_t i = 0; i < CONTEXT_SIZE / 4; i++)
		threads[id][i] = 0xdead0000 | id << 8 | i * 4;
	threads[id][STATE / 4] = STOPPED_BY_FAULT;
	threads[id][PID / 4] = pid;
	threads[id][ID / 4] = id;
}

/* A thread stopped in IOS_Panic, as the patched kernel leaves it */
static void panic_thread (uint32_t id, uint32_t pid, const char *message)
{
	for (uint32_t i = 0; i < PANIC_EXIT_WORDS; i++)
		assert (exit_code[i] == panic_exit[i].patched);
	stop_thread (id, pid);
	threads[id][KERNEL_STACK_TOP / 4] = STACK_TOP;
	threads[id][0] = STACK_TOP - MESSAGE_BELOW_TOP;
	memset (kernel_stack, 0, sizeof kernel_stack);
	for (uint32_t i = 0; message[i]; i++)
		kernel_stack[i / 4] |= (uint32_t) (uint8_t) message[i] << (24 - 8 * (i % 4));
}

/* Runs the screen thread's loop for the given time, with act called after act_after */
static void run_for (uint32_t microseconds, uint32_t act_after, void (*act) (void))
{
	stop_at = slept + microseconds;
	act_at = slept + act_after;
	at_time = act;
	if (!setjmp (stopped))
		watch (&ring, ring.write_offset);
}

static void stop_fs (void)
{
	stop_thread (42, PID_FS);
}

static void stop_usb (void)
{
	stop_thread (17, 4);
}

static void press_power (void)
{
	smc_events = SMC_EVENT_POWER_BUTTON;
}

static void report_marker (void)
{
	append ("COS encountered unrecoverable error\n");
}

static void crash_powerpc (void)
{
	hw_reset &= ~RSTB_CPU;
	append ("COS encountered unrecoverable error\n");
}

static void setting_on (void)
{
	config_changed = CONFIG_IOSU_FAULT_SCREEN;
}

/* Long enough to find a fault and show it */
#define SHOWN_US (2 * SETTLE_US)

static void setting_off (void)
{
	reset (0);
	run_for (4 * POLL_US, POLL_US, stop_usb);
	assert (exit_code[0] == panic_exit[0].original);
	assert (!kernel_calls && mask == PANIC_MASK_DEFAULT && !messages && !events[0] && code[0][0] == HOOK_LOAD);
	assert (longest_sleep == POLL_US);

	/* Start watching as soon as the option is set. */
	run_for (SHOWN_US, 2 * POLL_US, setting_on);
	assert (!strcmp (events, "BHADD"));
}

static void no_fault (void)
{
	reset (1);
	run_for (8 * POLL_US, 0, 0);
	assert (mask == 0xffffc001 && mask_writes == 1 && messages == 1);
	assert (longest_sleep == FAULT_SCAN_US && !events[0] && !crash_number);
}

static void one_fault (void)
{
	reset (1);
	append ("the last line");
	run_for (SHOWN_US, POLL_US, stop_usb);
	/* The screens are drawn once each */
	assert (!strcmp (events, "BHADD"));
	assert (hw_reset == (RESET_BITS & ~RSTB_AI_I2S3 & ~RSTB_CPU));
	assert (lt_reset == (RESET_BITS & ~RSTB_AI_I2S5));
	assert (crash_number == 1 && drawn.stopped == 1 && !drawn.illegal && !drawn.agent_thread && !drawn.no_buttons);
	assert (drawn.process == 4 && drawn.thread == 17);
	assert (drawn.registers[FAULT_PC] == 0xdead1140);
	assert (drawn.registers[FAULT_LR] == 0xdead113c);
	/* The fault's sp, not the last system call's at 0xa4 */
	assert (drawn.registers[FAULT_SP] == 0xdead1138);
	assert (drawn.registers[FAULT_R0] == 0xdead1104 && drawn.registers[FAULT_R0 + 12] == 0xdead1134);
	static const char text[] = "the last linefault in 17, stopped 1\n";
	uint32_t length = sizeof text - 1;
	assert (block.text_length >= length && !memcmp (block.text + block.text_length - length, text, length));

	/* The screen is drawn at the next scan, not at the end of the poll */
	reset (1);
	run_for (SHOWN_US, POLL_US + FAULT_SCAN_US, stop_usb);
	assert (!strcmp (events, "BHADD") && drawn_at <= POLL_US + 2 * FAULT_SCAN_US);
}

static void flip_gamepad (void)
{
	*gpu_register (GRPH_PRIMARY_SURFACE_ADDRESS + D2_OFFSET) += 0x1000;
}

static void tile_tv (void)
{
	*gpu_register (GRPH_CONTROL) = 0;
}

static void queued_flips (void)
{
	/* A flip that was still queued on either head gets the screen again, once */
	void (*const changes[]) (void) = { flip_gamepad, tile_tv };
	for (uint32_t i = 0; i < 2; i++) {
		reset (1);
		stop_fs ();
		run_for (SHOWN_US, SETTLE_US, changes[i]);
		assert (!strcmp (events, "BHADDDD") && crash_number == 1);
	}
}

static uint32_t late_register, late_value;

static void set_register (void)
{
	*gpu_register (late_register) = late_value;
}

static void head_without_picture (void)
{
	/* A GamePad that is off or has no usable buffer is not drawn, switched to linear or tried again and
	 * again; the TV still is drawn, and the GamePad once it shows a buffer */
	const uint32_t broken[][2] = {
		{ GRPH_ENABLE, 0 },
		{ GRPH_PRIMARY_SURFACE_ADDRESS, 0 },
		{ GRPH_PRIMARY_SURFACE_ADDRESS, 0xf5000002 },
		{ GRPH_PITCH, 800 },
		{ GRPH_X_END, 0 },
		{ GRPH_Y_END, 0 },
		{ GRPH_Y_END, 0xffff },
	};
	for (uint32_t i = 0; i < sizeof broken / sizeof *broken; i++) {
		reset (1);
		*gpu_register (broken[i][0] + D2_OFFSET) = broken[i][1];
		stop_fs ();
		run_for (SHOWN_US, 0, 0);
		assert (!strcmp (events, "BHAD") && tv_draws == 1);
		assert (*gpu_register (GRPH_ENABLE + D2_OFFSET) == !!i);
		assert (!*gpu_register (GRPH_CONTROL + D2_OFFSET) && *gpu_register (GRPH_CONTROL) == GRPH_CONTROL_LINEAR);

		reset (1);
		late_register = broken[i][0] + D2_OFFSET;
		late_value = *gpu_register (late_register);
		*gpu_register (late_register) = broken[i][1];
		stop_fs ();
		run_for (SHOWN_US, SETTLE_US, set_register);
		assert (!strcmp (events, "BHADDD") && tv_draws == 2);
	}
}

static void several_faults (void)
{
	/* Threads that were stopped together are one report; a later one only changes the count */
	reset (1);
	stop_thread (9, 7);
	stop_thread (30, 8);
	run_for (SHOWN_US, SETTLE_US + 2 * POLL_US, stop_usb);
	assert (!strcmp (events, "BHADDDD"));
	assert (drawn.thread == 9 && drawn.stopped == 3 && crash_number == 1);
	/* The PC's copy has the new count too */
	static const char text[] = "fault in 9, stopped 3\n";
	uint32_t length = sizeof text - 1;
	assert (block.text_length >= length && !memcmp (block.text + block.text_length - length, text, length));
}

static void fault_in_fs (void)
{
	/* A press has no logs to wait for */
	reset (1);
	stop_fs ();
	run_for (2 * STORE_WAIT_US, 2 * SETTLE_US, press_power);
	assert (!strcmp (events, "BHADD0") && drawn.process == PID_FS);
	assert (slept <= 2 * SETTLE_US + 2 * POLL_US);
}

static void fault_in_bsp (void)
{
	/* IOS-BSP would never answer a read of the buttons */
	reset (1);
	stop_thread (12, PID_BSP);
	run_for (STORE_WAIT_US, 0, 0);
	assert (!strcmp (events, "BHADD") && !bsp_reads && drawn.no_buttons);
}

static void table_end (void)
{
	reset (1);
	stop_thread (KERNEL_THREADS - 1, 12);
	run_for (SHOWN_US, 0, 0);
	assert (!strcmp (events, "BHADD") && drawn.thread == KERNEL_THREADS - 1);
}

static void unexpected_kernel (void)
{
	/* The mask and everything else are left alone, once and for all */
	reset (1);
	mask = 0xfffffffd;
	stop_fs ();
	run_for (4 * POLL_US, 0, 0);
	assert (mask == 0xfffffffd && !mask_writes && messages == 1 && !events[0] && longest_sleep == POLL_US);
	mask = PANIC_MASK_DEFAULT;
	run_for (4 * POLL_US, 0, 0);
	assert (!mask_writes && messages == 1 && !events[0]);

	reset (1);
	current += 4;
	run_for (POLL_US, 0, 0);
	assert (!mask_writes && messages == 1);
	reset (1);
	threads[SCREEN_THREAD][ID / 4]++;
	run_for (POLL_US, 0, 0);
	assert (!mask_writes && messages == 1);
}

static void stroopwafel (void)
{
	/* Hooked handlers become the kernel's own (checked as the mask is written), also when only some were */
	reset (1);
	memcpy (code[1], handlers[1].code, sizeof code[1]);
	run_for (SHOWN_US, POLL_US, stop_usb);
	assert (mask_writes == 1 && !strcmp (events, "BHADD"));

	/* Any other code in any word of any handler, and nothing is touched */
	for (uint32_t i = 0; i < HANDLERS * HOOK_WORDS; i++) {
		reset (1);
		memcpy (code[i / HOOK_WORDS], handlers[i / HOOK_WORDS].code, sizeof code[0]);
		code[i / HOOK_WORDS][i % HOOK_WORDS] ^= 1;
		uint32_t before[HANDLERS][HOOK_WORDS];
		memcpy (before, code, sizeof code);
		run_for (4 * POLL_US, 0, 0);
		assert (!memcmp (before, code, sizeof code) && !mask_writes && messages == 1);
	}
}

static void illegal_instruction (void)
{
	/* r8 to r10 of the thread are only in the second copy, whose status register tells ARM from Thumb */
	for (uint32_t thumb = 0; thumb < 2; thumb++) {
		reset (1);
		stop_thread (20, 7);
		threads[20][(R0 + 4 * 8) / 4] = SYSTEM_CALL;
		threads[20][(R0 + 4 * 9) / 4] = 0xe7f000f1;
		threads[20][(R0 + 4 * 10) / 4] = 0xe7f012f1;
		threads[20][CALL / 4] = thumb ? THUMB_STATE : 0;
		run_for (SHOWN_US, 0, 0);
		assert (drawn.illegal && drawn.registers[FAULT_R0 + 8] == 0xdead1490);
		assert (drawn.registers[FAULT_PC] == 0xdead14ac && drawn.registers[FAULT_SP] == 0xdead14a4);
		assert (drawn.instruction == 0xdead14ac - (thumb ? 2 : 4));
	}
}

static void swi_instruction (void)
{
	/* Its vector (0x0812dd20) saves r0 to pc and the state, and leaves the status register and the copy of
	 * the last system call's registers as they were */
	reset (1);
	stop_thread (20, 7);
	threads[20][0] = 0x1f;
	threads[20][PC / 4] = 0x05020104;
	run_for (SHOWN_US, 0, 0);
	assert (!strcmp (events, "BHADD") && !drawn.illegal && !drawn.panicked);
	assert (drawn.process == 7 && drawn.registers[FAULT_PC] == 0x05020104);
	assert (drawn.registers[FAULT_SP] == 0xdead1438 && drawn.registers[FAULT_LR] == 0xdead143c);
	assert (drawn.registers[FAULT_R0] == 0xdead1404 && drawn.registers[FAULT_R0 + 12] == 0xdead1434);
}

static void fault_in_kernel (void)
{
	/* The kernel's code is from 0x08120000 up to 0x08135000 */
	static const uint32_t pcs[][2] = {
		{ 0x0811fffc, 0 },
		{ 0x08120000, 1 },
		{ 0x08134ffc, 1 },
		{ 0x08135000, 0 },
		{ 0x05020104, 0 },
	};
	for (uint32_t i = 0; i < sizeof pcs / sizeof *pcs; i++) {
		reset (1);
		stop_thread (20, 7);
		threads[20][PC / 4] = pcs[i][0];
		run_for (SHOWN_US, 0, 0);
		assert (drawn.process == 7 && drawn.in_kernel == (int) pcs[i][1]);
	}
}

static const char *panic_text;

static void panic_fs (void)
{
	panic_thread (42, PID_FS, panic_text);
	/* Left over from an illegal instruction the thread cannot have had */
	threads[42][(R0 + 4 * 8) / 4] = SYSTEM_CALL;
	threads[42][(R0 + 4 * 9) / 4] = threads[42][(R0 + 4 * 10) / 4] = 0xe7f000f1;
}

static void panics (void)
{
	char longest[PANIC_MESSAGE];
	memset (longest, 'x', sizeof longest);
	longest[PANIC_MESSAGE - 1] = 0;
	const char *const messages_shown[][2] = {
		{ "out of memory", "out of memory" },
		{ "two\nlines \x80\n\n", "two lines" },
		{ "", "" },
		{ longest, longest },
	};
	for (uint32_t i = 0; i < 4; i++) {
		reset (1);
		panic_text = messages_shown[i][0];
		run_for (SHOWN_US, POLL_US, panic_fs);
		assert (!strcmp (events, "BHADD") && drawn.panicked && !drawn.illegal);
		assert (drawn.process == PID_FS && drawn.thread == 42 && !strcmp (drawn.message, messages_shown[i][1]));
		/* The registers of the system call */
		assert (drawn.registers[FAULT_PC] == 0xdead2aac && drawn.registers[FAULT_LR] == 0xdead2aa8);
		assert (drawn.registers[FAULT_SP] == 0xdead2aa4 && drawn.registers[FAULT_R0] == 0xdead2a70);
	}

	/* A jump to just before the message's place leaves its address as pc, and is no panic */
	reset (1);
	stop_thread (42, PID_FS);
	threads[42][KERNEL_STACK_TOP / 4] = STACK_TOP;
	threads[42][PC / 4] = STACK_TOP - MESSAGE_BELOW_TOP;
	run_for (SHOWN_US, 0, 0);
	assert (!drawn.panicked && drawn.registers[FAULT_PC] == STACK_TOP - MESSAGE_BELOW_TOP);

	/* Any other code there, and nothing is touched */
	for (uint32_t i = 0; i < PANIC_EXIT_WORDS; i++) {
		reset (1);
		exit_code[i] ^= 1;
		uint32_t before[PANIC_EXIT_WORDS];
		memcpy (before, exit_code, sizeof before);
		run_for (4 * POLL_US, 0, 0);
		assert (!memcmp (before, exit_code, sizeof before) && !mask_writes && messages == 1);
		assert (code[0][0] == HOOK_LOAD);
	}
}

static void own_threads (void)
{
	reset (1);
	server_thread = 3;
	stop_thread (3, PID_MCP);
	run_for (SHOWN_US, 0, 0);
	assert (!strcmp (events, "BHADD") && strstr (drawn.agent_thread, "server"));

	/* The LED thread's check: nothing with the setting off or the screen thread running */
	reset (0);
	threads[SCREEN_THREAD][STATE / 4] = STOPPED_BY_FAULT;
	fault_check_screen_thread ();
	assert (!events[0] && !kernel_calls);
	reset (1);
	run_for (POLL_US, 0, 0);
	fault_check_screen_thread ();
	assert (!events[0]);
	threads[SCREEN_THREAD][STATE / 4] = STOPPED_BY_FAULT;
	fault_check_screen_thread ();
	assert (!strcmp (events, "P"));
}

static void switch_title (void)
{
	append ("KiPrepareTitleAsync\n");
	act_at = slept + POLL_US;
	at_time = stop_usb;
}

static void print_count (void)
{
	append ("MCP: life time number of fatal errors - 7\n");
}

static void crash_and_count (void)
{
	crash_powerpc ();
	act_at = slept + 5 * SETTLE_US;
	at_time = print_count;
}

static void crash_handler (void)
{
	reset (0);
	for (uint32_t i = 0; i < PANIC_CALLS; i++)
		mcp_code[i] = panic_calls[i].original;
	config_changed = CONFIG_CRASH_HANDLER;
	install_crash_handler ();
	assert (!kernel_calls);

	/* Leave PowerPC crashes to MCP, even with the crash screen and LED settings on. */
	uint32_t revision = text_revision;
	run_for (4 * SETTLE_US, 0, crash_powerpc);
	assert (!kernel_calls && !events[0] && !crash_number && !bsp_reads && text_revision == revision);

	config_changed = 0;
	mcp_code[PANIC_CALLS - 1] = 0;
	install_crash_handler ();
	assert (mcp_code[0] == panic_calls[0].original && !mcp_code[PANIC_CALLS - 1]);
	mcp_code[PANIC_CALLS - 1] = panic_calls[PANIC_CALLS - 1].original;
	install_crash_handler ();
	for (uint32_t i = 0; i < PANIC_CALLS; i++)
		assert (mcp_code[i] == panic_calls[i].patched);
}

static void during_other_work (void)
{
	/* Neither a title switch nor a crash marker while the CPU is live may touch the GPU. */
	reset (0);
	run_for (POLL_US * 2, POLL_US, switch_title);
	assert (!kernel_calls && !events[0]);
	reset (0);
	run_for (4 * SETTLE_US, 0, report_marker);
	assert (!strchr (events, 'C') && !tv_draws);

	/* Fault detection continues across a switch. */
	reset (1);
	run_for (3 * SETTLE_US, POLL_US, switch_title);
	assert (!strcmp (events, "BHADD"));

	/* A PowerPC crash stays on screen: its fault screen would hide what came first */
	reset (1);
	run_for (4 * SETTLE_US, 0, crash_powerpc);
	assert (!strcmp (events, "ASCC"));
	for (uint32_t head = 0; head < 2; head++)
		assert (*gpu_register (GRPH_ENABLE + head * D2_OFFSET) == 1
			&& *gpu_register (GRPH_CONTROL + head * D2_OFFSET) == GRPH_CONTROL_LINEAR);
	run_for (4 * SETTLE_US, 0, stop_fs);
	assert (!strcmp (events, "ASCC") && crash_number == 1);
	/* But MCP would wait for the stopped process, so a press does not ask it */
	run_for (2 * STORE_WAIT_US, 0, press_power);
	assert (!strcmp (events, "ASCC0"));
	reset (1);
	run_for (4 * SETTLE_US, 0, crash_powerpc);
	run_for (4 * STORE_WAIT_US, 0, press_power);
	assert (!strcmp (events, "ASCCO0"));

	/* MCP prints its count of fatal errors seconds later: the PC's text gets it, and the screen stays as it is */
	reset (1);
	uint32_t revision = text_revision;
	font_loaded = 1;
	run_for (8 * SETTLE_US, 0, crash_and_count);
	assert (!strcmp (events, "ASCC") && text_revision == revision + 4);
	assert (!memcmp (block.text + block.text_length - 17, "fatal errors - 7\n", 17));
}

int main (void)
{
	crash_handler ();
	setting_off ();
	no_fault ();
	one_fault ();
	queued_flips ();
	head_without_picture ();
	several_faults ();
	fault_in_fs ();
	fault_in_bsp ();
	table_end ();
	unexpected_kernel ();
	stroopwafel ();
	illegal_instruction ();
	swi_instruction ();
	fault_in_kernel ();
	panics ();
	own_threads ();
	during_other_work ();
	puts ("IOSU faults: setting off, no, one and several faults, queued flips, displays that are off, IOS-FS, IOS-BSP, the table's end, an unexpected "
	      "kernel, Stroopwafel's hooks, illegal instructions, panics, own threads and other work passed");
	return 0;
}
