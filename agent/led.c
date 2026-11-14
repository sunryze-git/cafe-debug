#include "led.h"
#include "mcp.h"
#include "server.h"
#include "shared.h"

#define BSP_DEVICE "/dev/bsp"
#define BSP_READ_ATTRIBUTE 5
#define BSP_WRITE_ATTRIBUTE 6
#define BSP_INPUT_SIZE 0x49
#define BSP_INPUT_CAPACITY 0x80
#define BSP_BUFFER_CAPACITY 0xc0
#define BSP_OUTPUT_OFFSET 0x80
#define BSP_ATTRIBUTE_SIZE_OFFSET 0x44
#define BSP_ATTRIBUTE_VALUE_OFFSET 0x48
#define POLL_US 50000
#define PHASE_US 500000
#define ERROR_SLEEP_US 1000000

#define LED_BLUE 0x20
#define LED_RED 0x08
#define LED_READBACK_MISMATCH -1001

static const char ATTRIBUTE_NAME[] = "NotificationLED";

volatile int led_last_error;
volatile uint32_t led_state;
volatile uint32_t led_transitions;
volatile uint32_t led_value;

static void put_u32_be (uint8_t *bytes, uint32_t value)
{
	bytes[0] = value >> 24;
	bytes[1] = value >> 16;
	bytes[2] = value >> 8;
	bytes[3] = value;
}

static void clear_buffer (Led *led)
{
	for (uint32_t i = 0; i < BSP_BUFFER_CAPACITY; i++)
		led->buffer[i] = 0;
	led->buffer[BSP_ATTRIBUTE_SIZE_OFFSET + 3] = 1;
}

int led_open (Led *led)
{
	led->device = -1;
	led->buffer = shared_alloc (BSP_BUFFER_CAPACITY);
	if (!led->buffer)
		return -1;
	led->device = open_device (BSP_DEVICE, 0);
	if (led->device < 0) {
		shared_free (led->buffer);
		led->buffer = 0;
		return led->device;
	}
	return 0;
}

int led_read (Led *led, uint8_t *value)
{
	clear_buffer (led);
	led->buffer[0] = 'S';
	led->buffer[1] = 'M';
	led->buffer[2] = 'C';
	put_u32_be (led->buffer + 0x20, 0);
	for (uint32_t i = 0; i < sizeof ATTRIBUTE_NAME - 1; i++)
		led->buffer[0x24 + i] = ATTRIBUTE_NAME[i];
	int result = ioctl (led->device, BSP_READ_ATTRIBUTE, led->buffer, BSP_INPUT_SIZE - 1,
		led->buffer + BSP_OUTPUT_OFFSET, 1);
	if (result != 0)
		return result;
	*value = led->buffer[BSP_OUTPUT_OFFSET];
	return 0;
}

int led_write (Led *led, uint8_t value)
{
	clear_buffer (led);
	led->buffer[0] = 'S';
	led->buffer[1] = 'M';
	led->buffer[2] = 'C';
	put_u32_be (led->buffer + 0x20, 0);
	for (uint32_t i = 0; i < sizeof ATTRIBUTE_NAME - 1; i++)
		led->buffer[0x24 + i] = ATTRIBUTE_NAME[i];
	led->buffer[BSP_ATTRIBUTE_VALUE_OFFSET] = value;
	return ioctl (led->device, BSP_WRITE_ATTRIBUTE, led->buffer, BSP_INPUT_SIZE, 0, 0);
}

void led_close (Led *led)
{
	if (led->device >= 0) {
		close_device (led->device);
		led->device = -1;
	}
	if (led->buffer) {
		shared_free (led->buffer);
		led->buffer = 0;
	}
}

static int write_and_verify (Led *led, uint8_t expected)
{
	int result = led_write (led, expected);
	if (result)
		return result;
	uint8_t actual;
	result = led_read (led, &actual);
	if (result)
		return result;
	return actual == expected ? 0 : LED_READBACK_MISMATCH;
}

static void stop_after_error (Led *led, int error, uint8_t original, int restore)
{
	led_last_error = error;
	led_state = LED_FAILED;
	if (restore && write_and_verify (led, original) == 0)
		led_value = original;
	led_close (led);
	for (;;)
		mcp_usleep (ERROR_SLEEP_US);
}

int led_run (void *argument)
{
	(void) argument;
	led_state = LED_WAITING;
	while (crash_number == 0)
		mcp_usleep (POLL_US);
	led_state = LED_STARTING;

	Led led = { -1, 0 };
	int result = led_open (&led);
	if (result)
		stop_after_error (&led, result, 0, 0);
	uint8_t original;
	result = led_read (&led, &original);
	if (result)
		stop_after_error (&led, result, 0, 0);
	led_value = original;

	uint8_t value = LED_BLUE;
	for (;;) {
		result = write_and_verify (&led, value);
		if (result)
			stop_after_error (&led, result, original, 1);
		led_value = value;
		led_transitions++;
		led_state = LED_ALTERNATING;
		value = value == LED_BLUE ? LED_RED : LED_BLUE;
		mcp_usleep (PHASE_US);
	}
}
