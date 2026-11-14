/* Host checks of the agent's range policy and wire reply, without IOSU calls. */
#include <assert.h>
#include <stdio.h>
#include <string.h>

#include "server.c"

static uint8_t output[128];
static uint32_t used;
static int fail_send;
volatile int led_last_error;
volatile uint32_t led_state, led_transitions, led_value;

int net_send_all (int socket, const void *bytes, uint32_t length)
{
	assert (socket == 42);
	if (fail_send)
		return -1;
	assert (used + length <= sizeof output);
	memcpy (output + used, bytes, length);
	used += length;
	return 0;
}

int main (void)
{
	static const uint8_t expected[] = {
		0x57, 0x44, 1, 0x87, 0, 0, 0, 40,
		0, 0, 0, 3,
		0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0,
		0x14, 0, 0, 0, 0x1d, 0, 0, 0, 0, 0, 0, 1,
		0x50, 0, 0, 0, 0x90, 0, 0, 0, 0, 0, 0, 1,
	};
	assert (handle_memory_regions (42) == 0);
	assert (used == sizeof expected);
	assert (memcmp (output, expected, sizeof expected) == 0);
	fail_send = 1;
	assert (handle_memory_regions (42) == -1);
	fail_send = 0;
	used = 0;
	led_state = 2;
	led_last_error = -77;
	led_transitions = 3;
	led_value = 8;
	static const uint8_t expected_led[] = {
		0x57, 0x44, 1, 0x88, 0, 0, 0, 16,
		0, 0, 0, 2, 0xff, 0xff, 0xff, 0xb3,
		0, 0, 0, 3, 0, 0, 0, 8,
	};
	assert (handle_led_status (42) == 0);
	assert (used == sizeof expected_led);
	assert (memcmp (output, expected_led, sizeof expected_led) == 0);

	for (uint32_t i = 0; i < sizeof readable_ranges / sizeof readable_ranges[0]; i++) {
		const Range *range = &readable_ranges[i];
		assert (find_range (range->start, 0) == range);
		assert (find_range (range->start, range->end - range->start) == range);
		assert (find_range (range->end - 1, 1) == range);
		assert (!find_range (range->end - 1, 2));
		assert (!find_range (range->end, 0));
	}
	assert (!find_range (0xfffffff0, 0x20));
	assert (!find_range (0x10000000, 4));
	assert (!find_range (0x0d800000, 4));
	puts ("agent range policy and diagnostic wire replies passed");
	return 0;
}
