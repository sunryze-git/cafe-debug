#include "ccr.h"
#include "mcp.h"
#include "shared.h"

#define CCR_DEVICE "/dev/ccr_cdc"

/* nsysccr's request block. IOS-PAD checks for one input vector of the block's size (0xc8 bytes for
 * service 1, BLOCK_SIZE for service 2), plus an output vector of the same size when the request
 * returns data, each above 0x10000000 and 32-byte aligned. The reply overwrites the payload. */
#define BLOCK_SIZE 0x128
#define SERVICE_1_BLOCK_SIZE 0xc8
#define DESTINATION_OFFSET 0x14
#define PAYLOAD_OFFSET 0x18
#define VECTORS_OFFSET 0x140
#define BUFFER_SIZE (VECTORS_OFFSET + 2 * sizeof (Vector))

#define DESTINATION_DRH 1
#define DESTINATION_DRC0 2

/* ioctl numbers are service * 100 + method; IOS-PAD sends these to the DRH as 1/5, 2/1, 2/6, 2/7, 2/8,
 * 2/14 */
#define COMMAND_GET_WLAN_SETTINGS 105
#define COMMAND_GET_MAC_ADDRESS 201
#define COMMAND_WPS_START 206
#define COMMAND_WPS_STOP 207
#define COMMAND_WPS_STATUS 208
#define COMMAND_GET_MULTI_DRC 212

/* CCRCDCWpsArgs */
#define WPS_HAS_ARGUMENTS 0
#define WPS_PIN 1
#define WPS_SECONDS 9
#define WPS_DESTINATION 11
#define WPS_ARGUMENTS_SIZE 12

static int call (int device, uint32_t command, uint8_t *buffer, uint32_t outputs)
{
	Vector *vectors = (Vector *) (buffer + VECTORS_OFFSET);
	for (uint32_t i = 0; i < 2; i++) {
		vectors[i].pointer = buffer;
		vectors[i].length = command / 100 == 1 ? SERVICE_1_BLOCK_SIZE : BLOCK_SIZE;
	}
	return ioctlv (device, command, 1, outputs, vectors);
}

static void clear (uint8_t *buffer)
{
	for (uint32_t i = 0; i < BLOCK_SIZE; i++)
		buffer[i] = 0;
}

/* CCRSysGetPincode's digit: the four 2-bit fields of the last byte of the DRH's MAC, high bits first */
static uint32_t code_digit (const DrcPairCode *code, uint32_t index)
{
	return code->mac[5] >> (6 - 2 * index) & 3;
}

static int read_code (int device, uint8_t *buffer, DrcPairCode *code)
{
	clear (buffer);
	buffer[DESTINATION_OFFSET + 3] = DESTINATION_DRH;
	int result = call (device, COMMAND_GET_MAC_ADDRESS, buffer, 1);
	if (result)
		return result;
	for (uint32_t i = 0; i < 6; i++)
		code->mac[i] = buffer[PAYLOAD_OFFSET + 1 + i];
	code->code = 0;
	for (uint32_t i = 0; i < 4; i++)
		code->code = code->code * 10 + code_digit (code, i);
	return 0;
}

static void put_wps_arguments (uint8_t *arguments, const DrcPairCode *code, uint32_t slot, uint32_t seconds)
{
	static const char suffix[] = "5678";
	arguments[WPS_HAS_ARGUMENTS] = 1;
	for (uint32_t i = 0; i < 4; i++) {
		arguments[WPS_PIN + i] = '0' + code_digit (code, i);
		arguments[WPS_PIN + 4 + i] = suffix[i];
	}
	arguments[WPS_SECONDS] = seconds >> 8;
	arguments[WPS_SECONDS + 1] = seconds;
	arguments[WPS_DESTINATION] = DESTINATION_DRC0 + slot;
}

/* Runs one of the functions below with a shared buffer and an open device */
static int with_device (int (*body) (int, uint8_t *, void *), void *context)
{
	uint8_t *buffer = shared_alloc (BUFFER_SIZE);
	if (!buffer)
		return -1;
	int device = open_device (CCR_DEVICE, 0);
	int result = device;
	if (device >= 0) {
		result = body (device, buffer, context);
		close_device (device);
	}
	shared_free (buffer);
	return result;
}

typedef struct {
	uint32_t slot, seconds;
	DrcPairCode *code;
} StartRequest;

static int start (int device, uint8_t *buffer, void *context)
{
	StartRequest *request = context;
	int result = read_code (device, buffer, request->code);
	if (result)
		return result;
	clear (buffer);
	buffer[DESTINATION_OFFSET + 3] = DESTINATION_DRH;
	put_wps_arguments (buffer + PAYLOAD_OFFSET, request->code, request->slot, request->seconds);
	return call (device, COMMAND_WPS_START, buffer, 0);
}

int drc_pair_start (uint32_t slot, uint32_t seconds, DrcPairCode *code)
{
	if (slot >= DRC_PAIR_SLOTS || !seconds || seconds > DRC_PAIR_MAX_SECONDS || !code)
		return DRC_PAIR_REFUSED;
	StartRequest request = { slot, seconds, code };
	return with_device (start, &request);
}

static int stop (int device, uint8_t *buffer, void *context)
{
	(void) context;
	clear (buffer);
	buffer[DESTINATION_OFFSET + 3] = DESTINATION_DRH;
	return call (device, COMMAND_WPS_STOP, buffer, 0);
}

int drc_pair_stop (void)
{
	return with_device (stop, 0);
}

typedef struct {
	uint32_t *wps, *drcs;
	DrcPairCode *code;
} StatusRequest;

static int status (int device, uint8_t *buffer, void *context)
{
	StatusRequest *request = context;
	const uint8_t *reply = buffer + PAYLOAD_OFFSET;
	clear (buffer);
	buffer[DESTINATION_OFFSET + 3] = DESTINATION_DRH;
	int result = call (device, COMMAND_WPS_STATUS, buffer, 1);
	if (result)
		return result;
	*request->wps = (uint32_t) reply[0] << 24 | (uint32_t) reply[1] << 16 | (uint32_t) reply[2] << 8 | reply[3];
	clear (buffer);
	buffer[DESTINATION_OFFSET + 3] = DESTINATION_DRH;
	result = call (device, COMMAND_GET_MULTI_DRC, buffer, 1);
	if (result)
		return result;
	*request->drcs = reply[0];
	return read_code (device, buffer, request->code);
}

int drc_pair_status (uint32_t *wps, uint32_t *drcs, DrcPairCode *code)
{
	if (!wps || !drcs || !code)
		return DRC_PAIR_REFUSED;
	StatusRequest request = { wps, drcs, code };
	return with_device (status, &request);
}

static int wlan_settings (int device, uint8_t *buffer, void *context)
{
	uint8_t *settings = context;
	clear (buffer);
	buffer[DESTINATION_OFFSET + 3] = DESTINATION_DRH;
	int result = call (device, COMMAND_GET_WLAN_SETTINGS, buffer, 1);
	if (!result)
		for (uint32_t i = 0; i < DRC_WLAN_SETTINGS_SIZE; i++)
			settings[i] = buffer[PAYLOAD_OFFSET + i];
	/* The settings hold the network key; leave no copy in the shared heap */
	clear (buffer);
	return result;
}

int drc_wlan_settings (uint8_t *settings)
{
	if (!settings)
		return DRC_PAIR_REFUSED;
	return with_device (wlan_settings, settings);
}
