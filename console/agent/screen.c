/* An IOSU thread in IOS-MCP that shows the crash screen (render.c) after a PowerPC crash. It watches
 * MCP's syslog ring for MCP's "COS encountered unrecoverable error", copies the text before it, and
 * for the TV (D1) and GamePad (D2) display controllers draws the screen as linear pixels into the
 * scan buffer the crashed program left them on, then switches them to linear. GPU registers go
 * through Latte's indirect access with MochaPayload's kernel commands, whose write is a 32-bit store.
 * After a crash, a press of POWER turns the console off and a press of EJECT restarts it, since Cafe OS is
 * no longer there to do it.
 * With iosu_fault_screen on, it also finds IOSU threads stopped by a fault (fault.c), halts the PowerPC and
 * shows them the same way.
 * Built for MCP's address space: big-endian ARM926, linked by agent.ld into the toolkit's code region
 * and started there by the fork's toolkit.cpp, which starts only `run`; `run` starts the server thread. */
#include "bsp.h"
#include "config.h"
#include "fault.h"
#include "fonts_blob.h"
#include "mcp.h"
#include "server.h"
#include "led.h"

#define LT_GPUINDADDR 0x0d800620
#define LT_GPUINDDATA 0x0d800624
#define GPU_REGISTER_SPACE 0xc0000000

/* R6xx display controller registers, D1 at 0x6100 and D2 0x800 above */
#define D2_OFFSET 0x800
enum {
	GRPH_ENABLE = 0x6100,
	GRPH_CONTROL = 0x6104,
	GRPH_SWAP_CONTROL = 0x610c,
	GRPH_PRIMARY_SURFACE_ADDRESS = 0x6110,
	GRPH_PITCH = 0x6120,
	GRPH_X_END = 0x6134,
	GRPH_Y_END = 0x6138,
	GRPH_UPDATE = 0x6144,
};
#define GRPH_UPDATE_LOCK 0x00010000
/* Above any display mode, and small enough for a buffer's size to fit 32 bits */
#define MAX_HEAD_SIDE 0x1000
/* 32 bits per pixel, linear aligned */
#define GRPH_CONTROL_LINEAR 0x00100002

/* Active low; held in reset, the TV's (I2S5) and the GamePad's (I2S3) outputs stop replaying their last
 * 6 ms of sound. HW_RSTCTRL also holds the PowerPC's and other blocks' resets, so only bit 14 changes. */
#define LT_RSTCTRL 0x0d8005e0
#define RSTB_AI_I2S5 0x8
#define HW_RSTCTRL 0x0d800194
#define RSTB_AI_I2S3 0x4000
/* The PowerPC's hard and soft resets. IOS-BSP clears the same two bits when MCP halts the PowerPC with
 * bspWrite("PPC", 0, "Exe", 1, 2), but may be the process that stopped. */
#define RSTB_CPU 0x210

/* MochaPayload's syslogserver.h */
typedef struct {
	uint32_t write_offset, read_offset, capacity;
	char *data;
} SyslogRing;
#define ACTIVE_SYSLOG ((SyslogRing *volatile *) 0x05095ecc)

static const char crash_marker[] = "COS encountered unrecoverable";
/* The PowerPC kernel's line at the start of every title switch */
static const char switch_marker[] = "KiPrepareTitleAsync";
static const char crash_count[] = "MCP: life time number of fatal errors - ";
static const char power_pressed[] = "MCP: Power button pressed";
static const char eject_pressed[] = "MCP: Eject button pressed";
static const char logs_stored[] = "MCP: Finished storing current logs";
#define POLL_US 250000
/* How often stopped IOSU threads are looked for between two polls */
#define FAULT_SCAN_US 50000
/* MCP stops the PowerPC as it prints the marker */
#define SETTLE_US 1000000
/* A display turns off at the end of its frame, at most 1/50 s away */
#define HIDE_US 40000
/* MCP prints its count of fatal errors a few seconds after the marker */
#define COUNT_WAIT_US 15000000
/* MCP stores the crash's logs about 7 s after the marker; a press waits for that, but not forever */
#define STORE_WAIT_US 15000000
/* How long MCP has to suspend IOSU's services and turn the console off or reset it */
#define CLEAN_SHUTDOWN_US 15000000
/* More than Cafe OS ever disables power transitions */
#define MOST_TRANSITION_HOLDS 16

/* The priority and flag of the toolkit's other thread (toolkit.cpp) */
/* Root's splash buffers, the TV's at 0x17500000 and the GamePad's at 0x178c0000, measured during a title
 * switch (docs/protocol.md, "Display trace"); the server's write table holds the same range */
#define SPLASH_START 0x17500000
#define SPLASH_END 0x17a64000
/* The memory between the two, where a crash screen puts what it reads from the console's font: the PowerPC has
 * stopped by then */
#define SPARE_START 0x17884000
#define SPARE_END 0x178c0000
/* The transition screen checks the heads every 20 ms for up to 15 s and redraws at most every 100 ms */
#define TRANSITION_STEP_US 20000
#define TRANSITION_STEPS 750
#define REDRAW_STEPS 5
#define LOG_TEXT 0x1800
/* A display trace samples both display controllers every 5 ms for 8 s */
#define TRACE_STEP_US 5000
#define TRACE_STEPS 1600
/* A trace looks for stopped IOSU threads less often, to keep its timing */
#define TRACE_FAULT_STEPS 8
#define SERVER_PRIORITY 0x78
#define SERVER_FLAGS 1

static uint32_t gpu_read (uint32_t offset)
{
	kernel_command (KERNEL_WRITE32, LT_GPUINDADDR, GPU_REGISTER_SPACE | offset, 0);
	return kernel_command (KERNEL_READ32, LT_GPUINDDATA, 0, 0);
}

static void gpu_write (uint32_t offset, uint32_t value)
{
	kernel_command (KERNEL_WRITE32, LT_GPUINDADDR, GPU_REGISTER_SPACE | offset, 0);
	kernel_command (KERNEL_WRITE32, LT_GPUINDDATA, value, 0);
}

static void hold_in_reset (uint32_t address, uint32_t bit)
{
	uint32_t reset = kernel_command (KERNEL_READ32, address, 0, 0);
	kernel_command (KERNEL_WRITE32, address, reset & ~bit, 0);
}

static void silence_audio (void)
{
	hold_in_reset (LT_RSTCTRL, RSTB_AI_I2S5);
	hold_in_reset (HW_RSTCTRL, RSTB_AI_I2S3);
}

Block block;
volatile uint32_t crash_number;
volatile uint32_t text_revision;
DisplayTrace display_trace;
volatile uint32_t trace_revision;
volatile uint32_t trace_armed;
/* Only the screen thread uses these: the transition screen's text is done with before a crash is parsed */
static union {
	CrashReport report;
	char log_text[LOG_TEXT];
} scratch;
uint32_t agent_ready;

/* Reads the buffer a head shows into canvas and returns its address, or 0 when the head is off or has no
 * usable buffer */
static uint32_t head_canvas (uint32_t offset, Canvas *canvas)
{
	uint32_t surface = gpu_read (GRPH_PRIMARY_SURFACE_ADDRESS + offset);
	uint32_t pitch = gpu_read (GRPH_PITCH + offset);
	uint32_t width = gpu_read (GRPH_X_END + offset), height = gpu_read (GRPH_Y_END + offset);
	if (!(gpu_read (GRPH_ENABLE + offset) & 1) || surface % 4 || !width || !height || width > pitch
	    || pitch > MAX_HEAD_SIDE || height > MAX_HEAD_SIDE)
		return 0;
	*canvas = (Canvas) { (uint32_t *) surface, pitch, width, height };
	return surface;
}

/* Shows an IOSU fault, or the PowerPC crash in scratch when fault is 0, on both displays, and stores the addresses
 * of the buffers it drew into, 0 for a display that shows none. The buffers are the program's, which are tiled
 * unless it has no graphics of its own, so the displays are black while linear pixels go into them. */
static void show (const FaultReport *fault, uint32_t surfaces[2])
{
	TrueType *font = (TrueType *) SPARE_START, *outlines = 0;
	if (truetype_open_shared (font, mcp_shared_data, SHARED_DATA_SIZE))
		outlines = font;
	Canvas canvases[2];
	for (uint32_t head = 0; head < 2; head++) {
		surfaces[head] = head_canvas (head * D2_OFFSET, &canvases[head]);
		if (surfaces[head])
			gpu_write (GRPH_ENABLE + head * D2_OFFSET, 0);
	}
	mcp_usleep (HIDE_US);
	for (uint32_t head = 0; head < 2; head++) {
		const Canvas *canvas = &canvases[head];
		if (!surfaces[head])
			continue;
		if (outlines)
			truetype_cache (outlines, outlines + 1, SPARE_END - SPARE_START - sizeof *outlines);
		if (fault)
			draw_fault_screen (canvas, (const Fonts *) fonts_blob, outlines, fault);
		else
			draw_crash_screen (canvas, (const Fonts *) fonts_blob, outlines, &scratch.report);
		flush_dcache (canvas->pixels, canvas->pitch * canvas->height * 4);
	}
	for (uint32_t head = 0; head < 2; head++) {
		uint32_t offset = head * D2_OFFSET;
		if (!surfaces[head])
			continue;
		gpu_write (GRPH_UPDATE + offset, GRPH_UPDATE_LOCK);
		gpu_write (GRPH_CONTROL + offset, GRPH_CONTROL_LINEAR);
		gpu_write (GRPH_ENABLE + offset, 1);
		gpu_write (GRPH_UPDATE + offset, 0);
	}
}

/* Positions run up to twice the capacity, so that one subtraction wraps them */
static char ring_at (const volatile SyslogRing *ring, uint32_t position)
{
	return ring->data[position >= ring->capacity ? position - ring->capacity : position];
}

/* Whether text starts between from and to, ring positions with to possibly wrapped below from */
static int text_between (const volatile SyslogRing *ring, uint32_t from, uint32_t to, const char *text,
			 uint32_t length)
{
	if (to < from)
		to += ring->capacity;
	for (uint32_t p = from; p + length <= to; p++) {
		uint32_t i = 0;
		while (i < length && ring_at (ring, p + i) == text[i])
			i++;
		if (i == length)
			return 1;
	}
	return 0;
}

/* Whether text that ends after seen appears in what was written up to now, which may cut it in two */
static int text_written (const volatile SyslogRing *ring, uint32_t seen, uint32_t now, const char *text,
			 uint32_t length)
{
	uint32_t written = now >= seen ? now - seen : now + ring->capacity - seen;
	uint32_t back = length - 1 < ring->capacity - written ? length - 1 : ring->capacity - written;
	uint32_t from = seen >= back ? seen - back : seen + ring->capacity - back;
	return text_between (ring, from, from + back + written, text, length);
}

/* What happened since the last crash: the ring position read up to, the time waited, the first press
 * (0 for POWER, 1 for EJECT), and MCP having stored its logs */
#define NO_PRESS 0xffffffff
static uint32_t buttons_seen, since_crash_us, press;
static int stored;

/* SMC SystemEventFlag, unless IOS-BSP is stopped and would never answer */
static int read_events (uint8_t *events)
{
	return fault_scan ().processes & (1 << PID_BSP) ? -1 : bsp_read_system_events (events);
}

/* Starts counting from the crash screen's text up to shown, and discards any SMC event from before */
static void watch_buttons (uint32_t shown)
{
	buttons_seen = shown;
	since_crash_us = 0;
	press = NO_PRESS;
	stored = 0;
	uint8_t events;
	read_events (&events);
}

static void pressed (uint32_t reboot)
{
	if (press == NO_PRESS)
		press = reboot;
}

/* MCP's event poller reads SMC SystemEventFlag on every other event and logs the press, which clears
 * it, so after a crash a press shows either in the flag or in MCP's line */
static void read_buttons (const volatile SyslogRing *ring)
{
	uint32_t now = ring->write_offset;
	if (now != buttons_seen) {
		if (text_written (ring, buttons_seen, now, power_pressed, sizeof power_pressed - 1))
			pressed (0);
		if (text_written (ring, buttons_seen, now, eject_pressed, sizeof eject_pressed - 1))
			pressed (1);
		stored |= text_written (ring, buttons_seen, now, logs_stored, sizeof logs_stored - 1);
		buttons_seen = now;
	}
	uint8_t events;
	if (!read_events (&events)) {
		if (events & SMC_EVENT_POWER_BUTTON)
			pressed (0);
		if (events & SMC_EVENT_EJECT_BUTTON)
			pressed (1);
	}
	if (since_crash_us < STORE_WAIT_US)
		since_crash_us += POLL_US;
}

static int fault_seen (void)
{
	return fault_watch () && fault_scan ().count;
}

/* Waits one poll, or until an IOSU thread is stopped by a fault before any crash */
static void wait_poll (void)
{
	if (crash_number || !fault_watch ()) {
		mcp_usleep (POLL_US);
		return;
	}
	for (uint32_t waited = 0; waited < POLL_US && !fault_seen (); waited += FAULT_SCAN_US)
		mcp_usleep (FAULT_SCAN_US);
}

/* Asks MCP to suspend IOSU's services and then turn the console off or restart it. Returns 0 when it will try. */
static int request_shutdown (uint32_t reboot)
{
	if (reboot)
		return mcp_request_restart ();
	/* Cafe OS disables transitions while a program must not be interrupted, and now cannot enable them */
	for (uint32_t i = 0; i < MOST_TRANSITION_HOLDS && !mcp_transitions_enabled; i++)
		mcp_enable_transitions (1);
	return mcp_request_power_off (0, MCP_FULL_POWER_OFF);
}

/* Whether MCP has taken the request, or negative once it has refused */
static volatile int shutdown_accepted;

static int ask_mcp (void *reboot)
{
	int result = request_shutdown (reboot != 0);
	shutdown_accepted = result ? result : 1;
	return 0;
}

/* Answers the suspend request that MCP holds back until the PowerPC does, which it cannot any more. MCP does the
 * same (0x05034520) for one it holds when the PowerPC crashes. Any it holds before it takes this thread's request
 * is not this thread's to answer. */
static void answer_for_powerpc (void)
{
	void *request = mcp_held_suspend;
	if (!request || !mcp_powerpc_crashed || shutdown_accepted <= 0)
		return;
	mcp_held_suspend = 0;
	resource_reply (request, 0);
}

/* Turns the console off or restarts it, cleanly if possible: IOS_Shutdown resets the hardware at once, whatever
 * IOS-FS has not written yet. MCP would wait for good for a process stopped by a fault. It is asked on a thread
 * of its own, since the request waits for good when MCP's worker is stuck and its queue is full. Meanwhile this
 * thread leaves the hardware alone. */
static void shut_down (uint32_t reboot)
{
	static uint8_t stack[0x1000] __attribute__ ((aligned (8)));
	if (!fault_scan ().count) {
		shutdown_accepted = 0;
		int thread = create_thread (ask_mcp, (void *) reboot, stack + sizeof stack, sizeof stack, SERVER_PRIORITY,
					    SERVER_FLAGS);
		if (thread >= 0 && start_thread (thread) >= 0)
			for (uint32_t waited = 0; waited < CLEAN_SHUTDOWN_US && shutdown_accepted >= 0; waited += POLL_US) {
				mcp_usleep (POLL_US);
				answer_for_powerpc ();
			}
	}
	shutdown_ios (reboot);
}

/* Waits one poll, then after a crash turns the console off for POWER or restarts it for EJECT, once MCP
 * has stored the crash's logs */
static void poll (const volatile SyslogRing *ring)
{
	wait_poll ();
	if (!crash_number)
		return;
	read_buttons (ring);
	if (press != NO_PRESS && (stored || since_crash_us >= STORE_WAIT_US))
		shut_down (press);
}

/* Copies the last text written before end. MCP zeroes the ring whenever it starts logging, so the ring's last
 * byte is set only once the ring has wrapped. */
static uint32_t copy_text (const volatile SyslogRing *ring, uint32_t end, char *out, uint32_t capacity)
{
	uint32_t written = ring->data[ring->capacity - 1] ? ring->capacity : end;
	uint32_t length = written >= capacity ? capacity : written;
	uint32_t start = end + ring->capacity - length;
	for (uint32_t i = 0; i < length; i++)
		out[i] = ring_at (ring, start + i);
	return length;
}

/* Copies the ring's text up to its end for the PC, and returns that end */
static uint32_t publish_text (const volatile SyslogRing *ring)
{
	uint32_t end = ring->write_offset;
	text_revision++;
	compiler_barrier ();
	block.text_length = copy_text (ring, end, block.text, REPORT_TEXT);
	compiler_barrier ();
	text_revision++;
	return end;
}

/* Draws the report parsed from the ring's text up to its end, and returns that end */
static uint32_t show_report (const volatile SyslogRing *ring)
{
	uint32_t end = publish_text (ring);
	parse_report (block.text, block.text_length, &scratch.report);
	if (config_enabled (CONFIG_CRASH_SCREEN)) {
		uint32_t surfaces[2];
		show (0, surfaces);
	}
	return end;
}

/* Copies the text again when MCP prints its count of fatal errors, after the crash screen, so that the
 * PC's crash report has it */
static void wait_for_count (const volatile SyslogRing *ring, uint32_t seen)
{
	for (uint32_t waited = 0; waited < COUNT_WAIT_US; waited += POLL_US) {
		poll (ring);
		uint32_t now = ring->write_offset;
		if (now == seen)
			continue;
		if (text_written (ring, seen, now, crash_count, sizeof crash_count - 1)) {
			publish_text (ring);
			return;
		}
		seen = now;
	}
}

static const uint32_t trace_registers[TRACE_REGISTERS - 1] = {
	GRPH_ENABLE,
	GRPH_CONTROL,
	GRPH_SWAP_CONTROL,
	GRPH_PRIMARY_SURFACE_ADDRESS,
	GRPH_PITCH,
};

static void sample_heads (uint32_t heads[2][TRACE_REGISTERS])
{
	for (uint32_t head = 0; head < 2; head++) {
		uint32_t offset = head ? D2_OFFSET : 0;
		for (uint32_t i = 0; i < TRACE_REGISTERS - 1; i++)
			heads[head][i] = gpu_read (trace_registers[i] + offset);
		heads[head][TRACE_REGISTERS - 1] = gpu_read (GRPH_X_END + offset) << 16
						   | (gpu_read (GRPH_Y_END + offset) & 0xffff);
	}
}

/* The last line written before end, without its line break, cut to its last TRACE_LINE - 1 characters */
static void last_line (const volatile SyslogRing *ring, uint32_t end, char *out)
{
	uint32_t p = end + ring->capacity;
	uint32_t floor = p - ring->capacity;
	while (p > floor && (ring_at (ring, p - 1) == '\n' || ring_at (ring, p - 1) == '\r'))
		p--;
	uint32_t start = p;
	while (start > floor && p - start < TRACE_LINE - 1 && ring_at (ring, start - 1) != '\n')
		start--;
	uint32_t length = p - start;
	for (uint32_t i = 0; i < length; i++)
		out[i] = ring_at (ring, start + i);
	for (uint32_t i = length; i < TRACE_LINE; i++)
		out[i] = 0;
}

static int heads_differ (uint32_t a[2][TRACE_REGISTERS], uint32_t b[2][TRACE_REGISTERS])
{
	for (uint32_t head = 0; head < 2; head++)
		for (uint32_t i = 0; i < TRACE_REGISTERS; i++)
			if (a[head][i] != b[head][i])
				return 1;
	return 0;
}

/* Whether a title switch began in what was written since seen */
static int switch_started (const volatile SyslogRing *ring, uint32_t seen, uint32_t now)
{
	return text_written (ring, seen, now, switch_marker, sizeof switch_marker - 1);
}

/* The canvas of a head that shows a linear buffer lying wholly inside root's splash buffers */
static int splash_canvas (uint32_t offset, Canvas *canvas)
{
	if (gpu_read (GRPH_CONTROL + offset) != GRPH_CONTROL_LINEAR)
		return 0;
	uint32_t surface = head_canvas (offset, canvas);
	return surface >= SPLASH_START && surface < SPLASH_END
	       && canvas->pitch * canvas->height * 4 <= SPLASH_END - surface;
}

/* Draws the syslog's newest lines over root's splash on each head that shows it, at most every
 * REDRAW_STEPS steps and only when something changed, until no head shows it after one did, a crash
 * or an IOSU fault starts, or TRANSITION_STEPS pass. Returns the ring position read up to, kept before a crash's marker. */
static uint32_t show_transition (const volatile SyslogRing *ring, uint32_t seen)
{
	uint32_t drawn_heads = 0, drawn_at = 0, since_draw = REDRAW_STEPS;
	for (uint32_t step = 0; step < TRANSITION_STEPS; step++, since_draw++) {
		Canvas canvases[2];
		uint32_t heads = splash_canvas (0, &canvases[0]) | splash_canvas (D2_OFFSET, &canvases[1]) << 1;
		if ((drawn_heads && !heads) || fault_seen ())
			break;
		uint32_t now = ring->write_offset;
		if (now != seen) {
			if (text_written (ring, seen, now, crash_marker, sizeof crash_marker - 1))
				break;
			seen = now;
		}
		if (heads && since_draw >= REDRAW_STEPS && (heads != drawn_heads || now != drawn_at)) {
			uint32_t length = copy_text (ring, now, scratch.log_text, LOG_TEXT);
			for (uint32_t head = 0; head < 2; head++)
				if (heads & (1 << head)) {
					const Canvas *canvas = &canvases[head];
					draw_log_screen (canvas, (const Fonts *) fonts_blob, scratch.log_text, length);
					flush_dcache (canvas->pixels, canvas->pitch * canvas->height * 4);
				}
			drawn_heads = heads;
			drawn_at = now;
			since_draw = 0;
		}
		mcp_usleep (TRANSITION_STEP_US);
	}
	return seen;
}

/* Records each change of the display controllers for TRACE_STEPS, and stops early at a crash or IOSU fault. Returns the
 * ring position read up to, which stays before a crash's marker so that the caller still sees it. */
static uint32_t trace_display (const volatile SyslogRing *ring, uint32_t seen)
{
	uint32_t heads[2][TRACE_REGISTERS], previous[2][TRACE_REGISTERS];
	trace_revision++;
	compiler_barrier ();
	display_trace.count = 0;
	for (uint32_t step = 0; step < TRACE_STEPS; step++) {
		if (!(step % TRACE_FAULT_STEPS) && fault_seen ())
			break;
		sample_heads (heads);
		uint32_t now = ring->write_offset;
		if ((step == 0 || heads_differ (heads, previous)) && display_trace.count < TRACE_RECORDS) {
			TraceRecord *record = &display_trace.records[display_trace.count];
			record->step = step;
			record->ring_offset = now;
			for (uint32_t head = 0; head < 2; head++)
				for (uint32_t i = 0; i < TRACE_REGISTERS; i++)
					record->heads[head][i] = heads[head][i];
			last_line (ring, now, record->line);
			compiler_barrier ();
			display_trace.count++;
		}
		for (uint32_t head = 0; head < 2; head++)
			for (uint32_t i = 0; i < TRACE_REGISTERS; i++)
				previous[head][i] = heads[head][i];
		if (now != seen) {
			if (text_written (ring, seen, now, crash_marker, sizeof crash_marker - 1))
				break;
			seen = now;
		}
		mcp_usleep (TRACE_STEP_US);
	}
	compiler_barrier ();
	trace_revision++;
	return seen;
}

extern uint32_t __bss_start[], __bss_end[];
extern char __server_stack_start[], __server_stack_end[];
extern char __led_stack_start[], __led_stack_end[];

/* The agent's own threads, to name them after a fault */
static int server_thread, led_thread;

static void start_server (void)
{
	int thread = server_thread = create_thread (server_run, 0, __server_stack_end, __server_stack_end - __server_stack_start,
						    SERVER_PRIORITY, SERVER_FLAGS);
	if (thread >= 0)
		start_thread (thread);
}

static void start_led (void)
{
	int thread = led_thread = create_thread (led_run, 0, __led_stack_end, __led_stack_end - __led_stack_start,
						 SERVER_PRIORITY, SERVER_FLAGS);
	int result = thread < 0 ? thread : start_thread (thread);
	if (result < 0) {
		led_last_error = result;
		led_state = LED_FAILED;
	}
}

/* Whether a head shows another buffer since show: the GPU may still finish flips the program queued */
static int screen_replaced (const uint32_t surfaces[2])
{
	for (uint32_t head = 0; head < 2; head++) {
		Canvas canvas;
		uint32_t surface = head_canvas (head * D2_OFFSET, &canvas);
		if (surface != surfaces[head]
		    || (surface && gpu_read (GRPH_CONTROL + head * D2_OFFSET) != GRPH_CONTROL_LINEAR))
			return 1;
	}
	return 0;
}

/* Takes the threads stopped so far into the report, and returns whether it changed */
static int count_faults (FaultReport *fault)
{
	FaultScan scan = fault_scan ();
	int no_buttons = !!(scan.processes & (1 << PID_BSP));
	if (scan.count == fault->stopped && no_buttons == fault->no_buttons)
		return 0;
	fault->stopped = scan.count;
	fault->no_buttons = no_buttons;
	return 1;
}

/* Copies the log's text with the fault's lines after it, for the PC */
static void publish_fault (const volatile SyslogRing *ring, const FaultReport *fault)
{
	text_revision++;
	compiler_barrier ();
	uint32_t length = copy_text (ring, ring->write_offset, block.text, REPORT_TEXT - FAULT_TEXT);
	block.text_length = length + write_fault_text (fault, block.text + length);
	compiler_barrier ();
	text_revision++;
}

/* Halts the PowerPC, whose program would keep putting its own buffers on the display controllers, shows the
 * stopped IOSU thread at context, and waits for POWER or EJECT for good. The stopped process may be any of them, IOS-FS included, so nothing here may wait for one. */
static void show_fault (const volatile SyslogRing *ring, uint32_t context)
{
	/* MCP would store its logs once it misses the PowerPC's heartbeat, which could hang or write damaged state */
	mcp_stop_heartbeat ();
	hold_in_reset (HW_RSTCTRL, RSTB_CPU);
	silence_audio ();
	FaultReport fault;
	fault_read (context, &fault);
	if ((int) fault.thread == server_thread)
		fault.agent_thread = "Cafe Debug's server thread";
	else if ((int) fault.thread == led_thread)
		fault.agent_thread = "Cafe Debug's LED thread";
	count_faults (&fault);
	publish_fault (ring, &fault);
	uint32_t surfaces[2];
	show (&fault, surfaces);
	watch_buttons (ring->write_offset);
	/* MCP stores no logs without the heartbeat, so a press has nothing to wait for */
	stored = 1;
	crash_number++;
	for (;;) {
		poll (ring);
		int changed = count_faults (&fault);
		if (changed)
			publish_fault (ring, &fault);
		if (changed || screen_replaced (surfaces))
			show (&fault, surfaces);
	}
}

static void watch (const volatile SyslogRing *ring, uint32_t seen);

__attribute__ ((section (".text.entry"))) int run (void)
{
	for (uint32_t *word = __bss_start; word < __bss_end; word++)
		*word = 0;
	const volatile SyslogRing *ring = *ACTIVE_SYSLOG;
	uint32_t seen = ring->write_offset;
	start_server ();
	start_led ();
	agent_ready = 1;
	flush_dcache (&agent_ready, sizeof agent_ready);
	watch (ring, seen);
	return 0;
}

static void watch (const volatile SyslogRing *ring, uint32_t seen)
{
	for (;;) {
		poll (ring);
		uint32_t stopped_thread = crash_number ? 0 : fault_scan ().context;
		if (stopped_thread)
			show_fault (ring, stopped_thread);
		uint32_t now = ring->write_offset;
		if (now == seen)
			continue;
		int crashed = text_written (ring, seen, now, crash_marker, sizeof crash_marker - 1);
		if (!crashed && (trace_armed || config_enabled (CONFIG_TITLE_SWITCH_LOG))
		    && switch_started (ring, seen, now)) {
			if (trace_armed) {
				trace_armed = 0;
				seen = trace_display (ring, now);
			} else {
				seen = show_transition (ring, now);
			}
			continue;
		}
		seen = now;
		if (!crashed)
			continue;
		silence_audio ();
		mcp_usleep (SETTLE_US);
		uint32_t shown = show_report (ring);
		watch_buttons (shown);
		crash_number++;
		wait_for_count (ring, shown);
		seen = ring->write_offset;
	}
}
