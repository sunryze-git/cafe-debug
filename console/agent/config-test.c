/* Host checks of agent.cfg: parsing, defaults for a missing file or key, the setting that is off by default, and the retries of /dev/fsa. */
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "mcp.h"
#undef mcp_usleep
#define mcp_usleep config_test_usleep
void config_test_usleep (uint32_t microseconds);

#include "config.c"

static int open_failures, opens, mounts, closes, frees, sleeps;
static const char *file, *backup;
static int late_sd;

void config_test_usleep (uint32_t microseconds)
{
	assert (microseconds == OPEN_RETRY_US);
	sleeps++;
}

int fsa_open (Fsa *fsa)
{
	(void) fsa;
	opens++;
	return opens <= open_failures ? -1 : 0;
}

void fsa_close (Fsa *fsa)
{
	(void) fsa;
	closes++;
}

int fsa_mount_sd (Fsa *fsa)
{
	(void) fsa;
	mounts++;
	return -1;
}

int fsa_open_directory (Fsa *fsa, const char *path, int *directory)
{
	(void) fsa;
	assert (!strcmp (path, FSA_SD_VOLUME));
	*directory = 9;
	return mounts <= late_sd ? FSA_NOT_FOUND : 0;
}

int fsa_close_directory (Fsa *fsa, int directory)
{
	(void) fsa;
	assert (directory == 9);
	return 0;
}

int fsa_open_file (Fsa *fsa, const char *path, const char *mode, int *handle)
{
	(void) fsa;
	if (!strcmp (path, FSA_SD_VOLUME CONFIG_PATH ".bak")) {
		assert (!file);
		file = backup;
	} else
		assert (!strcmp (path, "/vol/storage_iosu_homebrew/wiiu/cafe-debug/agent.cfg"));
	assert (!strcmp (mode, "r"));
	*handle = 7;
	return file ? 0 : -0x30017;
}

int fsa_read_file (Fsa *fsa, void *data, uint32_t length, int handle)
{
	(void) fsa;
	assert (handle == 7 && length == CONFIG_MAX + 1);
	uint32_t size = strlen (file);
	if (size > length)
		size = length;
	memcpy (data, file, size);
	return size;
}

int fsa_close_file (Fsa *fsa, int handle)
{
	(void) fsa;
	assert (handle == 7);
	return 0;
}

void *shared_alloc (uint32_t size)
{
	return calloc (1, size);
}

void shared_free (void *memory)
{
	frees++;
	free (memory);
}

static void load (const char *contents, int failures)
{
	config_changed = 0;
	open_failures = failures;
	opens = mounts = closes = frees = sleeps = 0;
	file = contents;
	config_load ();
}

static uint32_t parse (const char *text)
{
	return config_parse (text, strlen (text), 0);
}

int main (void)
{
	assert (parse ("crash_screen = off\ncrash_led=0\ntitle_switch_log = false\n")
		== (CONFIG_CRASH_SCREEN | CONFIG_CRASH_LED));
	assert (parse ("title_switch_log = on\n") == CONFIG_TITLE_SWITCH_LOG);

	assert (parse ("# comment\n; crash_screen = off\n\n  CRASH_LED\t=\tOFF \r\nunknown = off\n"
		       "title_switch_log = maybe\ncrash_screen off\n")
		== CONFIG_CRASH_LED);

	assert (parse ("crash_screen = off\ncrash_screen = on") == 0);
	const char *again = "crash_led = yes\ncrash_led = 1";
	assert (config_parse (again, strlen (again), CONFIG_CRASH_LED) == 0);
	assert (parse ("crash_screen = offx\ncrash_screens = off\n = off\n") == 0);

	assert (parse ("CRASH_HANDLER = False\r\ncrash_screen = on\n") == CONFIG_CRASH_HANDLER);
	assert (parse ("crash_handler = 0\ncrash_handler = true") == 0);
	assert (parse ("crash_handler = of\ncrash_handler = off!\ncrash_handler") == 0);
	static const char corrupt[] = "crash_handler=off\0garbage\ncrash_led=0";
	assert (config_parse (corrupt, sizeof corrupt - 1, 0) == CONFIG_CRASH_LED);

	/* iosu_fault_screen is off unless it is turned on */
	assert (!config_enabled (CONFIG_IOSU_FAULT_SCREEN) && config_enabled (CONFIG_CRASH_SCREEN));
	assert (parse ("iosu_fault_screen = off\niosu_fault_screen = yes\n") == 0);
	assert (parse ("iosu_fault_screen = on\niosu_fault_screen = off\n") == 0);
	load ("iosu_fault_screen = on\ncrash_led = off\n", 0);
	assert (config_enabled (CONFIG_IOSU_FAULT_SCREEN) && config_enabled (CONFIG_CRASH_SCREEN));
	assert (!config_enabled (CONFIG_CRASH_LED));
	assert (!config_enabled (CONFIG_TITLE_SWITCH_LOG));
	load ("title_switch_log = on\n", 0);
	assert (config_enabled (CONFIG_TITLE_SWITCH_LOG) && !config_enabled (CONFIG_IOSU_FAULT_SCREEN));
	load ("iosu_fault_screen = on\n", OPEN_ATTEMPTS);
	assert (!config_enabled (CONFIG_IOSU_FAULT_SCREEN));

	load (0, 0);
	assert (!config_enabled (CONFIG_IOSU_FAULT_SCREEN));
	assert (config_changed == 0 && opens == 1 && mounts == 1 && closes == 1 && frees == 0);

	assert (config_enabled (CONFIG_CRASH_HANDLER) && config_enabled (CONFIG_CRASH_LED)
		&& config_enabled (CONFIG_CRASH_SCREEN));
	load ("crash_handler = off\n", 0);
	assert (!config_enabled (CONFIG_CRASH_HANDLER) && config_enabled (CONFIG_CRASH_SCREEN));
	char large[CONFIG_MAX + 2];
	memset (large, ' ', sizeof large);
	strcpy (large + CONFIG_MAX - strlen ("crash_handler=off"), "crash_handler=offx");
	load (large, 0);
	assert (!config_changed);
	large[CONFIG_MAX] = 0;
	load (large, 0);
	assert (config_changed == CONFIG_CRASH_HANDLER);

	load ("crash_led = off\n", 3);
	assert (config_changed == CONFIG_CRASH_LED);
	assert (opens == 4 && sleeps == 3 && closes == 1 && frees == 1);

	load ("crash_screen = off\n", OPEN_ATTEMPTS);
	assert (config_changed == 0 && opens == OPEN_ATTEMPTS && mounts == 0 && closes == 0);

	late_sd = 4;
	load ("crash_led=off", 0);
	assert (opens == 5 && closes == 5 && sleeps == 4 && config_changed == CONFIG_CRASH_LED);
	late_sd = OPEN_ATTEMPTS;
	load ("crash_led=off", 0);
	assert (opens == OPEN_ATTEMPTS && closes == opens && !config_changed);
	late_sd = 0;
	backup = "crash_handler=off";
	load (0, 0);
	assert (config_changed == CONFIG_CRASH_HANDLER);
	load ("crash_screen=off", 0);
	assert (config_changed == CONFIG_CRASH_SCREEN);

	puts ("config: ok");
	return 0;
}
