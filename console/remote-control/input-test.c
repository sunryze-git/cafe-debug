/* Host test of src/input.c. Needs wut's headers: -idirafter "$DEVKITPRO/wut/include" */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "src/input.c"

#define CHECK(condition) \
	do { \
		if (!(condition)) { \
			fprintf (stderr, "%s:%d: %s\n", __FILE__, __LINE__, #condition); \
			exit (1); \
		} \
	} while (0)

static InputState state;
static VPADStatus sample;

static void put_step (uint8_t *out, uint32_t duration, uint32_t buttons, int16_t left_x, uint32_t touch_x, uint32_t touched)
{
	memset (out, 0, INPUT_STEP_SIZE);
	put_u32 (out, duration);
	put_u32 (out + 4, buttons);
	out[8] = (uint16_t) left_x >> 8;
	out[9] = left_x;
	out[16] = touch_x >> 8;
	out[17] = touch_x;
	put_u32 (out + 20, touched);
}

/* One read of a GamePad on which only real is held, pressed in this sample if real_trigger */
static void read_pad (uint64_t now, uint32_t real, uint32_t real_trigger)
{
	input_blank (&sample);
	sample.hold = real;
	sample.trigger = real_trigger;
	input_apply (&state, now, &sample, 1);
}

static void test_parse (void)
{
	uint8_t wire[2 * INPUT_STEP_SIZE];
	InputStep steps[2];
	put_step (wire, 100, VPAD_BUTTON_A, -STICK_MAX, 853, 1);
	put_step (wire + INPUT_STEP_SIZE, 20, 0, 0, 0, 0);
	CHECK (input_parse (wire, 2, steps));
	CHECK (steps[0].duration_ms == 100 && steps[0].buttons == VPAD_BUTTON_A);
	CHECK (steps[0].left.x == -1 && steps[0].touched && steps[0].touch_x == 853);
	CHECK (!steps[1].touched);

	CHECK (!input_parse (wire, 0, steps));
	CHECK (!input_parse (wire, INPUT_MAX_STEPS + 1, steps));
	put_step (wire, INPUT_MIN_STEP_MS - 1, 0, 0, 0, 0);
	CHECK (!input_parse (wire, 1, steps));
	put_step (wire, 100, VPAD_BUTTON_SYNC, 0, 0, 0);
	CHECK (!input_parse (wire, 1, steps));
	put_step (wire, 100, 0, INT16_MIN, 0, 0);
	CHECK (!input_parse (wire, 1, steps));
	put_step (wire, 100, 0, 0, INPUT_TOUCH_WIDTH, 1);
	CHECK (!input_parse (wire, 1, steps));
	put_step (wire, 100, 0, 0, 0, 2);
	CHECK (!input_parse (wire, 1, steps));
	/* Each is allowed alone, but not their sum */
	put_step (wire, INPUT_MAX_TOTAL_MS, 0, 0, 0, 0);
	CHECK (input_parse (wire, 1, steps));
	CHECK (!input_parse (wire, 2, steps));
	put_step (wire + INPUT_STEP_SIZE, UINT32_MAX, 0, 0, 0, 0);
	CHECK (!input_parse (wire, 2, steps));
}

static void test_press_and_release (void)
{
	memset (&state, 0, sizeof state);
	state.steps[0] = (InputStep) { .duration_ms = 100, .buttons = VPAD_BUTTON_A };
	input_start (&state, 1, 1000);
	read_pad (1000, 0, 0);
	CHECK (sample.hold == VPAD_BUTTON_A && sample.trigger == VPAD_BUTTON_A && !sample.release);
	read_pad (1050, 0, 0);
	CHECK (sample.hold == VPAD_BUTTON_A && !sample.trigger && !sample.release);
	read_pad (1100, 0, 0);
	CHECK (!sample.hold && !sample.trigger && sample.release == VPAD_BUTTON_A);
	CHECK (!state.active && !input_pending (&state) && state.samples == 2);
	read_pad (1110, 0, 0);
	CHECK (!sample.release);
}

/* A program that stops reading for longer than a step still gets every step */
static void test_slow_program (void)
{
	memset (&state, 0, sizeof state);
	state.steps[0] = (InputStep) { .duration_ms = 20, .buttons = VPAD_BUTTON_A };
	state.steps[1] = (InputStep) { .duration_ms = 20 };
	state.steps[2] = (InputStep) { .duration_ms = 20, .buttons = VPAD_BUTTON_A };
	input_start (&state, 3, 0);
	read_pad (500, 0, 0);
	CHECK (sample.trigger == VPAD_BUTTON_A);
	read_pad (1000, 0, 0);
	CHECK (sample.release == VPAD_BUTTON_A);
	read_pad (1500, 0, 0);
	CHECK (sample.trigger == VPAD_BUTTON_A && state.active);
	read_pad (2000, 0, 0);
	CHECK (sample.release == VPAD_BUTTON_A && !state.active);
}

static void test_real_buttons (void)
{
	memset (&state, 0, sizeof state);
	state.steps[0] = (InputStep) { .duration_ms = 100, .buttons = VPAD_BUTTON_A };
	input_start (&state, 1, 0);
	/* A is already held on the GamePad, so it is not pressed again, nor released with the step */
	read_pad (0, VPAD_BUTTON_A | VPAD_BUTTON_B, VPAD_BUTTON_B);
	CHECK (sample.hold == (VPAD_BUTTON_A | VPAD_BUTTON_B) && sample.trigger == VPAD_BUTTON_B);
	read_pad (100, VPAD_BUTTON_A, 0);
	CHECK (sample.hold == VPAD_BUTTON_A && !sample.trigger && !sample.release);
}

static void test_several_samples (void)
{
	VPADStatus samples[3];
	memset (&state, 0, sizeof state);
	memset (samples, 0, sizeof samples);
	state.steps[0] = (InputStep) { .duration_ms = 100, .buttons = VPAD_BUTTON_X };
	input_start (&state, 1, 0);
	input_apply (&state, 0, samples, 3);
	/* The newest comes first; only the oldest has the press */
	CHECK (samples[2].trigger == VPAD_BUTTON_X && !samples[1].trigger && !samples[0].trigger);
	CHECK (samples[0].hold == VPAD_BUTTON_X);
}

static void test_stop_releases (void)
{
	memset (&state, 0, sizeof state);
	state.steps[0] = (InputStep) { .duration_ms = 10000, .buttons = VPAD_BUTTON_B };
	input_start (&state, 1, 0);
	read_pad (0, 0, 0);
	input_stop (&state);
	CHECK (input_pending (&state));
	read_pad (10, 0, 0);
	CHECK (sample.release == VPAD_BUTTON_B && !sample.hold && !input_pending (&state));
}

static void test_stick_and_touch (void)
{
	memset (&state, 0, sizeof state);
	state.steps[0] = (InputStep) { .duration_ms = 100, .left = { 0, 1 }, .touched = true, .touch_x = 2000, .touch_y = 3000 };
	input_start (&state, 1, 0);
	input_blank (&sample);
	sample.rightStick.x = 0.25f;
	input_apply (&state, 0, &sample, 1);
	CHECK (sample.leftStick.y == 1 && sample.rightStick.x == 0.25f);
	CHECK (sample.hold == VPAD_STICK_L_EMULATION_UP);
	CHECK (sample.tpNormal.touched && sample.tpNormal.validity == VPAD_VALID);
	CHECK (sample.tpFiltered2.x == 2000 && sample.tpFiltered2.y == 3000);
	read_pad (100, 0, 0);
	CHECK (!sample.tpNormal.touched && sample.leftStick.y == 0);
}

static void test_touch_axis (void)
{
	TouchAxis axis;
	CHECK (!touch_axis_fit (1000, 0, 3000, 0, &axis));
	/* An axis whose raw values fall as pixels rise */
	CHECK (touch_axis_fit (1000, 400, 3000, 100, &axis));
	CHECK (touch_axis_raw (&axis, 400) == 1000 && touch_axis_raw (&axis, 100) == 3000);
	CHECK (touch_axis_raw (&axis, 250) == 2000);
	CHECK (touch_axis_raw (&axis, 5000) == 0);
}

int main (void)
{
	test_parse ();
	test_press_and_release ();
	test_slow_program ();
	test_real_buttons ();
	test_several_samples ();
	test_stop_releases ();
	test_stick_and_touch ();
	test_touch_axis ();
	puts ("input-test: ok");
	return 0;
}
