/* Copies one finished frame of the TV or the GamePad out of the running program */
#pragma once
#include <stdbool.h>
#include <stdint.h>

enum {
	SCREEN_INDEX_TV = 0,
	SCREEN_INDEX_GAMEPAD = 1,
	SCREEN_COUNT = 2,
};

typedef struct {
	/* RGBA, 8 bits each */
	uint32_t *pixels;
	/* In pixels */
	uint32_t width, height, pitch;
	/* The values are linear light, which the display controller turns into sRGB */
	bool linear;
} Capture;

/* The frames each screen got since the program started */
extern volatile uint32_t capture_frames[SCREEN_COUNT];

/* Waits for the program's next frame on screen and returns a CAPTURE_ status; stop ends the wait */
uint32_t capture_take (uint32_t screen, uint32_t timeout_ms, const volatile bool *stop, Capture *capture);
void capture_free (Capture *capture);
/* Forgets what the last program set up */
void capture_reset (void);
