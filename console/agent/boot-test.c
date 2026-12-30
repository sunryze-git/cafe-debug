/* Run the boot and title log workers with the real renderer and a log that grows as they draw. */
#include <assert.h>
#include <setjmp.h>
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

static int title_mode;
static void title_sleep (void);
static uint32_t title_command (uint32_t address, uint32_t value, uint32_t seen);

static void test_sleep (uint32_t us)
{
	if (title_mode) {
		assert (us == TITLE_POLL_US);
		title_sleep ();
		return;
	}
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
	if (title_mode) {
		assert (command == KERNEL_TITLE_LINE);
		return title_command (address, y, context);
	}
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

/* A small ring, so that every script wraps it */
static char title_data[1500];
static SyslogRing title_log_ring = { 1490, 0, sizeof title_data, title_data };
static const char *const *script;
static jmp_buf finished;
static uint32_t kernel_state, title_lines[2];
static const char *mid_frame;
static unsigned after_lines, grew;
static int expired, swap_ring, unsure;
static char other_data[sizeof title_data];
static SyslogRing other_ring = { 0, 0, sizeof other_data, other_data };

static void print (const char *text)
{
	for (; *text; text++) {
		title_data[title_log_ring.write_offset] = *text;
		title_log_ring.write_offset = (title_log_ring.write_offset + 1) % sizeof title_data;
	}
}

/* Each wait is followed by the script's next piece of log */
static void title_sleep (void)
{
	if (!*script)
		longjmp (finished, 1);
	print (*script++);
}

static uint32_t title_command (uint32_t address, uint32_t value, uint32_t seen)
{
	if (!address) {
		if (unsure && !--unsure)
			return kernel_state = 0, TITLE_UNSURE;
		if (expired)
			kernel_state = 0;
		else if (value != TITLE_ASK)
			kernel_state = value;
		return kernel_state;
	}
	assert (kernel_state);
	uint32_t display = address == 0x178c0000;
	assert (display || address == 0x17500000);
	assert (value < (display ? 480 : 720));
	if (mid_frame && title_lines[0] + title_lines[1] == after_lines) {
		print (mid_frame);
		mid_frame = 0;
		if (swap_ring) {
			other_ring.write_offset = title_log_ring.write_offset;
			current = &other_ring;
		}
	}
	if (seen != (uint32_t) (uintptr_t) (current->data + current->write_offset)) {
		grew++;
		return TITLE_LOG_GREW;
	}
	title_lines[display]++;
	return 1;
}

static void run_titles (const char *const *lines)
{
	title_mode = 1;
	script = lines;
	current = &title_log_ring;
	title_ring = 0;
	kernel_state = title_lines[0] = title_lines[1] = grew = 0;
	if (!setjmp (finished))
		title_log (0);
}

#define PREPARE "DIAG:Issued KiPrepareTitleAsync(0x000500101004E100)\n"
#define HOME_TO_ROOT "---PROCESS 5 LOST FOREGROUND---\n---PROCESS 1 GAIN FOREGROUND---\n"

static void title_changes (void)
{
	/* One frame, a second for new text, none for no text or once root has left */
	run_titles ((const char *[]) { "", PREPARE, HOME_TO_ROOT, "", "loading\n", "", "---PROCESS 1 LOST FOREGROUND---\n",
				       "DIAG: SetFG(7)\n", "more\n", 0 });
	assert (title_lines[0] == 2 * 720 && title_lines[1] == 2 * 480 && !kernel_state && !grew);
	/* HOME closing over a paused game draws nothing */
	run_titles ((const char *[]) { "", "---PROCESS 5 LOST FOREGROUND---\n---PROCESS 15 GAIN FOREGROUND---\n", "x\n", 0 });
	assert (!title_lines[0] && !title_lines[1]);
	/* Text that was there before the worker started says nothing about the screen now */
	run_titles ((const char *[]) { PREPARE HOME_TO_ROOT, "", 0 });
	assert (!title_lines[0]);
	/* A change that began and ended between two polls */
	run_titles ((const char *[]) { "", PREPARE HOME_TO_ROOT "---PROCESS 1 LOST FOREGROUND---\nDIAG: SetFG(7)\n", "", 0 });
	assert (!title_lines[0] && !kernel_state);
	/* The title comes in the middle of a frame: not one more line */
	mid_frame = "---PROCESS 1 LOST FOREGROUND---\nDIAG: SetFG(7)\n---PROCESS 15 GAIN FOREGROUND---\n";
	after_lines = 300;
	run_titles ((const char *[]) { "", PREPARE HOME_TO_ROOT, "", 0 });
	assert (title_lines[0] == 300 && !title_lines[1] && grew == 1 && !kernel_state);
	/* Ordinary text in the middle of a frame: the frame goes on, and the next one has it */
	mid_frame = "still loading\n";
	run_titles ((const char *[]) { "", PREPARE HOME_TO_ROOT, "", "", 0 });
	assert (title_lines[0] == 2 * 720 && title_lines[1] == 2 * 480 && grew == 1 && kernel_state == TITLE_OPEN);
	/* MCP changes rings in the middle of a frame, at the same place in the ring */
	mid_frame = "";
	swap_ring = 1;
	run_titles ((const char *[]) { "", PREPARE HOME_TO_ROOT, "", 0 });
	assert (title_lines[0] == 300 && !title_lines[1] && !kernel_state);
	swap_ring = 0;
	/* A stop line whose end is still missing */
	mid_frame = "DIAG: SetFG(7)";
	run_titles ((const char *[]) { "", PREPARE HOME_TO_ROOT, "", 0 });
	assert (title_lines[0] == 300 && !title_lines[1]);
	/* Nor does one start on half of the line that gives root the screen away */
	run_titles ((const char *[]) { "", PREPARE HOME_TO_ROOT "---PROCESS 1 LO", "", "ST FOREGROUND---\n", 0 });
	assert (!title_lines[0] && kernel_state == TITLE_CLOSED);
	/* What the kernel ends, because of MCP's holds or its time limit, is over for the worker too */
	expired = 1;
	run_titles ((const char *[]) { "", PREPARE HOME_TO_ROOT, "loading\n", 0 });
	assert (!title_lines[0] && !title.state);
	expired = 0;
	/* The kernel lost track, or saw the title's second hold, after each step of a handoff: the rest is worth nothing */
	for (int poll = 2; poll <= 5; poll++) {
		unsure = poll;
		run_titles ((const char *[]) { "", PREPARE, "---PROCESS 5 LOST FOREGROUND---\n", "---PROCESS 1 GAIN FOREGROUND---\n",
					       "", "", "", 0 });
		assert (!title.state && title_lines[0] == (poll == 5 ? 720 : 0));
	}
	/* The same in the middle of the first line */
	unsure = 2;
	run_titles ((const char *[]) { "", "DIAG:Issued KiPrepareTitleAsync(0x0005000010101234)", "\n" HOME_TO_ROOT, "", 0 });
	assert (!title.state && !title_lines[0]);
	puts ("title log: frames, HOME, stale text, short changes, ring swaps, unfinished lines, limits and mid-frame stop passed");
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
	title_changes ();
	return 0;
}
