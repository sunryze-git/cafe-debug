/* Host test of the named-attribute request and crash-time LED error handling. */
#include <assert.h>
#include <setjmp.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "mcp.h"
#undef open_device
#undef close_device
#undef ioctl
#undef mcp_usleep
#define open_device led_test_open
#define close_device led_test_close
#define ioctl led_test_ioctl
#define mcp_usleep led_test_usleep

int led_test_open (const char *path, int mode);
int led_test_close (int device);
int led_test_ioctl (int device, uint32_t command, const void *input, uint32_t input_size,
	void *output, uint32_t output_size);
void led_test_usleep (uint32_t duration);

#include "server.h"
#include "shared.h"
#include "led.c"

volatile uint32_t crash_number;

static jmp_buf stopped;
static uint8_t registers[256];
static uint8_t writes[16];
static uint32_t write_count;
static uint32_t alloc_count;
static uint32_t free_count;
static uint32_t close_count;
static uint32_t phase_count;
static uint32_t read_count;
static int open_status;
static int read_status;
static int fail_read_at;
static int mismatch_read_at;
static int fail_write_at;
static int fail_restore;
static int in_crash_test;
static int in_manual_test, fail_allocation, crash_on_read, finish_publication;
static uint32_t pulse_sleeps, pulse_sleep_us, crash_after_pulse_sleep;

void *shared_alloc (uint32_t size)
{
	if (fail_allocation)
		return 0;
	void *memory = aligned_alloc (64, (size + 63) & ~63u);
	if (memory)
		alloc_count++;
	if (memory)
		memset (memory, 0, size);
	return memory;
}

void shared_free (void *memory)
{
	if (memory) {
		free_count++;
		free (memory);
	}
}

int led_test_open (const char *path, int mode)
{
	assert (strcmp (path, "/dev/bsp") == 0);
	assert (mode == 0);
	return open_status;
}

int led_test_close (int device)
{
	assert (device == 0);
	close_count++;
	return 0;
}

static void check_request (int device, uint32_t command, const uint8_t *input,
	uint32_t input_size)
{
	assert (device == 0);
	assert (command == BSP_READ_ATTRIBUTE || command == BSP_WRITE_ATTRIBUTE);
	assert (input_size == (command == BSP_READ_ATTRIBUTE ? BSP_INPUT_SIZE - 1 : BSP_INPUT_SIZE));
	assert (memcmp (input, "SMC", 3) == 0);
	assert (input[3] == 0);
	assert (input[0x20] == 0 && input[0x21] == 0 && input[0x22] == 0 && input[0x23] == 0);
	assert (memcmp (input + 0x24, "NotificationLED", 15) == 0);
	assert (input[0x33] == 0);
	assert (input[0x44] == 0 && input[0x45] == 0 && input[0x46] == 0 && input[0x47] == 1);
}

int led_test_ioctl (int device, uint32_t command, const void *input, uint32_t input_size,
	void *output, uint32_t output_size)
{
	const uint8_t *bytes = input;
	check_request (device, command, bytes, input_size);
	if (command == BSP_READ_ATTRIBUTE) {
		assert (output_size == 1);
		assert (((uintptr_t) output & 63) == 0);
		assert (output == (const void *) (bytes + BSP_OUTPUT_OFFSET));
		read_count++;
		if (read_count == (uint32_t) crash_on_read)
			crash_number = 1;
		*(uint8_t *) output = registers[0x44] ^ (read_count == (uint32_t) mismatch_read_at);
		if ((int) read_count == fail_read_at)
			return -88;
		return read_status;
	}
	assert (output == 0 && output_size == 0);
	assert (write_count < sizeof writes);
	writes[write_count] = bytes[BSP_ATTRIBUTE_VALUE_OFFSET];
	write_count++;
	if ((int) write_count == fail_write_at || (fail_restore && (int) write_count == fail_write_at + 1))
		return -77;
	registers[0x44] = bytes[BSP_ATTRIBUTE_VALUE_OFFSET];
	return 0;
}

void led_test_usleep (uint32_t duration)
{
	if (finish_publication && duration == STATUS_RETRY_US) {
		finish_publication = 0;
		pulse_revision++;
		return;
	}
	if (duration == ERROR_SLEEP_US)
		longjmp (stopped, 1);
	if (in_manual_test && led_state == LED_WAITING) {
		if (pulse_status.state == LED_PULSE_RESTORED)
			longjmp (stopped, 2);
		assert (pulse_status.state == LED_PULSE_ACTIVE);
		assert (duration > 0 && duration <= POLL_US);
		uint32_t ticket = 0x1234;
		assert (led_pulse (LED_RED, 100, &ticket) == LED_PULSE_BUSY);
		assert (ticket == 0x1234);
		pulse_sleeps++;
		pulse_sleep_us += duration;
		if (pulse_sleeps == crash_after_pulse_sleep)
			crash_number = 1;
		return;
	}
	if (in_crash_test && duration == POLL_US) {
		crash_number = 1;
		return;
	}
	assert (duration == PHASE_US);
	phase_count++;
}

static void reset (void)
{
	memset (registers, 0, sizeof registers);
	memset (writes, 0, sizeof writes);
	write_count = alloc_count = free_count = close_count = phase_count = read_count = 0;
	open_status = 0;
	read_status = fail_read_at = mismatch_read_at = fail_write_at = fail_restore = in_crash_test = 0;
	in_manual_test = fail_allocation = crash_on_read = finish_publication = 0;
	pulse_sleeps = pulse_sleep_us = crash_after_pulse_sleep = 0;
	LedPulseStatus idle = { 0 };
	pulse_revision = 0;
	publish_pulse (&idle);
	crash_number = 0;
	led_last_error = 0;
	led_state = LED_WAITING;
	led_transitions = 0;
	led_value = 0;
}

static LedPulseStatus status (void)
{
	LedPulseStatus value;
	led_pulse_status (&value);
	return value;
}

static void manual_checks (void)
{
	static const uint32_t colors[] = { LED_BLUE, LED_RED, LED_PURPLE };
	for (uint32_t i = 0; i < sizeof colors / sizeof colors[0]; i++) {
		reset ();
		registers[0x44] = 0xa5;
		uint32_t ticket = 77;
		assert (led_pulse (colors[i], 150, &ticket) == 0 && ticket == 1);
		LedPulseStatus queued = status ();
		assert (queued.state == LED_PULSE_QUEUED && queued.color == colors[i]);
		assert (queued.duration_ms == 150 && queued.error == 0);
		assert (led_pulse (LED_RED, 500, &ticket) == LED_PULSE_BUSY && ticket == 1);
		in_manual_test = 1;
		if (setjmp (stopped) == 0)
			led_run (0);
		LedPulseStatus done = status ();
		assert (done.ticket == 1 && done.state == LED_PULSE_RESTORED && done.error == 0);
		assert (done.color == colors[i] && done.original == 0xa5 && done.duration_ms == 150);
		assert (pulse_sleeps == 3 && pulse_sleep_us == 150000);
		assert (write_count == 2 && writes[0] == colors[i] && writes[1] == 0xa5);
		assert (led_state == LED_WAITING && led_transitions == 0 && led_value == 0xa5);
		assert (alloc_count == 1 && free_count == 1 && close_count == 1);
		assert (led_pulse (LED_RED, 100, &ticket) == 0 && ticket == 2);
	}

	reset ();
	uint32_t ticket = 77;
	assert (led_pulse (0, 100, &ticket) == LED_PULSE_INVALID);
	assert (led_pulse (0x3c, 100, &ticket) == LED_PULSE_INVALID);
	assert (led_pulse (LED_BLUE, 99, &ticket) == LED_PULSE_INVALID);
	assert (led_pulse (LED_BLUE, 5001, &ticket) == LED_PULSE_INVALID);
	assert (led_pulse (LED_BLUE, 100, 0) == LED_PULSE_INVALID);
	assert (ticket == 77 && status ().state == LED_PULSE_IDLE && alloc_count == 0);
	crash_number = 1;
	assert (led_pulse (LED_BLUE, 100, &ticket) == LED_PULSE_UNAVAILABLE);
	crash_number = 0;
	led_state = LED_FAILED;
	assert (led_pulse (LED_BLUE, 100, &ticket) == LED_PULSE_UNAVAILABLE);
	assert (ticket == 77 && status ().state == LED_PULSE_IDLE);

	reset ();
	pulse_status.ticket = 0xffffffffu;
	assert (led_pulse (LED_BLUE, 5000, &ticket) == 0 && ticket == 1);
	assert (status ().duration_ms == 5000);
	pulse_revision++;
	finish_publication = 1;
	LedPulseStatus stable = status ();
	assert (!finish_publication && stable.ticket == 1 && stable.state == LED_PULSE_QUEUED);

	reset ();
	assert (led_pulse (LED_BLUE, 100, &ticket) == 0);
	in_manual_test = fail_allocation = 1;
	if (setjmp (stopped) == 0)
		led_run (0);
	assert (status ().state == LED_PULSE_FAILED && status ().error == -1);
	assert (led_state == LED_FAILED && write_count == 0 && alloc_count == 0);
	assert (led_pulse (LED_RED, 100, &ticket) == LED_PULSE_UNAVAILABLE);

	reset ();
	assert (led_pulse (LED_BLUE, 100, &ticket) == 0);
	in_manual_test = 1;
	open_status = -9;
	if (setjmp (stopped) == 0)
		led_run (0);
	assert (status ().state == LED_PULSE_FAILED && status ().error == -9);
	assert (write_count == 0 && alloc_count == free_count && close_count == 0);

	reset ();
	assert (led_pulse (LED_BLUE, 100, &ticket) == 0);
	in_manual_test = 1;
	read_status = -12;
	if (setjmp (stopped) == 0)
		led_run (0);
	assert (status ().state == LED_PULSE_FAILED && status ().error == -12);
	assert (write_count == 0 && alloc_count == free_count && close_count == 1);

	for (volatile int failure = 0; failure < 4; failure++) {
		reset ();
		registers[0x44] = 0x66;
		assert (led_pulse (LED_BLUE, 100, &ticket) == 0);
		in_manual_test = 1;
		if (failure == 0) fail_write_at = 1;
		if (failure == 1) mismatch_read_at = 2;
		if (failure == 2) fail_read_at = 2;
		if (failure == 3) { fail_write_at = 1; fail_restore = 1; }
		if (setjmp (stopped) == 0)
			led_run (0);
		assert (status ().state == LED_PULSE_FAILED && status ().error != 0);
		assert (status ().original == 0x66 && status ().color == LED_BLUE);
		assert (write_count == 2 && writes[0] == LED_BLUE && writes[1] == 0x66);
		assert (led_state == LED_FAILED && led_transitions == 0);
		assert (alloc_count == free_count && close_count == 1);
	}

	reset ();
	registers[0x44] = 0x66;
	assert (led_pulse (LED_BLUE, 100, &ticket) == 0);
	in_manual_test = 1;
	fail_write_at = 2;
	if (setjmp (stopped) == 0)
		led_run (0);
	assert (status ().state == LED_PULSE_FAILED && status ().error == -77);
	assert (write_count == 2 && writes[1] == 0x66 && led_value == LED_BLUE);
	assert (alloc_count == free_count && close_count == 1);

	reset ();
	registers[0x44] = 0x66;
	assert (led_pulse (LED_RED, 5000, &ticket) == 0);
	in_manual_test = 1;
	crash_after_pulse_sleep = 1;
	fail_write_at = 4;
	if (setjmp (stopped) == 0)
		led_run (0);
	assert (status ().state == LED_PULSE_CANCELLED && status ().original == 0x66);
	assert (pulse_sleeps == 1 && pulse_sleep_us == POLL_US);
	assert (write_count == 5 && writes[0] == LED_RED && writes[1] == 0x66);
	assert (writes[2] == LED_BLUE && writes[3] == LED_RED && writes[4] == 0x66);
	assert (led_transitions == 1 && alloc_count == free_count && close_count == 2);

	reset ();
	registers[0x44] = 0x66;
	assert (led_pulse (LED_RED, 100, &ticket) == 0);
	crash_number = 1;
	fail_write_at = 1;
	if (setjmp (stopped) == 0)
		led_run (0);
	assert (status ().state == LED_PULSE_CANCELLED && write_count == 2);
	assert (writes[0] == LED_BLUE && writes[1] == 0x66);
	assert (alloc_count == free_count && close_count == 1);

	reset ();
	registers[0x44] = 0x66;
	assert (led_pulse (LED_RED, 100, &ticket) == 0);
	crash_on_read = 1;
	fail_write_at = 1;
	if (setjmp (stopped) == 0)
		led_run (0);
	assert (status ().state == LED_PULSE_CANCELLED && status ().original == 0x66);
	assert (write_count == 2 && writes[0] == LED_BLUE && writes[1] == 0x66);
	assert (alloc_count == free_count && close_count == 2);
}

int main (void)
{
	reset ();
	registers[0x44] = 0xa5;
	Led led = { -1, 0 };
	assert (led_open (&led) == 0);
	assert (led.device == 0);
	uint8_t value = 0;
	assert (led_read (&led, &value) == 0 && value == 0xa5);
	assert (led_write (&led, LED_BLUE) == 0);
	assert (led_write (&led, LED_RED) == 0);
	assert (registers[0x44] == LED_RED);
	assert (write_count == 2 && writes[0] == LED_BLUE && writes[1] == LED_RED);
	led_close (&led);
	assert (alloc_count == 1 && free_count == 1 && close_count == 1);

	reset ();
	open_status = -9;
	led.device = -1;
	assert (led_open (&led) == -9);
	assert (led.buffer == 0 && alloc_count == 1 && free_count == 1 && close_count == 0);

	reset ();
	read_status = -12;
	led.device = -1;
	assert (led_open (&led) == 0);
	assert (led_read (&led, &value) == -12);
	led_close (&led);
	assert (write_count == 0 && alloc_count == free_count && close_count == 1);

	reset ();
	registers[0x44] = 0xa5;
	fail_write_at = 2;
	in_crash_test = 1;
	if (setjmp (stopped) == 0)
		led_run (0);
	assert (led_last_error == -77);
	assert (write_count == 3);
	assert (writes[0] == LED_BLUE && writes[1] == LED_RED && writes[2] == 0xa5);
	assert (registers[0x44] == 0xa5);
	assert (led_state == LED_FAILED && led_transitions == 1 && led_value == 0xa5);
	assert (read_count == 3);
	assert (alloc_count == free_count && close_count == 1);

	reset ();
	registers[0x44] = 0x66;
	fail_write_at = 1;
	in_crash_test = 1;
	if (setjmp (stopped) == 0)
		led_run (0);
	assert (led_last_error == -77);
	assert (write_count == 2);
	assert (writes[0] == LED_BLUE && writes[1] == 0x66);
	assert (registers[0x44] == 0x66);
	assert (led_state == LED_FAILED && led_transitions == 0 && led_value == 0x66);
	assert (alloc_count == free_count && close_count == 1);

	reset ();
	registers[0x44] = 0x66;
	fail_write_at = 2;
	fail_restore = 1;
	in_crash_test = 1;
	if (setjmp (stopped) == 0)
		led_run (0);
	assert (led_last_error == -77);
	assert (write_count == 3);
	assert (writes[2] == 0x66);
	assert (registers[0x44] == LED_BLUE);
	assert (led_state == LED_FAILED && led_transitions == 1 && led_value == LED_BLUE);
	assert (alloc_count == free_count && close_count == 1);

	reset ();
	registers[0x44] = 0x66;
	mismatch_read_at = 2;
	in_crash_test = 1;
	if (setjmp (stopped) == 0)
		led_run (0);
	assert (led_last_error == -1001);
	assert (write_count == 2 && writes[1] == 0x66);
	assert (registers[0x44] == 0x66);
	assert (led_state == LED_FAILED && led_transitions == 0 && led_value == 0x66);
	assert (alloc_count == free_count && close_count == 1);

	reset ();
	registers[0x44] = 0x66;
	fail_read_at = 2;
	in_crash_test = 1;
	if (setjmp (stopped) == 0)
		led_run (0);
	assert (led_last_error == -88);
	assert (write_count == 2 && writes[1] == 0x66);
	assert (registers[0x44] == 0x66);
	assert (led_state == LED_FAILED && led_transitions == 0 && led_value == 0x66);
	assert (alloc_count == free_count && close_count == 1);

	manual_checks ();
	puts ("BSP NotificationLED protocol, timed pulse and recovery checks passed");
	return 0;
}
