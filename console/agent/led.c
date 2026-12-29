#include "config.h"
#include "fault.h"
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
#define LED_BITS 0x3fu
#define STATUS_RETRY_US 1000
#define LED_READBACK_MISMATCH -1001

static const char ATTRIBUTE_NAME[] = "NotificationLED";

volatile int led_last_error;
volatile uint32_t led_state;
volatile uint32_t led_transitions;
volatile uint32_t led_value;

static volatile LedPulseStatus pulse_status;
static volatile uint32_t pulse_revision;
/* Written only by the server thread; tickets skip zero, so 0 asks for nothing. */
static volatile uint32_t pulse_restore_ticket;

static void publication_barrier (void)
{
	__asm__ volatile ("" ::: "memory");
}

/* Both threads share one ARM core. Publication has no IOS calls; readers yield if they preempt it. */
static void publish_pulse (const LedPulseStatus *status)
{
	uint32_t revision = pulse_revision;
	pulse_revision = revision + 1;
	publication_barrier ();
	pulse_status.ticket = status->ticket;
	pulse_status.state = status->state;
	pulse_status.error = status->error;
	pulse_status.color = status->color;
	pulse_status.original = status->original;
	pulse_status.duration_ms = status->duration_ms;
	publication_barrier ();
	pulse_revision = revision + 2;
}

void led_pulse_status (LedPulseStatus *status)
{
	for (;;) {
		uint32_t revision = pulse_revision;
		publication_barrier ();
		if (revision & 1) {
			mcp_usleep (STATUS_RETRY_US);
			continue;
		}
		status->ticket = pulse_status.ticket;
		status->state = pulse_status.state;
		status->error = pulse_status.error;
		status->color = pulse_status.color;
		status->original = pulse_status.original;
		status->duration_ms = pulse_status.duration_ms;
		publication_barrier ();
		if (revision == pulse_revision)
			return;
	}
}

int led_pulse (uint32_t color, uint32_t duration_ms, uint32_t *ticket)
{
	if (!ticket || (color & ~LED_BITS)
	    || (duration_ms && (duration_ms < 100 || duration_ms > 5000)))
		return LED_PULSE_INVALID;
	if (crash_number || led_state != LED_WAITING)
		return LED_PULSE_UNAVAILABLE;
	LedPulseStatus status;
	led_pulse_status (&status);
	if (status.state == LED_PULSE_QUEUED || status.state == LED_PULSE_ACTIVE)
		return LED_PULSE_BUSY;
	status.ticket++;
	if (!status.ticket)
		status.ticket = 1;
	status.state = LED_PULSE_QUEUED;
	status.error = 0;
	status.color = color;
	status.original = 0;
	status.duration_ms = duration_ms;
	publish_pulse (&status);
	if (crash_number || led_state != LED_WAITING) {
		led_pulse_status (&status);
		if (status.state == LED_PULSE_QUEUED) {
			status.state = LED_PULSE_CANCELLED;
			publish_pulse (&status);
		}
		return LED_PULSE_UNAVAILABLE;
	}
	*ticket = status.ticket;
	return 0;
}

int led_pulse_restore (uint32_t ticket)
{
	LedPulseStatus status;
	led_pulse_status (&status);
	if (status.ticket != ticket
	    || (status.state != LED_PULSE_QUEUED && status.state != LED_PULSE_ACTIVE))
		return LED_PULSE_INVALID;
	pulse_restore_ticket = ticket;
	return 0;
}

/* This thread also notices when the screen thread is stopped */
static void rest (uint32_t microseconds)
{
	fault_check_screen_thread ();
	mcp_usleep (microseconds);
}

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

/* The LED thread is also the screen watchdog. A stopped BSP worker might
 * never answer even a close or a preview's final restore. */
static int bsp_unavailable (void)
{
	return (fault_scan ().processes & (1 << PID_BSP)) != 0;
}

int led_open (Led *led)
{
	if (bsp_unavailable ())
		return LED_PULSE_UNAVAILABLE;
	led->device = -1;
	led->buffer = shared_alloc (BSP_BUFFER_CAPACITY);
	if (!led->buffer)
		return -1;
	for (unsigned attempt = 0; attempt < 10; attempt++) {
		if (attempt)
			rest (100000);
		if (bsp_unavailable ()) {
			led->device = LED_PULSE_UNAVAILABLE;
			break;
		}
		led->device = open_device (BSP_DEVICE, 0);
		if (led->device >= 0)
			break;
	}
	if (led->device < 0) {
		shared_free (led->buffer);
		led->buffer = 0;
		return led->device;
	}
	return 0;
}

int led_read (Led *led, uint8_t *value)
{
	if (bsp_unavailable ())
		return LED_PULSE_UNAVAILABLE;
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
	if (bsp_unavailable ())
		return LED_PULSE_UNAVAILABLE;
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
		if (!bsp_unavailable ())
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
		rest (ERROR_SLEEP_US);
}

static void pulse_failed (Led *led, LedPulseStatus *status, int error, int restore)
{
	led_state = LED_FAILED;
	status->state = LED_PULSE_FAILED;
	status->error = error;
	publish_pulse (status);
	stop_after_error (led, error, (uint8_t) status->original, restore);
}

static int restore_requested (const LedPulseStatus *status)
{
	return pulse_restore_ticket == status->ticket;
}

static void finish_pulse (Led *led, LedPulseStatus *status, uint32_t state)
{
	led_close (led);
	status->state = state;
	publish_pulse (status);
}

static void run_pulse (LedPulseStatus *status)
{
	Led led = { -1, 0 };
	if (crash_number) {
		finish_pulse (&led, status, LED_PULSE_CANCELLED);
		return;
	}
	if (restore_requested (status)) {
		finish_pulse (&led, status, LED_PULSE_RESTORED);
		return;
	}
	int result = led_open (&led);
	if (result)
		pulse_failed (&led, status, result, 0);
	uint8_t original;
	result = led_read (&led, &original);
	if (result)
		pulse_failed (&led, status, result, 0);
	status->original = original;
	led_value = original;
	if (crash_number) {
		finish_pulse (&led, status, LED_PULSE_CANCELLED);
		return;
	}
	status->state = LED_PULSE_ACTIVE;
	publish_pulse (status);
	if (crash_number || restore_requested (status)) {
		finish_pulse (&led, status, crash_number ? LED_PULSE_CANCELLED : LED_PULSE_RESTORED);
		return;
	}
	result = write_and_verify (&led, (uint8_t) status->color);
	if (result)
		pulse_failed (&led, status, result, 1);
	led_value = status->color;
	int hold = status->duration_ms == 0;
	uint32_t remaining = status->duration_ms * 1000;
	while ((hold || remaining) && !crash_number && !restore_requested (status)) {
		uint32_t delay = hold || remaining > POLL_US ? POLL_US : remaining;
		rest (delay);
		if (!hold)
			remaining -= delay;
	}
	result = write_and_verify (&led, original);
	if (result)
		pulse_failed (&led, status, result, 0);
	led_value = original;
	finish_pulse (&led, status, crash_number ? LED_PULSE_CANCELLED : LED_PULSE_RESTORED);
}

int led_run (void *argument)
{
	(void) argument;
	led_state = LED_WAITING;
	while (crash_number == 0) {
		LedPulseStatus status;
		led_pulse_status (&status);
		if (status.state == LED_PULSE_QUEUED)
			run_pulse (&status);
		else
			rest (POLL_US);
	}
	led_state = LED_STARTING;
	LedPulseStatus status;
	led_pulse_status (&status);
	if (status.state == LED_PULSE_QUEUED) {
		status.state = LED_PULSE_CANCELLED;
		publish_pulse (&status);
	}
	if (!config_enabled (CONFIG_CRASH_LED)) {
		led_state = LED_DISABLED;
		for (;;)
			rest (POLL_US);
	}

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
		rest (PHASE_US);
	}
}
