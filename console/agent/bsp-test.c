/* Host checks of the fixed BSP read allowlist, the DRH reset and fan writes and the shared-buffer layout. */
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "mcp.h"
#undef open_device
#undef close_device
#undef ioctl
#define open_device bsp_test_open
#define close_device bsp_test_close
#define ioctl bsp_test_ioctl

int bsp_test_open (const char *path, int mode);
int bsp_test_close (int device);
int bsp_test_ioctl (int device, uint32_t command, const void *input, uint32_t input_size,
		    void *output, uint32_t output_size);

#include "bsp.c"

static const struct {
	const char *entity, *attribute;
	uint32_t instance, size, command;
} expected[] = {
	{ "Sys", "BoardRevision", 0, 2, 5 },
	{ "Sys", "ASICRevision", 0, 8, 5 },
	{ "Sys", "devicePresence", 0, 4, 5 },
	{ "Sys", "powerMode", 0, 4, 5 },
	{ "Sys", "iopClock", 0, 8, 5 },
	{ "Sys", "cpuUtil", 0, 4, 5 },
	{ "SMC", "ProgramRevision", 0, 1, 5 },
	{ "SMC", "NotificationLED", 0, 1, 5 },
	{ "RTC", "RTC_REVISION", 0, 4, 5 },
	{ "RTC", "RTC_COUNTER", 0, 4, 5 },
	{ "RTC", "LOW_BATT", 0, 4, 5 },
	{ "PPC", "Summary", 0, 16, 4 },
	{ "PPC", "CoreProperties", 0, 21, 4 },
	{ "PPC", "CoreProperties", 1, 21, 4 },
	{ "PPC", "CoreProperties", 2, 21, 4 },
	{ "Sys", "osVer", 0, 148, 5 },
	{ "Sys", "ClockInfo", 0, 8, 5 },
	{ "GPIO", "FanSpeed", 0, 4, 5 },
	{ "GPIO", "FanPower", 0, 4, 5 },
	{ "SMC", "PowerFailureState", 0, 1, 5 },
	{ "RTC", "RTC_SRAM", 0, 64, 5 },
	{ "SMC", "SystemError", 0, 8, 5 },
	{ "CCRH", "Summary", 0, 4, 4 },
	{ "RTC", "ONTMR_SET", 0, 4, 5 },
	{ "RTC", "ONTMR_EN", 0, 4, 5 },
	{ "RTC", "PONTMR_DTCT", 0, 4, 5 },
	{ "RTC", "OFFTMR_SET", 0, 4, 5 },
	{ "RTC", "OFFTMR_EN", 0, 4, 5 },
	{ "ddrperf", "ctr_val", 0, 64, 5 },
	/* bsp_read_system_events, outside the PC's allowlist */
	{ "SMC", "SystemEventFlag", 0, 1, 5 },
	/* bsp_reset_drh */
	{ "CCRH", "Reset", 0, 4, 6 },
	/* bsp_set_fan_mode */
	{ "GPIO", "FanSpeed", 0, 4, 6 },
};

static uint32_t current, written, allocations, frees, opens, closes, calls;
static int allocation_failure, open_result, ioctl_result;

void *shared_alloc (uint32_t size)
{
	assert (size == 0x140);
	if (allocation_failure)
		return 0;
	void *memory = aligned_alloc (64, size);
	assert (memory);
	memset (memory, 0xa5, size);
	allocations++;
	return memory;
}

void shared_free (void *memory)
{
	assert (memory);
	frees++;
	free (memory);
}

int bsp_test_open (const char *path, int mode)
{
	assert (strcmp (path, "/dev/bsp") == 0 && mode == 0);
	opens++;
	return open_result;
}

int bsp_test_close (int device)
{
	assert (device == 19);
	closes++;
	return 0;
}

int bsp_test_ioctl (int device, uint32_t command, const void *input, uint32_t input_size,
		    void *output, uint32_t output_size)
{
	assert (device == 19 && current >= 1 && current <= 32);
	uint8_t request[0x4c] = { 0 };
	memcpy (request, expected[current - 1].entity, strlen (expected[current - 1].entity));
	request[0x23] = expected[current - 1].instance;
	memcpy (request + 0x24, expected[current - 1].attribute, strlen (expected[current - 1].attribute));
	request[0x47] = expected[current - 1].size;
	assert (command == expected[current - 1].command);
	assert ((uintptr_t) input % 64 == 0);
	calls++;
	if (command == 6) {
		request[0x48] = written >> 24;
		request[0x49] = written >> 16;
		request[0x4a] = written >> 8;
		request[0x4b] = written;
		assert (input_size == 0x4c && memcmp (input, request, sizeof request) == 0);
		assert (!output && !output_size);
		return ioctl_result;
	}
	assert (input_size == 0x48 && memcmp (input, request, 0x48) == 0);
	assert (output_size == expected[current - 1].size);
	assert ((uintptr_t) output % 64 == 0);
	assert (output == (const uint8_t *) input + 0x80);
	for (uint32_t i = 0; i < output_size; i++)
		((uint8_t *) output)[i] = current + i;
	return ioctl_result;
}

static void reset (void)
{
	allocations = frees = opens = closes = calls = 0;
	allocation_failure = ioctl_result = 0;
	open_result = 19;
}

int main (void)
{
	uint8_t output[BSP_READ_MAX + 1];
	uint32_t length;
	for (current = 1; current <= 29; current++) {
		reset ();
		memset (output, 0xcc, sizeof output);
		length = 0xdeadbeef;
		assert (bsp_read (current, output, &length) == 0);
		assert (length == expected[current - 1].size);
		for (uint32_t i = 0; i < length; i++)
			assert (output[i] == (uint8_t) (current + i));
		assert (output[length] == 0xcc);
		assert (allocations == 1 && frees == 1 && opens == 1 && closes == 1 && calls == 1);
	}
	reset ();
	length = 77;
	assert (bsp_read (0, output, &length) == BSP_READ_REFUSED);
	assert (bsp_read (30, output, &length) == BSP_READ_REFUSED);
	assert (bsp_read (0xffffffffu, output, &length) == BSP_READ_REFUSED);
	assert (bsp_read (1, 0, &length) == BSP_READ_REFUSED);
	assert (bsp_read (1, output, 0) == BSP_READ_REFUSED);
	assert (length == 77 && allocations == 0 && opens == 0 && calls == 0);

	current = 1;
	allocation_failure = 1;
	assert (bsp_read (1, output, &length) == -1);
	assert (opens == 0 && frees == 0 && length == 77);
	reset ();
	open_result = -9;
	assert (bsp_read (1, output, &length) == -9);
	assert (allocations == 1 && frees == 1 && closes == 0 && calls == 0 && length == 77);
	for (int status = -7; status <= 7; status += 14) {
		reset ();
		ioctl_result = status;
		memset (output, 0xcc, sizeof output);
		assert (bsp_read (1, output, &length) == status);
		assert (output[0] == 0xcc && length == 77);
		assert (allocations == 1 && frees == 1 && closes == 1 && calls == 1);
	}
	reset ();
	current = 30;
	uint8_t events = 0xcc;
	assert (bsp_read_system_events (&events) == 0 && events == 30);
	assert (allocations == 1 && frees == 1 && opens == 1 && closes == 1 && calls == 1);
	reset ();
	ioctl_result = -5;
	events = 0xcc;
	assert (bsp_read_system_events (&events) == -5 && events == 0xcc);
	current = 31;
	static const uint32_t modes[] = { BSP_DRH_RELEASE, BSP_DRH_HOLD, BSP_DRH_RESET };
	for (uint32_t i = 0; i < sizeof modes / sizeof modes[0]; i++) {
		reset ();
		written = modes[i];
		assert (bsp_reset_drh (modes[i]) == 0);
		assert (allocations == 1 && frees == 1 && opens == 1 && closes == 1 && calls == 1);
	}
	static const uint32_t refused[] = { 0, 2, 5, 0xffffffffu };
	for (uint32_t i = 0; i < sizeof refused / sizeof refused[0]; i++) {
		reset ();
		assert (bsp_reset_drh (refused[i]) == BSP_WRITE_REFUSED);
		assert (allocations == 0 && opens == 0 && calls == 0);
	}
	reset ();
	written = BSP_DRH_RESET;
	ioctl_result = -5;
	assert (bsp_reset_drh (BSP_DRH_RESET) == -5);
	assert (allocations == 1 && frees == 1 && closes == 1 && calls == 1);
	reset ();
	open_result = -9;
	assert (bsp_reset_drh (BSP_DRH_RESET) == -9);
	assert (allocations == 1 && frees == 1 && closes == 0 && calls == 0);
	current = 32;
	for (uint32_t mode = 0; mode <= 1; mode++) {
		reset ();
		written = mode;
		assert (bsp_set_fan_mode (mode) == 0);
		assert (allocations == 1 && frees == 1 && opens == 1 && closes == 1 && calls == 1);
	}
	reset ();
	assert (bsp_set_fan_mode (2) == BSP_WRITE_REFUSED && bsp_set_fan_mode (0xffffffffu) == BSP_WRITE_REFUSED);
	assert (allocations == 0 && opens == 0 && calls == 0);
	puts ("BSP read allowlist, DRH reset and fan writes, request layout and error cleanup checks passed");
	return 0;
}
