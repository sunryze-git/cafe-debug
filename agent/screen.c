/* An IOSU thread in IOS-MCP that shows the crash screen (render.c) after a PowerPC crash. It watches
 * MCP's syslog ring for MCP's "COS encountered unrecoverable error", copies the text before it, and
 * for the TV (D1) and GamePad (D2) display controllers draws the screen as linear pixels into the
 * scan buffer the crashed program left them on, then switches them to linear. GPU registers go
 * through Latte's indirect access with MochaPayload's kernel commands, whose write is a 32-bit store.
 * Built for MCP's address space: big-endian ARM926, linked by agent.ld into the toolkit's code region
 * and started there by the fork's toolkit.cpp, which starts only `run`; `run` starts the server thread. */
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
	GRPH_CONTROL = 0x6104,
	GRPH_PRIMARY_SURFACE_ADDRESS = 0x6110,
	GRPH_PITCH = 0x6120,
	GRPH_X_END = 0x6134,
	GRPH_Y_END = 0x6138,
	GRPH_UPDATE = 0x6144,
};
#define GRPH_UPDATE_LOCK 0x00010000
/* 32 bits per pixel, linear aligned */
#define GRPH_CONTROL_LINEAR 0x00100002

/* Active low; held in reset, the TV's (I2S5) and the GamePad's (I2S3) outputs stop replaying their last
 * 6 ms of sound. HW_RSTCTRL also holds the PowerPC's and other blocks' resets, so only bit 14 changes. */
#define LT_RSTCTRL 0x0d8005e0
#define RSTB_AI_I2S5 0x8
#define HW_RSTCTRL 0x0d800194
#define RSTB_AI_I2S3 0x4000

/* MochaPayload's syslogserver.h */
typedef struct {
	uint32_t write_offset, read_offset, capacity;
	char *data;
} SyslogRing;
#define ACTIVE_SYSLOG ((SyslogRing *volatile *) 0x05095ecc)

static const char crash_marker[] = "COS encountered unrecoverable";
static const char crash_count[] = "MCP: life time number of fatal errors - ";
#define POLL_US 250000
/* MCP stops the PowerPC as it prints the marker */
#define SETTLE_US 1000000
/* MCP prints its count of fatal errors a few seconds after the marker */
#define COUNT_WAIT_US 15000000

/* The priority and flag of the toolkit's other thread (toolkit.cpp) */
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
uint32_t agent_ready;

static void show (uint32_t offset)
{
	Canvas canvas = {
		(uint32_t *) gpu_read (GRPH_PRIMARY_SURFACE_ADDRESS + offset),
		gpu_read (GRPH_PITCH + offset),
		gpu_read (GRPH_X_END + offset),
		gpu_read (GRPH_Y_END + offset),
	};
	draw_crash_screen (&canvas, (const Fonts *) fonts_blob, &block.report);
	flush_dcache (canvas.pixels, canvas.pitch * canvas.height * 4);
	gpu_write (GRPH_UPDATE + offset, GRPH_UPDATE_LOCK);
	gpu_write (GRPH_CONTROL + offset, GRPH_CONTROL_LINEAR);
	gpu_write (GRPH_UPDATE + offset, 0);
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

/* Whether text appears in what was written between seen and now, which may cut it in two */
static int text_written (const volatile SyslogRing *ring, uint32_t seen, uint32_t now, const char *text,
	uint32_t length)
{
	uint32_t from = seen >= length ? seen - length : seen;
	return text_between (ring, from, now, text, length);
}

static uint32_t copy_text (const volatile SyslogRing *ring, uint32_t end, char *out)
{
	uint32_t length = end >= REPORT_TEXT ? REPORT_TEXT : end;
	uint32_t start = end + ring->capacity - length;
	for (uint32_t i = 0; i < length; i++)
		out[i] = ring_at (ring, start + i);
	return length;
}

/* Draws the report parsed from the ring's text up to its end, and returns that end */
static uint32_t show_report (const volatile SyslogRing *ring)
{
	uint32_t end = ring->write_offset;
	text_revision++;
	compiler_barrier ();
	block.text_length = copy_text (ring, end, block.text);
	compiler_barrier ();
	text_revision++;
	parse_report (block.text, block.text_length, &block.report);
	show (0);
	show (D2_OFFSET);
	return end;
}

/* Copies the text again when MCP prints its count of fatal errors, after the crash screen, so that the
 * PC's crash report has it */
static void wait_for_count (const volatile SyslogRing *ring, uint32_t seen)
{
	for (uint32_t waited = 0; waited < COUNT_WAIT_US; waited += POLL_US) {
		mcp_usleep (POLL_US);
		uint32_t now = ring->write_offset;
		if (now == seen)
			continue;
		if (text_written (ring, seen, now, crash_count, sizeof crash_count - 1)) {
			show_report (ring);
			return;
		}
		seen = now;
	}
}

extern uint32_t __bss_start[], __bss_end[];
extern char __server_stack_start[], __server_stack_end[];
extern char __led_stack_start[], __led_stack_end[];

static void start_server (void)
{
	int thread = create_thread (server_run, 0, __server_stack_end, __server_stack_end - __server_stack_start,
		SERVER_PRIORITY, SERVER_FLAGS);
	if (thread >= 0)
		start_thread (thread);
}

static void start_led (void)
{
	int thread = create_thread (led_run, 0, __led_stack_end, __led_stack_end - __led_stack_start,
		SERVER_PRIORITY, SERVER_FLAGS);
	int result = thread < 0 ? thread : start_thread (thread);
	if (result < 0) {
		led_last_error = result;
		led_state = LED_FAILED;
	}
}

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

	for (;;) {
		mcp_usleep (POLL_US);
		uint32_t now = ring->write_offset;
		if (now == seen)
			continue;
		int crashed = text_written (ring, seen, now, crash_marker, sizeof crash_marker - 1);
		seen = now;
		if (!crashed)
			continue;
		silence_audio ();
		mcp_usleep (SETTLE_US);
		uint32_t shown = show_report (ring);
		crash_number++;
		wait_for_count (ring, shown);
		seen = ring->write_offset;
	}
	return 0;
}
