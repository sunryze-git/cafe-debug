/* Host checks of the screen thread's POWER and EJECT handling after a crash: MCP's logged press, the SMC
 * flag, the wait for MCP to store the crash's logs, nothing before a crash, and a line split by the ring's wrap. */
#include <assert.h>
#include <stdio.h>
#include <string.h>

#include "mcp.h"
#undef mcp_usleep
#undef create_thread
#undef start_thread
#undef flush_dcache
#undef shutdown_ios
#undef kernel_command
#define mcp_usleep screen_test_usleep
#define create_thread screen_test_create_thread
#define start_thread screen_test_start_thread
#define flush_dcache screen_test_flush
#define shutdown_ios screen_test_shutdown
#define kernel_command screen_test_kernel_command

void screen_test_usleep (uint32_t microseconds);
int screen_test_create_thread (int (*entry) (void *), void *argument, void *stack, uint32_t size,
			       uint32_t priority, uint32_t flags);
int screen_test_start_thread (int thread);
void screen_test_flush (const volatile void *address, uint32_t length);
void screen_test_shutdown (uint32_t reboot);
uint32_t screen_test_kernel_command (uint32_t command, uint32_t a, uint32_t b, uint32_t c);

#include "screen.c"

static uint32_t shutdowns, shutdown_type, bsp_reads;
static uint8_t flag;
static int bsp_status;

void screen_test_usleep (uint32_t microseconds)
{
	(void) microseconds;
}

int screen_test_create_thread (int (*entry) (void *), void *argument, void *stack, uint32_t size,
			       uint32_t priority, uint32_t flags)
{
	(void) entry, (void) argument, (void) stack, (void) size, (void) priority, (void) flags;
	return -1;
}

int screen_test_start_thread (int thread)
{
	(void) thread;
	return -1;
}

void screen_test_flush (const volatile void *address, uint32_t length)
{
	(void) address, (void) length;
}

uint32_t screen_test_kernel_command (uint32_t command, uint32_t a, uint32_t b, uint32_t c)
{
	(void) command, (void) a, (void) b, (void) c;
	return 0;
}

void screen_test_shutdown (uint32_t reboot)
{
	shutdowns++;
	shutdown_type = reboot;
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

void draw_crash_screen (const Canvas *canvas, const Fonts *fonts, const CrashReport *report)
{
	(void) canvas;
	(void) fonts;
	(void) report;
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

	puts ("POWER and EJECT after a crash: stored-log wait, logged and flagged presses, first press, pre-crash "
	      "events and ring wrap checks passed");
	return 0;
}
