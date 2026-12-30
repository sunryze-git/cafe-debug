/* An IOSU thread in IOS-MCP that shows the crash screen (render.c) after a PowerPC crash. It watches
 * MCP's syslog ring for MCP's "COS encountered unrecoverable error", copies the text before it, and
 * for the TV (D1) and GamePad (D2) display controllers draws the screen as linear pixels into the
 * scan buffer the crashed program left them on, then switches them to linear. GPU registers go
 * through the plugin's kernel command, only with the PowerPC held in reset. */
#include "kernel.h"
#include "boot.h"
#include "bsp.h"
#include "config.h"
#include "fault.h"
#include "font_blob.h"
#include "mcp.h"
#include "server.h"
#include "led.h"
#include "title.h"

/* R6xx display controller registers, D1 at 0x6100 and D2 0x800 above */
#define D2_OFFSET 0x800
enum {
	GRPH_ENABLE = 0x6100,
	GRPH_CONTROL = 0x6104,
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

static const char crash_marker[] = "COS encountered unrecoverable";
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

/* Cache font data after the visible TV pixels in saved-frame slot A only once the PowerPC stops. */
#define SPARE_START 0x17884000
#define SPARE_END 0x178c0000
/* A change shows HOME's picture for about a second */
#define TITLE_POLL_US 20000
#define SERVER_PRIORITY 0x78
#define SERVER_FLAGS 1

int display_register (uint32_t offset, int writing, uint32_t value)
{
	switch (offset & ~D2_OFFSET) {
	case GRPH_CONTROL: return !writing || value == GRPH_CONTROL_LINEAR;
	case GRPH_ENABLE: return !writing || value <= 1;
	case GRPH_UPDATE: return writing && (!value || value == GRPH_UPDATE_LOCK);
	case GRPH_PRIMARY_SURFACE_ADDRESS:
	case GRPH_PITCH:
	case GRPH_X_END:
	case GRPH_Y_END: return !writing;
	default: return 0;
	}
}

static uint32_t gpu_read (uint32_t offset)
{
	return kernel_command (KERNEL_GPU_READ, offset, 0, 0);
}

static void gpu_write (uint32_t offset, uint32_t value)
{
	kernel_command (KERNEL_GPU_WRITE, offset, value, 0);
}

static void hold_in_reset (uint32_t address, uint32_t bit)
{
	kernel_command (KERNEL_HOLD_RESET, address, bit, 0);
}

static void silence_audio (void)
{
	hold_in_reset (LT_RSTCTRL, RSTB_AI_I2S5);
	hold_in_reset (HW_RSTCTRL, RSTB_AI_I2S3);
}

Block block;
volatile uint32_t crash_number;
volatile uint32_t text_revision;
volatile uint32_t shutdown_request;
static CrashReport report;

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

/* A syslog marker alone does not establish ownership of the display or its memory. */
static int powerpc_stopped (void)
{
	return !(kernel_command (KERNEL_READ32, HW_RSTCTRL, 0, 0) & RSTB_CPU);
}

/* Shows an IOSU fault, or the PowerPC crash report when fault is 0, on both displays, and stores the addresses
 * of the buffers it drew into, 0 for a display that shows none. The buffers are the program's, which are tiled
 * unless it has no graphics of its own, so the displays are black while linear pixels go into them. */
static void show (const FaultReport *fault, uint32_t surfaces[2])
{
	surfaces[0] = surfaces[1] = 0;
	if (!powerpc_stopped ())
		return;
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
			draw_fault_screen (canvas, (const Font *) font_blob, outlines, fault);
		else
			draw_crash_screen (canvas, (const Font *) font_blob, outlines, &report);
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

/* Distance from the first match to the end of the interval, or zero if absent. */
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
			return to - p;
	}
	return 0;
}

/* Include matches split across polls, but only if they end after seen. */
static int text_written (const volatile SyslogRing *ring, uint32_t seen, uint32_t now, const char *text,
			 uint32_t length)
{
	uint32_t written = now >= seen ? now - seen : now + ring->capacity - seen;
	uint32_t back = length - 1 < ring->capacity - written ? length - 1 : ring->capacity - written;
	uint32_t from = seen >= back ? seen - back : seen + ring->capacity - back;
	return text_between (ring, from, from + back + written, text, length);
}

/* Ring cursor and wait for MCP to finish storing the crash logs. */
static uint32_t buttons_seen, since_crash_us;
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
	stored = 0;
	uint8_t events;
	read_events (&events);
}

static void pressed (uint32_t reboot)
{
	if (!shutdown_request)
		shutdown_request = 1 + reboot;
}

/* MCP's event poller reads SMC SystemEventFlag on every other event and logs the press, which clears
 * it, so after a crash a press shows either in the flag or in MCP's line */
static void read_buttons (const volatile SyslogRing *ring)
{
	uint32_t now = ring->write_offset;
	if (now != buttons_seen) {
		int power = text_written (ring, buttons_seen, now, power_pressed, sizeof power_pressed - 1);
		int eject = text_written (ring, buttons_seen, now, eject_pressed, sizeof eject_pressed - 1);
		if (power || eject)
			pressed (eject > power);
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
int request_shutdown (uint32_t reboot)
{
	if (!crash_number || !mcp_powerpc_crashed) {
		if (!mcp_transitions_enabled)
			return -1;
		return reboot ? mcp_request_restart () : mcp_request_power_off (0, MCP_FULL_POWER_OFF);
	}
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

/* Waits one poll, then turns the console off or restarts it if the PC asked for that, or after a crash for POWER
 * or EJECT. After a crash, MCP stores its logs first. */
static void poll (const volatile SyslogRing *ring)
{
	wait_poll ();
	if (!crash_number)
		return;
	read_buttons (ring);
	if (shutdown_request && (stored || since_crash_us >= STORE_WAIT_US))
		shut_down (shutdown_request - 1);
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

static int present_boot_line (const Canvas *canvas, uint32_t y)
{
	/* The kernel accepts only the two fixed bases and a row number. */
	for (uint32_t i = 0; i < BOOT_DISPLAYS; i++)
		if (canvas->width == boot_displays[i].width)
			return kernel_command (KERNEL_BOOT_LINE, boot_displays[i].address, y, 0) == 1;
	return 0;
}

/* For the boot log and then the title log, which starts once the boot log's buffers are lost */
static char log_text[REPORT_TEXT];

static int draw_boot_displays (uint32_t heads, const char *text, uint32_t length, LogSink sink)
{
	for (uint32_t i = 0; i < BOOT_DISPLAYS; i++) {
		const BootDisplay *display = &boot_displays[i];
		Canvas canvas = { boot_pixels, 0, display->width, display->height };
		if ((heads & (1u << i)) && !draw_log_screen (&canvas, (const Font *) font_blob, text, length, sink))
			return 0;
	}
	return 1;
}

/* Independent of SD settings and the crash monitor. End on the first failed handoff check, even
 * partway through a frame. The kernel also expires the window if this thread is delayed. */
static int boot_log (void *unused)
{
	(void) unused;
	const volatile SyslogRing *last = 0;
	uint32_t drawn = 0;
	for (unsigned poll = 0; poll < 200; poll++) {
		uint32_t heads = kernel_command (KERNEL_BOOT_LINE, 0, 0, 0);
		if (!heads)
			break;
		const volatile SyslogRing *ring = active_syslog ();
		if (ring) {
			uint32_t end = ring->write_offset;
			if (last != ring || drawn != end) {
				uint32_t length = copy_text (ring, end, log_text, sizeof log_text);
				if (length && !draw_boot_displays (heads, log_text, length, present_boot_line))
					return 0;
				last = ring;
				drawn = end;
			}
		}
		mcp_usleep (50000);
	}
	return 0;
}

/* The title log's place in the ring, shared with the function that hands over its lines */
static TitleFollower title;
static const volatile SyslogRing *title_ring;
static uint32_t title_seen;

/* Reads the log's new text and passes on the state it leads to. A new ring starts from nothing: lines may have been
 * lost between the two. */
static void follow_titles (void)
{
	const volatile SyslogRing *ring = active_syslog ();
	TitleState before = title.state;
	if (ring != title_ring) {
		title_ring = ring;
		title_seen = ring ? ring->write_offset : 0;
		title = (TitleFollower) { 0 };
	}
	if (ring)
		for (uint32_t end = ring->write_offset; title_seen != end;) {
			title_follow (&title, ring->data[title_seen]);
			title_seen = title_seen + 1 == ring->capacity ? 0 : title_seen + 1;
		}
	/* Asked on every poll: the kernel trusts MCP's holds only if it has looked at them all along */
	TitleState now = kernel_command (KERNEL_TITLE_LINE, 0, title.state == before ? TITLE_ASK : title.state, 0);
	if (now == TITLE_UNSURE)
		title_forget (&title);
	else
		title.state = now;
}

static int present_title_line (const Canvas *canvas, uint32_t y)
{
	uint32_t display = canvas->width == boot_displays[0].width ? 0 : 1;
	while (title_may_draw (&title)) {
		/* The address of the next character tells both the ring and the place in it */
		uint32_t seen = (uint32_t) (uintptr_t) (title_ring->data + title_seen);
		uint32_t result = kernel_command (KERNEL_TITLE_LINE, boot_displays[display].address, y, seen);
		if (result != TITLE_LOG_GREW)
			return result == 1;
		follow_titles ();
	}
	return 0;
}

/* Draws the log over HOME's last picture while one title replaces another. The picture is in Cafe OS's saved-frame
 * slot A, which both displays show until the new title draws. No GPU register is read or written: the PowerPC
 * resets the GPU's bus during a change. */
static int title_log (void *unused)
{
	(void) unused;
	uint32_t drawn = 0;
	int complete = 0;
	for (;;) {
		mcp_usleep (TITLE_POLL_US);
		TitleState before = title.state;
		follow_titles ();
		if (!title_may_draw (&title))
			continue;
		if (complete && before && drawn == title_seen)
			continue;
		drawn = title_seen;
		uint32_t length = copy_text (title_ring, drawn, log_text, sizeof log_text);
		complete = draw_boot_displays (3, log_text, length, present_title_line);
	}
	return 0;
}

/* The logs draw below the regular workers' priority. A missing thread slot only costs the log. */
static void start_log (int (*work) (void *), uint8_t *stack, uint32_t size)
{
	int id = create_thread (work, 0, stack + size, size, 0x40, SERVER_FLAGS);
	if (id >= 0 && start_thread (id) < 0)
		cancel_thread (id, 0);
}

static void start_boot_log (void)
{
	static uint8_t stack[4096] __attribute__ ((aligned (8)));
	if (find_boot_displays ())
		start_log (boot_log, stack, sizeof stack);
}

static void start_title_log (void)
{
	static uint8_t stack[4096] __attribute__ ((aligned (8)));
	/* Without MCP's count of holds, only the log could end a change, and that can be too late */
	if (config_enabled (CONFIG_TITLE_SWITCH_LOG)
	    && MCP_TRANSITION_HOLDS_LITERAL == (uint32_t) (uintptr_t) &mcp_transition_holds)
		start_log (title_log, stack, sizeof stack);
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
	parse_report (block.text, block.text_length, &report);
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

static int server_thread, led_thread;

static int start_worker (int (*work) (void *), uint8_t *stack, uint32_t size)
{
	int result = -1;
	for (unsigned attempt = 0; attempt < 10; attempt++) {
		int thread = create_thread (work, 0, stack + size, size, SERVER_PRIORITY, SERVER_FLAGS);
		result = thread < 0 ? thread : start_thread (thread);
		if (result >= 0)
			return thread;
		if (thread >= 0 && cancel_thread (thread, 0) < 0)
			break;
		mcp_usleep (100000);
	}
	return result;
}

/* Whether a head shows another buffer since show: the GPU may still finish flips the program queued */
static int screen_replaced (const uint32_t surfaces[2])
{
	if (!powerpc_stopped ())
		return 0;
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

/* MCP normally panics when the PowerPC crashes. Only keep it running if we will handle the crash. */
static const struct {
	uint32_t address, original, patched;
} panic_calls[] = {
	{ 0x05034554, 0xf024fe94, 0x46c046c0 },
	{ 0x05020414, 0x1c31f038, 0x1c3146c0 },
	{ 0x05020418, 0xff33e7d2, 0x46c0e7d2 },
};
#define PANIC_CALLS (sizeof panic_calls / sizeof panic_calls[0])

int panic_word_allowed (uint32_t address, int writing, uint32_t value)
{
	for (uint32_t i = 0; i < PANIC_CALLS; i++)
		if (address == panic_calls[i].address)
			return !writing || value == panic_calls[i].patched;
	return 0;
}

static void install_crash_handler (void)
{
	if (!config_enabled (CONFIG_CRASH_HANDLER))
		return;
	for (uint32_t i = 0; i < PANIC_CALLS; i++) {
		uint32_t address = panic_calls[i].address;
		if (kernel_command (KERNEL_READ32, address, 0, 0) != panic_calls[i].original) {
			mcp_printf ("cafe-debug: unexpected code at %08x, MCP's panic calls stay\n", address);
			return;
		}
	}
	for (uint32_t i = 0; i < PANIC_CALLS; i++)
		kernel_command (KERNEL_WRITE32, panic_calls[i].address, panic_calls[i].patched, 0);
	for (uint32_t i = 0; i < PANIC_CALLS; i++) {
		uint32_t address = panic_calls[i].address;
		if (kernel_command (KERNEL_READ32, address, 0, 0) != panic_calls[i].patched) {
			mcp_printf ("cafe-debug: the patch at %08x did not take\n", address);
			return;
		}
	}
	mcp_printf ("cafe-debug: MCP's panic calls patched\n");
}

static void watch (const volatile SyslogRing *ring, uint32_t seen);

int run (void *unused)
{
	(void) unused;
	static uint8_t server_stack[8192] __attribute__ ((aligned (8)));
	static uint8_t led_stack[4096] __attribute__ ((aligned (8)));
	server_thread = start_worker (server_run, server_stack, sizeof server_stack);
	led_thread = start_worker (led_run, led_stack, sizeof led_stack);
	if (led_thread < 0) {
		led_last_error = led_thread;
		led_state = LED_FAILED;
	}
	start_boot_log ();
	config_load ();
	const volatile SyslogRing *ring;
	while (!(ring = active_syslog ()))
		mcp_usleep (POLL_US);
	uint32_t seen = ring->write_offset;
	mcp_printf ("cafe-debug: MCP worker threads: server %d, LED %d\n", server_thread, led_thread);
	set_panic_behavior (1);
	install_crash_handler ();
	start_title_log ();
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
		seen = now;
		if (!crashed || !config_enabled (CONFIG_CRASH_HANDLER) || (!mcp_powerpc_crashed && !powerpc_stopped ()))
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
