/* The agent's settings from agent.cfg on the SD card. A missing file or key keeps the default. */
#pragma once
#include <stdint.h>

/* Relative to the SD card's root */
#define CONFIG_PATH "/wiiu/cafe-debug/agent.cfg"
#define CONFIG_MAX 1024

enum {
	/* Draw the crash screen on the TV and the GamePad after a crash */
	CONFIG_CRASH_SCREEN = 1,
	/* Alternate the notification LED blue and red after a crash */
	CONFIG_CRASH_LED = 2,
	/* Keep IOSU running after a fault or panic in one of its processes and draw it on the TV and the GamePad */
	CONFIG_IOSU_FAULT_SCREEN = 8,
	/* Keep IOSU running and capture the report after a PowerPC crash */
	CONFIG_CRASH_HANDLER = 16,
	/* Show the system log on the TV and the GamePad while one title replaces another */
	CONFIG_TITLE_SWITCH_LOG = 32,
};

/* Every other feature is on by default */
#define CONFIG_OFF_BY_DEFAULT (CONFIG_IOSU_FAULT_SCREEN | CONFIG_TITLE_SWITCH_LOG)

/* The features set against their default. It lives in .bss, which the kernel entry zeroes, so all start at it. */
extern volatile uint32_t config_changed;

static inline int config_enabled (uint32_t feature)
{
	return !(config_changed & feature) == !(CONFIG_OFF_BY_DEFAULT & feature);
}

/* Applies each "key = on|off" line of text to changed, a set of CONFIG_ features. Lines starting with
 * # or ; are comments, and unknown keys or values are skipped. */
uint32_t config_parse (const char *text, uint32_t length, uint32_t changed);

/* Reads agent.cfg into config_changed once, at boot */
void config_load (void);
