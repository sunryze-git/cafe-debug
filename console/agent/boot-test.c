/* Run the boot worker with the real renderer and an MCP log that comes up late. */
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "mcp.h"

#undef kernel_command
#undef mcp_usleep
#define kernel_command test_command
#define mcp_usleep test_sleep
#define active_syslog() current
static const SyslogRing *current;
static uint32_t test_command (uint32_t command, uint32_t address, uint32_t y, uint32_t context);
static void test_sleep (uint32_t us);
#include "screen.c"

uint32_t boot_pixels[1280];
static char data[] = "00;00;00;123: MCP: early log\r";
static SyslogRing first = { sizeof data - 1, 0, sizeof data, data };
static char later[] = "00;00;00;456: MCP: later log\r";
static SyslogRing second = { sizeof later - 1, 0, sizeof later, later };
static unsigned sleeps, lines, stop_at, checks;
static uint32_t heads;
static int saw_time, saw_source, saw_message;

static void test_sleep (uint32_t us)
{
	assert (us == 50000);
	sleeps++;
	if (sleeps == 1)
		current = &first;
	if (sleeps == 3)
		current = &second; /* Same cursor, different ring */
}

static uint32_t test_command (uint32_t command, uint32_t address, uint32_t y, uint32_t context)
{
	/* In particular, fail on any attempt to probe display registers. */
	assert (command == KERNEL_BOOT_LINE && !context);
	if (!address) {
		checks++;
		return sleeps < 4 ? heads : 0;
	}
	assert (lines < stop_at);
	unsigned line = lines % 1200;
	assert (address == (line < 720 ? 0x17500000 : 0x178c0000));
	assert (y == (line < 720 ? 719 - line : 1199 - line));
	for (unsigned x = 0; x < (line < 720 ? 1280u : 854u); x++) {
		saw_time |= boot_pixels[x] == 0x7c96a8ff;
		saw_source |= boot_pixels[x] == 0x72d8d2ff;
		saw_message |= boot_pixels[x] == 0xc9d1d4ff;
	}
	return ++lines != stop_at;
}

int main (void)
{
	boot_log (0);
	assert (checks == 1 && !lines && !sleeps);
	heads = 3;
	stop_at = 2401;
	boot_log (0);
	assert (sleeps == 4 && checks == 6 && lines == 2400);
	assert (saw_time && saw_source && saw_message);

	/* Lose the buffers in the middle of a frame. The next line must not be submitted. */
	lines = sleeps = checks = 0;
	stop_at = 17;
	boot_log (0);
	assert (lines == 17 && checks == 1 && !sleeps);
	puts ("boot log: late ring, idle frame, ring change, both screens and mid-frame stop passed");
	return 0;
}
