/* The GamePad input a client asked for, merged into what VPADRead returns. Free of Cafe OS calls, so
 * input-test.c runs it on the PC. */
#pragma once
#include <stdbool.h>
#include <stdint.h>

#include <vpad/input.h>

#define INPUT_MAX_STEPS 256
#define INPUT_MIN_STEP_MS 20
#define INPUT_MAX_TOTAL_MS 60000
#define INPUT_STEP_SIZE 24
/* GamePad pixels, the unit of a step's touch position */
#define INPUT_TOUCH_WIDTH 854
#define INPUT_TOUCH_HEIGHT 480

typedef struct {
	uint32_t duration_ms;
	uint32_t buttons;
	VPADVec2D left, right;
	bool touched;
	uint16_t touch_x, touch_y;
} InputStep;

typedef struct {
	InputStep steps[INPUT_MAX_STEPS];
	uint32_t count, index;
	bool active;
	/* The current step has reached the program at least once */
	bool delivered;
	uint64_t step_start_ms, last_read_ms;
	/* The buttons the last sample had from here, which a program must see released */
	uint32_t held;
	uint32_t samples;
} InputState;

/* The line from GamePad pixels to the digitizer's own units, for one axis */
typedef struct {
	float scale, offset;
} TouchAxis;

/* Reads count steps of the wire format of docs/protocol.md; false when one is out of range */
bool input_parse (const uint8_t *payload, uint32_t count, InputStep *steps);

/* The line through two points the console calibrated; false when they do not define one */
bool touch_axis_fit (float raw_a, float pixel_a, float raw_b, float pixel_b, TouchAxis *axis);
uint16_t touch_axis_raw (const TouchAxis *axis, uint32_t pixel);

/* Starts the count steps already in state->steps */
void input_start (InputState *state, uint32_t count, uint64_t now_ms);
/* Ends the sequence; the next sample releases what it held */
void input_stop (InputState *state);
/* Whether the next sample needs a change, so one must be made up if the GamePad gives none */
bool input_pending (const InputState *state);
/* A sample of a GamePad nobody touches */
void input_blank (VPADStatus *sample);
/* Merges the input into count samples, the newest first as VPADRead returns them */
void input_apply (InputState *state, uint64_t now_ms, VPADStatus *samples, uint32_t count);
