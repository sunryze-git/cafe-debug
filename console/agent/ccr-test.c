/* Host checks of the GamePad requests: ioctl numbers, the nsysccr block layout, the PIN and cleanup. */
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "mcp.h"
#undef open_device
#undef close_device
#undef ioctlv
#define open_device ccr_test_open
#define close_device ccr_test_close
#define ioctlv ccr_test_ioctlv

int ccr_test_open (const char *path, int mode);
int ccr_test_close (int device);
int ccr_test_ioctlv (int device, uint32_t command, uint32_t inputs, uint32_t outputs, void *vectors);

#include "ccr.c"

static const uint8_t drh_mac[6] = { 0x18, 0x2a, 0x7b, 0x01, 0x02, 0xb1 };
static uint32_t commands[8], calls, opens, closes, allocations, frees;
static int open_result = 23;
static uint32_t fail_command;
static uint8_t wps_arguments[WPS_ARGUMENTS_SIZE];
static int freed_block_clear;

void *shared_alloc (uint32_t size)
{
	assert (size == BUFFER_SIZE);
	void *memory = aligned_alloc (SHARED_ALIGNMENT, (size + SHARED_ALIGNMENT - 1) & ~(SHARED_ALIGNMENT - 1));
	assert (memory);
	memset (memory, 0xa5, size);
	allocations++;
	return memory;
}

void shared_free (void *memory)
{
	assert (memory);
	frees++;
	freed_block_clear = 1;
	for (uint32_t i = 0; i < BLOCK_SIZE; i++)
		freed_block_clear &= !((uint8_t *) memory)[i];
	free (memory);
}

int ccr_test_open (const char *path, int mode)
{
	assert (!strcmp (path, "/dev/ccr_cdc") && mode == 0);
	opens++;
	return open_result;
}

int ccr_test_close (int device)
{
	assert (device == 23);
	closes++;
	return 0;
}

int ccr_test_ioctlv (int device, uint32_t command, uint32_t inputs, uint32_t outputs, void *vectors)
{
	Vector *vector = vectors;
	uint8_t *block = vector[0].pointer;
	uint32_t size = command == COMMAND_GET_WLAN_SETTINGS ? 0xc8 : 0x128;
	assert (device == 23 && inputs == 1 && calls < 8);
	assert ((uint8_t *) vectors == block + VECTORS_OFFSET && vector[0].length == size);
	assert (!((uintptr_t) block & 31));
	if (outputs)
		assert (outputs == 1 && vector[1].pointer == block && vector[1].length == size);
	assert (!block[DESTINATION_OFFSET] && !block[DESTINATION_OFFSET + 1] && !block[DESTINATION_OFFSET + 2]);
	assert (block[DESTINATION_OFFSET + 3] == DESTINATION_DRH);
	for (uint32_t i = PAYLOAD_OFFSET + WPS_ARGUMENTS_SIZE; i < BLOCK_SIZE; i++)
		assert (!block[i]);
	commands[calls++] = command;
	if (command == fail_command)
		return (int) 0xffee0081;
	uint8_t *payload = block + PAYLOAD_OFFSET;
	switch (command) {
	case COMMAND_GET_MAC_ADDRESS:
		assert (outputs == 1);
		payload[0] = DESTINATION_DRH;
		memcpy (payload + 1, drh_mac, 6);
		break;
	case COMMAND_WPS_START:
		assert (outputs == 0);
		memcpy (wps_arguments, payload, sizeof wps_arguments);
		break;
	case COMMAND_WPS_STOP:
		assert (outputs == 0);
		break;
	case COMMAND_WPS_STATUS:
		assert (outputs == 1);
		memcpy (payload, "\0\0\0\2", 4);
		break;
	case COMMAND_GET_MULTI_DRC:
		assert (outputs == 1);
		payload[0] = 1;
		break;
	case COMMAND_GET_WLAN_SETTINGS:
		assert (outputs == 1);
		for (uint32_t i = 0; i < DRC_WLAN_SETTINGS_SIZE + 1; i++)
			payload[i] = (uint8_t) (i + 1);
		break;
	default:
		assert (!"unexpected ccr command");
	}
	return 0;
}

static void reset (void)
{
	memset (commands, 0, sizeof commands);
	memset (wps_arguments, 0, sizeof wps_arguments);
	calls = opens = closes = allocations = frees = 0;
	open_result = 23;
	fail_command = 0;
}

static void check_cleanup (uint32_t expected_calls)
{
	assert (calls == expected_calls && allocations == 1 && frees == 1 && opens == 1 && closes == 1);
}

int main (void)
{
	/* 0xb1 = 10 11 00 01: CCRSysGetPincode's digits 2, 3, 0, 1 */
	static const uint8_t slot1_arguments[WPS_ARGUMENTS_SIZE] = { 1, '2', '3', '0', '1', '5', '6', '7', '8', 0, 120, 3 };
	DrcPairCode code;
	reset ();
	assert (drc_pair_start (1, 120, &code) == 0);
	check_cleanup (2);
	assert (commands[0] == COMMAND_GET_MAC_ADDRESS && commands[1] == COMMAND_WPS_START);
	assert (code.code == 2301 && !memcmp (code.mac, drh_mac, 6));
	assert (!memcmp (wps_arguments, slot1_arguments, sizeof slot1_arguments));

	reset ();
	assert (drc_pair_start (0, 600, &code) == 0);
	assert (wps_arguments[WPS_SECONDS] == 2 && wps_arguments[WPS_SECONDS + 1] == 0x58);
	assert (wps_arguments[WPS_DESTINATION] == DESTINATION_DRC0);

	reset ();
	assert (drc_pair_start (2, 120, &code) == DRC_PAIR_REFUSED);
	assert (drc_pair_start (1, 0, &code) == DRC_PAIR_REFUSED);
	assert (drc_pair_start (1, DRC_PAIR_MAX_SECONDS + 1, &code) == DRC_PAIR_REFUSED);
	assert (drc_pair_start (1, 120, 0) == DRC_PAIR_REFUSED);
	assert (calls == 0 && allocations == 0 && opens == 0);

	/* No WPS start without the code */
	reset ();
	fail_command = COMMAND_GET_MAC_ADDRESS;
	assert (drc_pair_start (1, 120, &code) == (int) 0xffee0081);
	check_cleanup (1);

	reset ();
	open_result = -6;
	assert (drc_pair_start (1, 120, &code) == -6);
	assert (calls == 0 && allocations == 1 && frees == 1 && opens == 1 && closes == 0);

	reset ();
	assert (drc_pair_stop () == 0);
	check_cleanup (1);
	assert (commands[0] == COMMAND_WPS_STOP);

	uint32_t wps = 9, drcs = 9;
	reset ();
	assert (drc_pair_status (&wps, &drcs, &code) == 0);
	check_cleanup (3);
	assert (commands[0] == COMMAND_WPS_STATUS && commands[1] == COMMAND_GET_MULTI_DRC);
	assert (commands[2] == COMMAND_GET_MAC_ADDRESS);
	assert (wps == 2 && drcs == 1 && code.code == 2301);

	reset ();
	fail_command = COMMAND_GET_MULTI_DRC;
	assert (drc_pair_status (&wps, &drcs, &code) == (int) 0xffee0081);
	check_cleanup (2);

	uint8_t settings[DRC_WLAN_SETTINGS_SIZE + 1];
	reset ();
	memset (settings, 0, sizeof settings);
	assert (drc_wlan_settings (settings) == 0);
	check_cleanup (1);
	assert (commands[0] == COMMAND_GET_WLAN_SETTINGS);
	for (uint32_t i = 0; i < DRC_WLAN_SETTINGS_SIZE; i++)
		assert (settings[i] == i + 1);
	assert (!settings[DRC_WLAN_SETTINGS_SIZE] && freed_block_clear);

	reset ();
	fail_command = COMMAND_GET_WLAN_SETTINGS;
	assert (drc_wlan_settings (settings) == (int) 0xffee0081);
	check_cleanup (1);
	reset ();
	assert (drc_wlan_settings (0) == DRC_PAIR_REFUSED && calls == 0 && allocations == 0);
	puts ("GamePad request layout, PIN and cleanup checks passed");
	return 0;
}
