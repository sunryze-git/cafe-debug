/* Host checks of the screen thread's POWER and EJECT handling after a crash: MCP's logged press, the SMC
 * flag, the wait for MCP to store the crash's logs, nothing before a crash, and a line split by the ring's wrap.
 * Also the display trace: armed only, change records, its cap, and its stop at a crash; and the transition
 * screen: drawn only over root's splash, redrawn on new text, ended by the title or a crash. */
#include <assert.h>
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
#define mcp_usleep screen_test_usleep
#define create_thread screen_test_create_thread
#define start_thread screen_test_start_thread
#define flush_dcache screen_test_flush
#define shutdown_ios screen_test_shutdown
#define mcp_enable_transitions test_enable_transitions
#define mcp_transitions_enabled transitions_enabled
#define mcp_request_power_off test_request_power_off
#define mcp_request_restart test_request_restart
#define mcp_held_suspend held_suspend
#define mcp_shared_data shared_data
#define mcp_powerpc_crashed powerpc_crashed
#define resource_reply test_resource_reply
#define kernel_command screen_test_kernel_command

void screen_test_usleep (uint32_t microseconds);
int screen_test_create_thread (int (*entry) (void *), void *argument, void *stack, uint32_t size,
			       uint32_t priority, uint32_t flags);
int screen_test_start_thread (int thread);
void screen_test_flush (const volatile void *address, uint32_t length);
void screen_test_shutdown (uint32_t reboot);
int test_enable_transitions (int enable);
int test_request_power_off (uint32_t standby_seconds, uint32_t flags);
int test_request_restart (void);
int test_resource_reply (void *request, int result);
static uint32_t transitions_enabled;
static void *held_suspend;
static const uint8_t shared_data[4];
static uint32_t powerpc_crashed = 1;
uint32_t screen_test_kernel_command (uint32_t command, uint32_t a, uint32_t b, uint32_t c);

#include "screen.c"

int truetype_open_shared (TrueType *font, const uint8_t *shared, uint32_t length)
{
	(void) font, (void) shared, (void) length;
	return 0;
}

void truetype_cache (TrueType *font, void *memory, uint32_t length)
{
	(void) font, (void) memory, (void) length;
}

volatile uint32_t config_changed;
static uint32_t crash_draws;

static uint32_t shutdowns, shutdown_type, bsp_reads;
/* MCP's power transitions: how many times mcp_enable_transitions must be called, what was asked for (O off, R
 * restart), what a request returns, and the time slept in all, at the last request and at the last shutdown */
static uint32_t transition_holds, enable_calls, slept, requested_at, shutdown_at;
static char requests[8];
static int request_result;
/* The thread that asks MCP: created or not, and stuck in MCP or not */
static int thread_error, thread_stuck, start_error;
/* Sleeps until the thread gets to run, or 0 for at once */
static uint32_t thread_delay;
/* The suspend request MCP holds back once it was asked, and how often it was answered */
static void *hold_suspend;
static uint32_t replies;
static int (*thread_entry) (void *);
static void *thread_argument;
/* A fake GPU: the register selected through LT_GPUINDADDR reads as gpu_base + its offset, and the TV's
 * surface address becomes surface_after once the trace has slept change_after_sleeps times */
static uint32_t gpu_selected, gpu_base, sleeps, change_after_sleeps, surface_after;
/* When set, the TV's surface address reads as the number of sleeps so far: a change on every step */
static int surface_follows_sleeps;
/* Heads (bit 0 TV, bit 1 GamePad) that show root's splash until splash_until_sleeps, and a surface to
 * report instead of the splash's when nonzero */
static uint32_t splash_heads, splash_until_sleeps, splash_surface;
static uint32_t log_draws, log_heights[8];
/* Text appended to the ring at the given sleep, to end a trace early */
static const char *append_text;
static uint32_t append_at_sleep;
static void append (const char *text);
static uint8_t flag;
static int bsp_status;

void screen_test_usleep (uint32_t microseconds)
{
	slept += microseconds;
	sleeps++;
	if (thread_delay && !--thread_delay)
		thread_entry (thread_argument);
	if (append_text && sleeps == append_at_sleep)
		append (append_text);
}

int screen_test_create_thread (int (*entry) (void *), void *argument, void *stack, uint32_t size,
			       uint32_t priority, uint32_t flags)
{
	(void) stack, (void) size, (void) priority, (void) flags;
	thread_entry = entry;
	thread_argument = argument;
	return thread_error ? thread_error : 7;
}

int screen_test_start_thread (int thread)
{
	assert (thread == 7);
	if (start_error)
		return start_error;
	if (!thread_stuck && !thread_delay)
		thread_entry (thread_argument);
	return 0;
}

void screen_test_flush (const volatile void *address, uint32_t length)
{
	(void) address, (void) length;
}

uint32_t screen_test_kernel_command (uint32_t command, uint32_t a, uint32_t b, uint32_t c)
{
	(void) c;
	if (command == KERNEL_WRITE32 && a == LT_GPUINDADDR)
		gpu_selected = b & ~GPU_REGISTER_SPACE;
	if (command != KERNEL_READ32 || a != LT_GPUINDDATA)
		return 0;
	uint32_t head = gpu_selected >= 0x6100 + D2_OFFSET ? 1 : 0;
	uint32_t base = gpu_selected - head * D2_OFFSET;
	if ((splash_heads & (1 << head)) && sleeps < splash_until_sleeps) {
		switch (base) {
		case GRPH_ENABLE: return 1;
		case GRPH_CONTROL: return GRPH_CONTROL_LINEAR;
		case GRPH_PRIMARY_SURFACE_ADDRESS: return splash_surface ? splash_surface : head ? 0x178c0000
												 : SPLASH_START;
		case GRPH_PITCH: return head ? 896 : 1280;
		case GRPH_X_END: return head ? 854 : 1280;
		case GRPH_Y_END: return head ? 480 : 720;
		}
	}
	if (gpu_selected == GRPH_PRIMARY_SURFACE_ADDRESS && surface_follows_sleeps)
		return sleeps;
	if (gpu_selected == GRPH_PRIMARY_SURFACE_ADDRESS && change_after_sleeps && sleeps >= change_after_sleeps)
		return surface_after;
	return gpu_base + gpu_selected;
}

void screen_test_shutdown (uint32_t reboot)
{
	shutdowns++;
	shutdown_type = reboot;
	shutdown_at = slept;
}

int test_enable_transitions (int enable)
{
	assert (enable == 1);
	enable_calls++;
	if (transition_holds)
		transition_holds--;
	transitions_enabled = !transition_holds;
	return 0;
}

static int request (char what)
{
	uint32_t n = strlen (requests);
	assert (n + 1 < sizeof requests);
	requests[n] = what;
	requested_at = slept;
	held_suspend = hold_suspend;
	return request_result;
}

int test_request_power_off (uint32_t standby_seconds, uint32_t flags)
{
	assert (!standby_seconds && flags == 0x10000);
	return transitions_enabled ? request ('O') : -0x1f;
}

int test_resource_reply (void *request, int result)
{
	assert (request == hold_suspend && !result);
	replies++;
	return 0;
}

int test_request_restart (void)
{
	return request ('R');
}

int bsp_read_system_events (uint8_t *flags)
{
	bsp_reads++;
	if (!bsp_status)
		*flags = flag;
	return bsp_status;
}

volatile int led_last_error;
volatile uint32_t led_state;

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
	(void) text;
	(void) length;
	(void) report;
}

void draw_log_screen (const Canvas *canvas, const Fonts *fonts, const char *text, uint32_t length)
{
	(void) fonts, (void) text, (void) length;
	if (log_draws < 8)
		log_heights[log_draws] = canvas->height;
	log_draws++;
}

/* iosu_fault_screen is off here; fault-test.c covers it */
int fault_watch (void)
{
	return 0;
}

FaultScan fault_scan (void)
{
	return (FaultScan) { 0, 0, 0 };
}

void fault_read (uint32_t context, FaultReport *report)
{
	(void) context, (void) report;
	assert (0);
}

void draw_fault_screen (const Canvas *canvas, const Fonts *fonts, TrueType *outlines, const FaultReport *report)
{
	(void) canvas, (void) fonts, (void) outlines, (void) report;
	assert (0);
}

uint32_t write_fault_text (const FaultReport *report, char *out)
{
	(void) report, (void) out;
	assert (0);
	return 0;
}

void draw_crash_screen (const Canvas *canvas, const Fonts *fonts, TrueType *outlines, const CrashReport *report)
{
	(void) outlines;
	(void) outlines;
	(void) canvas;
	(void) fonts;
	(void) report;
	crash_draws++;
}

#define CAPACITY 96
static char data[CAPACITY];
static SyslogRing ring = { 0, 0, CAPACITY, data };

static void append (const char *text)
{
	for (; *text; text++) {
		data[ring.write_offset] = *text;
		ring.write_offset = ring.write_offset + 1 == CAPACITY ? 0 : ring.write_offset + 1;
	}
}

static void reset (void)
{
	shutdowns = bsp_reads = 0;
	shutdown_type = 0xff;
	flag = 0;
	bsp_status = 0;
	transitions_enabled = 1;
	transition_holds = enable_calls = request_result = thread_error = thread_stuck = start_error = replies = 0;
	powerpc_crashed = 1;
	hold_suspend = held_suspend = 0;
	memset (requests, 0, sizeof requests);
}

/* A crash shown up to the ring's current end */
static void crash (void)
{
	reset ();
	crash_number = 1;
	watch_buttons (ring.write_offset);
}

static void polls (uint32_t count)
{
	while (count--)
		poll (&ring);
}

/* A press of the button behind the flag, once MCP has stored its logs */
static void press_stored (uint8_t button)
{
	append ("MCP: Finished storing current logs\n");
	flag = button;
	poll (&ring);
}

static void clean_shutdowns (void)
{
	/* MCP is asked first, and IOS_Shutdown ends it only when that has not worked for a while */
	crash ();
	press_stored (SMC_EVENT_POWER_BUTTON);
	assert (!strcmp (requests, "O") && !enable_calls);
	assert (shutdowns == 1 && shutdown_type == 0 && shutdown_at - requested_at == 15000000);
	crash ();
	press_stored (SMC_EVENT_EJECT_BUTTON);
	assert (!strcmp (requests, "R"));
	assert (shutdowns == 1 && shutdown_type == 1 && shutdown_at - requested_at == 15000000);

	/* One read to discard old events and one that finds the press, and none after MCP was asked */
	assert (bsp_reads == 2);

	/* MCP waits for the crashed PowerPC's answer to its first suspend request, which it gets once */
	for (uint32_t reboot = 0; reboot < 2; reboot++) {
		crash ();
		hold_suspend = &ring;
		press_stored (reboot ? SMC_EVENT_EJECT_BUTTON : SMC_EVENT_POWER_BUTTON);
		assert (replies == 1 && !held_suspend && shutdowns == 1);
	}
	crash ();
	press_stored (SMC_EVENT_POWER_BUTTON);
	assert (!replies);

	/* A suspend that was held before MCP took the request is not answered until then, nor when MCP refuses or never
	 * returns, nor while MCP does not know of a crash */
	crash ();
	hold_suspend = held_suspend = &ring;
	thread_stuck = 1;
	press_stored (SMC_EVENT_POWER_BUTTON);
	assert (!replies && held_suspend && shutdowns == 1);
	crash ();
	append ("MCP: Finished storing current logs\n");
	hold_suspend = held_suspend = &ring;
	thread_delay = 4;
	uint32_t pressed_at = slept;
	flag = SMC_EVENT_POWER_BUTTON;
	poll (&ring);
	assert (replies == 1 && requested_at == pressed_at + 4 * POLL_US && shutdowns == 1);
	crash ();
	hold_suspend = held_suspend = &ring;
	request_result = -0x16;
	press_stored (SMC_EVENT_EJECT_BUTTON);
	assert (!replies && shutdowns == 1);
	crash ();
	hold_suspend = &ring;
	powerpc_crashed = 0;
	press_stored (SMC_EVENT_POWER_BUTTON);
	assert (!replies && held_suspend && shutdowns == 1);

	/* Transitions that the crashed Cafe OS had disabled more than once are enabled */
	crash ();
	transitions_enabled = 0;
	transition_holds = 3;
	press_stored (SMC_EVENT_POWER_BUTTON);
	assert (!strcmp (requests, "O") && enable_calls == 3 && shutdowns == 1);

	/* When they stay disabled, or MCP takes no request, there is nothing to wait for */
	crash ();
	transitions_enabled = 0;
	transition_holds = 1000;
	uint32_t before = slept;
	press_stored (SMC_EVENT_POWER_BUTTON);
	assert (!requests[0] && shutdowns == 1 && shutdown_at - before == POLL_US);
	for (uint32_t reboot = 0; reboot < 2; reboot++) {
		crash ();
		request_result = -0x16;
		press_stored (reboot ? SMC_EVENT_EJECT_BUTTON : SMC_EVENT_POWER_BUTTON);
		assert (requests[0] && shutdowns == 1 && shutdown_type == reboot && shutdown_at == requested_at);
	}

	/* A request that MCP never returns from does not hold up the end, and one that no thread can make is skipped */
	for (uint32_t reboot = 0; reboot < 2; reboot++) {
		crash ();
		thread_stuck = 1;
		before = slept;
		press_stored (reboot ? SMC_EVENT_EJECT_BUTTON : SMC_EVENT_POWER_BUTTON);
		assert (!requests[0] && shutdowns == 1 && shutdown_type == reboot);
		assert (shutdown_at - before == POLL_US + 15000000);
	}
	crash ();
	thread_error = -5;
	before = slept;
	press_stored (SMC_EVENT_POWER_BUTTON);
	assert (!requests[0] && shutdowns == 1 && shutdown_at - before == POLL_US);
	crash ();
	start_error = -5;
	before = slept;
	press_stored (SMC_EVENT_POWER_BUTTON);
	assert (!requests[0] && shutdowns == 1 && shutdown_at - before == POLL_US);
}

int main (void)
{
	/* Before a crash nothing is read and nothing counts, even a logged press */
	reset ();
	append ("MCP: Power button pressed\n");
	poll (&ring);
	assert (!shutdowns && !bsp_reads);

	/* The crash discards the flag's earlier events and lines before it */
	flag = SMC_EVENT_POWER_BUTTON;
	crash ();
	assert (bsp_reads == 1);
	flag = 0;
	append ("MCP: Finished storing current logs as '/vol/system/logs/95.dsc'\n");
	poll (&ring);
	assert (!shutdowns);

	/* Once MCP has stored its logs, a logged press turns the console off */
	append ("00;03;56;705: MCP: Power button pressed\n");
	poll (&ring);
	assert (shutdowns == 1 && shutdown_type == 0);

	/* A press before the logs are stored waits for them */
	crash ();
	flag = 0x9f;
	poll (&ring);
	assert (!shutdowns);
	flag = SMC_EVENT_POWER_BUTTON;
	poll (&ring);
	flag = 0;
	append ("MCP: storing current logs as '/vol/system/logs/95.log'\n");
	polls (4);
	assert (!shutdowns);
	append ("MCP: Finished storing current logs as '/vol/system/logs/95.dsc'\n");
	poll (&ring);
	assert (shutdowns == 1 && shutdown_type == 0);

	/* Logs that are never stored hold a press until the wait ends */
	crash ();
	append ("MCP: Power button pressed\n");
	polls (STORE_WAIT_US / POLL_US - 1);
	assert (!shutdowns);
	poll (&ring);
	assert (shutdowns == 1);

	/* A failed read is not a press, and without a press nothing happens after the wait */
	crash ();
	flag = 0xff;
	bsp_status = -5;
	polls (STORE_WAIT_US / POLL_US + 4);
	assert (!shutdowns);

	/* A press split by the ring's end and seen across two polls */
	crash ();
	append ("MCP: Finished storing current logs\n");
	poll (&ring);
	while (ring.write_offset != CAPACITY - 10)
		append (" ");
	poll (&ring);
	append ("MCP: Power");
	assert (ring.write_offset == 0);
	poll (&ring);
	assert (!shutdowns);
	append (" button pressed\n");
	poll (&ring);
	assert (shutdowns == 1);

	/* EJECT restarts, from MCP's line or the flag, once the logs are stored */
	crash ();
	append ("MCP: Eject button pressed\n");
	poll (&ring);
	assert (!shutdowns);
	append ("MCP: Finished storing current logs\n");
	poll (&ring);
	assert (shutdowns == 1 && shutdown_type == 1);
	crash ();
	append ("MCP: Finished storing current logs\n");
	flag = SMC_EVENT_EJECT_BUTTON;
	poll (&ring);
	assert (shutdowns == 1 && shutdown_type == 1);

	/* The first press decides */
	crash ();
	append ("MCP: Power button pressed\n");
	poll (&ring);
	flag = SMC_EVENT_EJECT_BUTTON;
	append ("MCP: Finished storing current logs\n");
	poll (&ring);
	assert (shutdowns == 1 && shutdown_type == 0);
	crash ();
	flag = SMC_EVENT_EJECT_BUTTON;
	poll (&ring);
	flag = SMC_EVENT_POWER_BUTTON;
	append ("MCP: Finished storing current logs\n");
	poll (&ring);
	assert (shutdown_type == 1);

	clean_shutdowns ();

	/* The copied text goes back past the ring's start once it has wrapped, and never into what was not written */
	char copied[CAPACITY];
	memset (data, 0, sizeof data);
	ring.write_offset = 0;
	append ("first\n");
	assert (copy_text (&ring, ring.write_offset, copied, 32) == 6 && !memcmp (copied, "first\n", 6));
	while (ring.write_offset != CAPACITY - 4)
		append (".");
	append ("older\n");
	assert (ring.write_offset == 2);
	assert (copy_text (&ring, ring.write_offset, copied, 8) == 8 && !memcmp (copied, "..older\n", 8));
	assert (copy_text (&ring, ring.write_offset, copied, CAPACITY) == CAPACITY && copied[0] == 'r');
	assert (!memcmp (copied + CAPACITY - 8, "..older\n", 8));

	/* A switch is seen in the new text only */
	crash_number = 0;
	uint32_t from = ring.write_offset;
	append ("DIAG:Issued KiPrepareTitleAsync(0x0005)\n");
	assert (switch_started (&ring, from, ring.write_offset));
	assert (!switch_started (&ring, ring.write_offset, ring.write_offset));

	/* Steady registers give one record; a change of the TV's surface gives a second, with the line before it */
	append ("PPC FAST CYCLE\n");
	sleeps = 0;
	change_after_sleeps = 3;
	surface_after = 0xf4000000;
	uint32_t revision = trace_revision;
	trace_display (&ring, ring.write_offset);
	assert (trace_revision == revision + 2);
	assert (sleeps == TRACE_STEPS);
	assert (display_trace.count == 2);
	assert (display_trace.records[0].step == 0 && display_trace.records[1].step == 3);
	assert (display_trace.records[0].heads[0][1] == GRPH_CONTROL);
	assert (display_trace.records[0].heads[1][1] == GRPH_CONTROL + D2_OFFSET);
	assert (display_trace.records[0].heads[0][5] == (GRPH_X_END << 16 | GRPH_Y_END));
	assert (display_trace.records[1].heads[0][3] == surface_after);
	assert (!strcmp (display_trace.records[1].line, "PPC FAST CYCLE"));

	/* A register that changes on every step fills the records and stops there */
	sleeps = 0;
	change_after_sleeps = 0;
	surface_follows_sleeps = 1;
	trace_display (&ring, ring.write_offset);
	assert (display_trace.count == TRACE_RECORDS);
	assert (display_trace.records[TRACE_RECORDS - 1].step == TRACE_RECORDS - 1);
	surface_follows_sleeps = 0;

	/* A crash ends the trace early and the position stays before its marker */
	sleeps = 0;
	append_text = "COS encountered unrecoverable error\n";
	append_at_sleep = 10;
	uint32_t before = ring.write_offset;
	uint32_t seen = trace_display (&ring, before);
	assert (sleeps == append_at_sleep);
	assert (text_written (&ring, seen, ring.write_offset, crash_marker, sizeof crash_marker - 1));
	append_text = 0;

	puts ("POWER and EJECT after a crash: stored-log wait, logged and flagged presses, first press, pre-crash "
	      "events and ring wrap checks passed");
	/* Nothing is drawn while neither head shows root's splash, for the whole wait */
	sleeps = log_draws = 0;
	show_transition (&ring, ring.write_offset);
	assert (log_draws == 0 && sleeps == TRANSITION_STEPS);

	/* Both heads over the splash: one draw of each, then the title's buffers end it */
	sleeps = log_draws = 0;
	splash_heads = 3;
	splash_until_sleeps = 40;
	show_transition (&ring, ring.write_offset);
	assert (log_draws == 2 && log_heights[0] == 720 && log_heights[1] == 480);
	assert (sleeps == splash_until_sleeps);

	/* New text is drawn again, but no sooner than REDRAW_STEPS after the last draw */
	sleeps = log_draws = 0;
	splash_heads = 1;
	append_text = "MCP: Preparing cabinet-U.rpx\n";
	append_at_sleep = 2;
	show_transition (&ring, ring.write_offset);
	assert (log_draws == 2 && sleeps == splash_until_sleeps);
	append_text = 0;

	/* A linear buffer outside root's splash, or one that runs past its end, is left alone */
	sleeps = log_draws = 0;
	splash_surface = 0x52dea000;
	splash_until_sleeps = 3;
	show_transition (&ring, ring.write_offset);
	assert (log_draws == 0 && sleeps == TRANSITION_STEPS);
	sleeps = 0;
	splash_surface = SPLASH_END - 1280 * 720 * 4 + 4;
	show_transition (&ring, ring.write_offset);
	assert (log_draws == 0);
	splash_surface = 0;

	/* A crash ends it and the position stays before the marker */
	sleeps = log_draws = 0;
	splash_until_sleeps = TRANSITION_STEPS;
	append_text = "COS encountered unrecoverable error\n";
	append_at_sleep = 7;
	uint32_t before_crash = ring.write_offset;
	uint32_t at = show_transition (&ring, before_crash);
	assert (sleeps == append_at_sleep && log_draws == 1);
	assert (text_written (&ring, at, ring.write_offset, crash_marker, sizeof crash_marker - 1));
	append_text = 0;
	splash_heads = 0;

	/* With crash_screen off the report is still copied for the PC, but nothing is drawn */
	crash_draws = 0;
	splash_heads = 3;
	uint32_t revision_before = text_revision;
	show_report (&ring);
	assert (crash_draws == 2 && text_revision == revision_before + 2);
	config_changed = CONFIG_CRASH_SCREEN;
	show_report (&ring);
	assert (crash_draws == 2 && text_revision == revision_before + 4 && block.text_length > 0);
	config_changed = 0;
	splash_heads = 0;

	puts ("display trace: armed start, change records, early stop at a crash passed");
	puts ("transition screen: splash-only drawing, redraws, title and crash endings passed");
	return 0;
}
