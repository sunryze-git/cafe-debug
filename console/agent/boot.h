/* The two linear buffers minute uses for its own text, later Cafe OS's saved-frame slot A. Only the visible part of
 * each row is ours. */
#pragma once
#include <stdint.h>

typedef struct {
	uint32_t address, pitch, width, height;
} BootDisplay;

static const BootDisplay boot_displays[] = {
	{ 0x17500000, 1280, 1280, 720 },
	{ 0x178c0000, 896, 854, 480 },
};
#define BOOT_DISPLAYS (sizeof boot_displays / sizeof boot_displays[0])

extern uint32_t boot_pixels[1280];
int find_boot_displays (void);

/* What KERNEL_TITLE_LINE answers for a line it did not copy because the log has grown past what the caller read */
#define TITLE_LOG_GREW 2
