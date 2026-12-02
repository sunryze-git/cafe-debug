/* Crash-time NotificationLED control through IOS-BSP's named SMC attribute. */
#pragma once
#include <stdint.h>

typedef struct {
	int device;
	uint8_t *buffer;
} Led;

typedef enum {
	LED_WAITING = 0,
	LED_STARTING = 1,
	LED_ALTERNATING = 2,
	LED_FAILED = 3,
	/* crash_led is off in agent.cfg */
	LED_DISABLED = 4,
} LedState;

/* Last worker error; -1001 means an LED readback mismatch. */
extern volatile int led_last_error;
extern volatile uint32_t led_state;
extern volatile uint32_t led_transitions;
extern volatile uint32_t led_value;

int led_open (Led *led);
int led_read (Led *led, uint8_t *value);
int led_write (Led *led, uint8_t value);
void led_close (Led *led);

typedef enum {
	LED_PULSE_IDLE = 0,
	LED_PULSE_QUEUED = 1,
	LED_PULSE_ACTIVE = 2,
	LED_PULSE_RESTORED = 3,
	LED_PULSE_FAILED = 4,
	LED_PULSE_CANCELLED = 5,
} LedPulseState;

#define LED_PULSE_BUSY (-1003)
#define LED_PULSE_INVALID (-1004)
#define LED_PULSE_UNAVAILABLE (-1005)

typedef struct {
	uint32_t ticket;
	uint32_t state;
	int32_t error;
	uint32_t color;
	uint32_t original; /* Previous LED byte once the request has reached ACTIVE. */
	uint32_t duration_ms;
} LedPulseStatus;

/* One server producer queues a pulse of any LED bits (0x00..0x3f) for 100..5000 ms, or 0 to hold
   until restored. */
int led_pulse (uint32_t color, uint32_t duration_ms, uint32_t *ticket);
/* Asks the worker to restore the original byte of the queued or active pulse `ticket` early. */
int led_pulse_restore (uint32_t ticket);
void led_pulse_status (LedPulseStatus *status);

/* Sole LED writer: handles queued pulses, then crash alternation until a BSP error or restart. */
int led_run (void *argument);
