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

/* IOS-MCP thread entry: wait for a crash, then alternate blue/red until a BSP error or restart. */
int led_run (void *argument);
