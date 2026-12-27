#include "input.h"

#include <string.h>

#include "wire.h"

#define ALLOWED_BUTTONS (VPAD_BUTTON_A | VPAD_BUTTON_B | VPAD_BUTTON_X | VPAD_BUTTON_Y | VPAD_BUTTON_LEFT | VPAD_BUTTON_RIGHT \
			 | VPAD_BUTTON_UP | VPAD_BUTTON_DOWN | VPAD_BUTTON_ZL | VPAD_BUTTON_ZR | VPAD_BUTTON_L | VPAD_BUTTON_R \
			 | VPAD_BUTTON_PLUS | VPAD_BUTTON_MINUS | VPAD_BUTTON_HOME | VPAD_BUTTON_STICK_L | VPAD_BUTTON_STICK_R \
			 | VPAD_BUTTON_TV)
#define STICK_MAX 32767
/* How far a stick goes before it also counts as a direction button */
#define STICK_BUTTON 0.5f

static bool parse_stick (const uint8_t *bytes, float *value)
{
	int16_t raw = (int16_t) get_u16 (bytes);
	*value = (float) raw / STICK_MAX;
	return raw >= -STICK_MAX;
}

bool input_parse (const uint8_t *payload, uint32_t count, InputStep *steps)
{
	if (count < 1 || count > INPUT_MAX_STEPS)
		return false;
	uint32_t total = 0;
	for (uint32_t i = 0; i < count; i++, payload += INPUT_STEP_SIZE) {
		InputStep *step = &steps[i];
		step->duration_ms = get_u32 (payload);
		step->buttons = get_u32 (payload + 4);
		step->touch_x = get_u16 (payload + 16);
		step->touch_y = get_u16 (payload + 18);
		uint32_t touched = get_u32 (payload + 20);
		step->touched = touched;
		if (step->duration_ms < INPUT_MIN_STEP_MS || step->duration_ms > INPUT_MAX_TOTAL_MS - total
		    || step->buttons & ~ALLOWED_BUTTONS || touched > 1 || step->touch_x >= INPUT_TOUCH_WIDTH
		    || step->touch_y >= INPUT_TOUCH_HEIGHT || !parse_stick (payload + 8, &step->left.x)
		    || !parse_stick (payload + 10, &step->left.y) || !parse_stick (payload + 12, &step->right.x)
		    || !parse_stick (payload + 14, &step->right.y))
			return false;
		total += step->duration_ms;
	}
	return true;
}

bool touch_axis_fit (float raw_a, float pixel_a, float raw_b, float pixel_b, TouchAxis *axis)
{
	if (pixel_a == pixel_b)
		return false;
	axis->scale = (raw_b - raw_a) / (pixel_b - pixel_a);
	axis->offset = raw_a - pixel_a * axis->scale;
	return true;
}

uint16_t touch_axis_raw (const TouchAxis *axis, uint32_t pixel)
{
	float raw = axis->offset + axis->scale * (float) pixel;
	return raw <= 0 ? 0 : raw >= UINT16_MAX ? UINT16_MAX
						: (uint16_t) (raw + 0.5f);
}

void input_start (InputState *state, uint32_t count, uint64_t now_ms)
{
	state->count = count;
	state->index = 0;
	state->delivered = false;
	state->step_start_ms = now_ms;
	state->last_read_ms = now_ms;
	state->samples = 0;
	state->active = true;
}

void input_stop (InputState *state)
{
	state->active = false;
}

bool input_pending (const InputState *state)
{
	return state->active || state->held;
}

void input_blank (VPADStatus *sample)
{
	memset (sample, 0, sizeof *sample);
	sample->tpNormal.validity = VPAD_INVALID_X | VPAD_INVALID_Y;
	sample->tpFiltered1 = sample->tpFiltered2 = sample->tpNormal;
}

/* A step ends once its time is over, but never before the program saw it */
static void advance (InputState *state, uint64_t now_ms)
{
	if (!state->active || !state->delivered)
		return;
	uint32_t duration = state->steps[state->index].duration_ms;
	if (now_ms - state->step_start_ms < duration)
		return;
	state->index++;
	state->delivered = false;
	state->step_start_ms = now_ms;
	if (state->index == state->count)
		state->active = false;
}

static uint32_t stick_buttons (const VPADVec2D *stick, uint32_t left, uint32_t right, uint32_t up, uint32_t down)
{
	return (stick->x < -STICK_BUTTON ? left : 0) | (stick->x > STICK_BUTTON ? right : 0)
	       | (stick->y > STICK_BUTTON ? up : 0) | (stick->y < -STICK_BUTTON ? down : 0);
}

static uint32_t step_buttons (const InputStep *step)
{
	return step->buttons
	       | stick_buttons (&step->left, VPAD_STICK_L_EMULATION_LEFT, VPAD_STICK_L_EMULATION_RIGHT,
				VPAD_STICK_L_EMULATION_UP, VPAD_STICK_L_EMULATION_DOWN)
	       | stick_buttons (&step->right, VPAD_STICK_R_EMULATION_LEFT, VPAD_STICK_R_EMULATION_RIGHT,
				VPAD_STICK_R_EMULATION_UP, VPAD_STICK_R_EMULATION_DOWN);
}

static void merge_buttons (VPADStatus *sample, uint32_t before, uint32_t now)
{
	uint32_t real = sample->hold;
	/* Held on the GamePad since before this sample */
	uint32_t real_before = (real & ~sample->trigger) | sample->release;
	sample->hold = real | now;
	sample->trigger = sample->hold & ~(real_before | before);
	sample->release = (real_before | before) & ~sample->hold;
}

static void merge_stick (VPADVec2D *stick, const VPADVec2D *wanted)
{
	if (wanted->x != 0 || wanted->y != 0)
		*stick = *wanted;
}

void input_apply (InputState *state, uint64_t now_ms, VPADStatus *samples, uint32_t count)
{
	if (!count)
		return;
	advance (state, now_ms);
	const InputStep *step = state->active ? &state->steps[state->index] : NULL;
	uint32_t buttons = step ? step_buttons (step) : 0;
	for (uint32_t i = count; i-- > 0;) {
		VPADStatus *sample = &samples[i];
		merge_buttons (sample, state->held, buttons);
		state->held = buttons;
		if (!step)
			continue;
		merge_stick (&sample->leftStick, &step->left);
		merge_stick (&sample->rightStick, &step->right);
		if (step->touched) {
			sample->tpNormal = (VPADTouchData) { step->touch_x, step->touch_y, 1, VPAD_VALID };
			sample->tpFiltered1 = sample->tpFiltered2 = sample->tpNormal;
		}
	}
	if (step) {
		state->delivered = true;
		state->last_read_ms = now_ms;
		state->samples += count;
	}
}
