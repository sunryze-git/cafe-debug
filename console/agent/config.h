/* The agent's settings from agent.cfg on the SD card. A missing file or key keeps the default, on. */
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
	/* Draw the system log over root's splash during title switches */
	CONFIG_TITLE_SWITCH_LOG = 4,
};

/* The features turned off. It lives in .bss, which run() zeroes, so everything starts on. */
extern volatile uint32_t config_disabled;

static inline int config_enabled (uint32_t feature)
{
	return !(config_disabled & feature);
}

/* Applies each "key = on|off" line of text to disabled, a set of CONFIG_ features. Lines starting with
 * # or ; are comments, and unknown keys or values are skipped. */
uint32_t config_parse (const char *text, uint32_t length, uint32_t disabled);

/* Reads agent.cfg into config_disabled once, at boot */
void config_load (void);
