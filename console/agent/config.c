#include "config.h"
#include "fsa.h"
#include "mcp.h"
#include "shared.h"

/* /dev/fsa may not answer yet early in boot */
#define OPEN_ATTEMPTS 30
#define OPEN_RETRY_US 1000000

volatile uint32_t config_changed;

static char lower (char c)
{
	return c >= 'A' && c <= 'Z' ? c - 'A' + 'a' : c;
}

static int is_space (char c)
{
	return c == ' ' || c == '\t' || c == '\r';
}

static int equals (const char *text, uint32_t length, const char *word)
{
	uint32_t i = 0;
	while (i < length && word[i] && lower (text[i]) == word[i])
		i++;
	return i == length && !word[i];
}

/* 1 for on, 0 for off, -1 for anything else */
static int switch_value (const char *text, uint32_t length)
{
	if (equals (text, length, "on") || equals (text, length, "true") || equals (text, length, "1"))
		return 1;
	if (equals (text, length, "off") || equals (text, length, "false") || equals (text, length, "0"))
		return 0;
	return -1;
}

static uint32_t parse_line (const char *line, uint32_t length, uint32_t changed)
{
	uint32_t start = 0;
	while (start < length && is_space (line[start]))
		start++;
	if (start == length || line[start] == '#' || line[start] == ';')
		return changed;
	uint32_t equal = start;
	while (equal < length && line[equal] != '=')
		equal++;
	if (equal == length)
		return changed;
	uint32_t key_end = equal;
	while (key_end > start && is_space (line[key_end - 1]))
		key_end--;
	uint32_t value = equal + 1;
	while (value < length && is_space (line[value]))
		value++;
	uint32_t end = length;
	while (end > value && is_space (line[end - 1]))
		end--;

	int on = switch_value (line + value, end - value);
	const char *key = line + start;
	uint32_t key_length = key_end - start;
	uint32_t feature = equals (key, key_length, "crash_handler")       ? CONFIG_CRASH_HANDLER
			   : equals (key, key_length, "crash_screen")      ? CONFIG_CRASH_SCREEN
			   : equals (key, key_length, "crash_led")         ? CONFIG_CRASH_LED
			   : equals (key, key_length, "iosu_fault_screen") ? CONFIG_IOSU_FAULT_SCREEN
			   : equals (key, key_length, "title_switch_log")  ? CONFIG_TITLE_SWITCH_LOG
									   : 0;
	if (!feature || on < 0)
		return changed;
	int by_default = !(feature & CONFIG_OFF_BY_DEFAULT);
	return on == by_default ? changed & ~feature : changed | feature;
}

uint32_t config_parse (const char *text, uint32_t length, uint32_t changed)
{
	uint32_t start = 0;
	while (start < length) {
		uint32_t end = start;
		while (end < length && text[end] != '\n')
			end++;
		changed = parse_line (text + start, end - start, changed);
		start = end + 1;
	}
	return changed;
}

/* A power loss between the two renames can leave the previous version at .bak. */
static int read_config (Fsa *fsa)
{
	int handle;
	int status = fsa_open_file (fsa, FSA_SD_VOLUME CONFIG_PATH, "r", &handle);
	if (status == FSA_NOT_FOUND)
		status = fsa_open_file (fsa, FSA_SD_VOLUME CONFIG_PATH ".bak", "r", &handle);
	if (status == FSA_NOT_FOUND)
		return 0;
	if (status)
		return status;
	/* Never take a truncated value at the size limit for a valid setting. */
	char *text = shared_alloc (CONFIG_MAX + 1);
	int length = text ? fsa_read_file (fsa, text, CONFIG_MAX + 1, handle) : -1;
	status = fsa_close_file (fsa, handle);
	if (!status && length > 0 && length <= CONFIG_MAX)
		config_changed = config_parse (text, (uint32_t) length, config_changed);
	if (text)
		shared_free (text);
	return length < 0 ? length : status;
}

void config_load (void)
{
	for (uint32_t attempt = 0; attempt < OPEN_ATTEMPTS; attempt++) {
		if (attempt)
			mcp_usleep (OPEN_RETRY_US);
		Fsa fsa;
		if (fsa_open (&fsa))
			continue;
		/* An already mounted SD card and an absent card can both fail Mount.
		 * Check the volume itself before treating a missing file as defaults. */
		fsa_mount_sd (&fsa);
		int directory;
		int status = fsa_open_directory (&fsa, FSA_SD_VOLUME, &directory);
		if (!status) {
			status = fsa_close_directory (&fsa, directory);
			if (!status)
				status = read_config (&fsa);
		}
		fsa_close (&fsa);
		if (!status)
			return;
	}
}
