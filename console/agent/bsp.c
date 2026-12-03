#include "bsp.h"
#include "mcp.h"
#include "shared.h"

#define BSP_DEVICE "/dev/bsp"
#define BSP_GET_DEFAULT 4
#define BSP_READ_ATTRIBUTE 5
#define BSP_WRITE_ATTRIBUTE 6
#define BSP_INPUT_SIZE 0x48
#define BSP_OUTPUT_OFFSET 0x80
#define BSP_BUFFER_CAPACITY 0x140

typedef struct {
	const char *entity;
	const char *attribute;
	uint32_t instance;
	uint32_t size;
	uint32_t command;
} Attribute;

/* Sizes and operations follow the captured BSP descriptor tables and bsp-policy.md. */
static const Attribute attributes[] = {
	{ "Sys", "BoardRevision", 0, 2, BSP_READ_ATTRIBUTE },
	{ "Sys", "ASICRevision", 0, 8, BSP_READ_ATTRIBUTE },
	{ "Sys", "devicePresence", 0, 4, BSP_READ_ATTRIBUTE },
	{ "Sys", "powerMode", 0, 4, BSP_READ_ATTRIBUTE },
	{ "Sys", "iopClock", 0, 8, BSP_READ_ATTRIBUTE },
	{ "Sys", "cpuUtil", 0, 4, BSP_READ_ATTRIBUTE },
	{ "SMC", "ProgramRevision", 0, 1, BSP_READ_ATTRIBUTE },
	{ "SMC", "NotificationLED", 0, 1, BSP_READ_ATTRIBUTE },
	{ "RTC", "RTC_REVISION", 0, 4, BSP_READ_ATTRIBUTE },
	{ "RTC", "RTC_COUNTER", 0, 4, BSP_READ_ATTRIBUTE },
	{ "RTC", "LOW_BATT", 0, 4, BSP_READ_ATTRIBUTE },
	{ "PPC", "Summary", 0, 16, BSP_GET_DEFAULT },
	{ "PPC", "CoreProperties", 0, 21, BSP_GET_DEFAULT },
	{ "PPC", "CoreProperties", 1, 21, BSP_GET_DEFAULT },
	{ "PPC", "CoreProperties", 2, 21, BSP_GET_DEFAULT },
	{ "Sys", "osVer", 0, 148, BSP_READ_ATTRIBUTE },
	{ "Sys", "ClockInfo", 0, 8, BSP_READ_ATTRIBUTE },
	{ "GPIO", "FanSpeed", 0, 4, BSP_READ_ATTRIBUTE },
	{ "GPIO", "FanPower", 0, 4, BSP_READ_ATTRIBUTE },
	{ "SMC", "PowerFailureState", 0, 1, BSP_READ_ATTRIBUTE },
	{ "RTC", "RTC_SRAM", 0, 64, BSP_READ_ATTRIBUTE },
	{ "SMC", "SystemError", 0, 8, BSP_READ_ATTRIBUTE },
	{ "CCRH", "Summary", 0, 4, BSP_GET_DEFAULT },
	{ "RTC", "ONTMR_SET", 0, 4, BSP_READ_ATTRIBUTE },
	{ "RTC", "ONTMR_EN", 0, 4, BSP_READ_ATTRIBUTE },
	{ "RTC", "PONTMR_DTCT", 0, 4, BSP_READ_ATTRIBUTE },
	{ "RTC", "OFFTMR_SET", 0, 4, BSP_READ_ATTRIBUTE },
	{ "RTC", "OFFTMR_EN", 0, 4, BSP_READ_ATTRIBUTE },
	{ "ddrperf", "ctr_val", 0, 64, BSP_READ_ATTRIBUTE },
};

static void put_word (uint8_t *bytes, uint32_t word)
{
	bytes[0] = word >> 24;
	bytes[1] = word >> 16;
	bytes[2] = word >> 8;
	bytes[3] = word;
}

static void put_name (uint8_t *bytes, const char *name)
{
	for (uint32_t i = 0; name[i]; i++)
		bytes[i] = name[i];
}

static uint8_t *new_request (const Attribute *attribute)
{
	uint8_t *buffer = shared_alloc (BSP_BUFFER_CAPACITY);
	if (!buffer)
		return 0;
	for (uint32_t i = 0; i < BSP_BUFFER_CAPACITY; i++)
		buffer[i] = 0;
	put_name (buffer, attribute->entity);
	put_word (buffer + 0x20, attribute->instance);
	put_name (buffer + 0x24, attribute->attribute);
	put_word (buffer + 0x44, attribute->size);
	return buffer;
}

static int submit (const Attribute *attribute, const uint8_t *input, uint32_t input_size,
		   uint8_t *output, uint32_t output_size)
{
	int device = open_device (BSP_DEVICE, 0);
	if (device < 0)
		return device;
	int result = ioctl (device, attribute->command, input, input_size, output, output_size);
	close_device (device);
	return result;
}

static int read_attribute (const Attribute *attribute, uint8_t *out)
{
	uint8_t *buffer = new_request (attribute);
	if (!buffer)
		return -1;
	int result = submit (attribute, buffer, BSP_INPUT_SIZE, buffer + BSP_OUTPUT_OFFSET, attribute->size);
	if (!result)
		for (uint32_t i = 0; i < attribute->size; i++)
			out[i] = buffer[BSP_OUTPUT_OFFSET + i];
	shared_free (buffer);
	return result;
}

static int write_word (const Attribute *attribute, uint32_t value)
{
	uint8_t *buffer = new_request (attribute);
	if (!buffer)
		return -1;
	put_word (buffer + BSP_INPUT_SIZE, value);
	int result = submit (attribute, buffer, BSP_INPUT_SIZE + 4, 0, 0);
	shared_free (buffer);
	return result;
}

int bsp_read (uint32_t id, uint8_t *out, uint32_t *length)
{
	if (!id || id > sizeof attributes / sizeof attributes[0] || !out || !length)
		return BSP_READ_REFUSED;
	int result = read_attribute (&attributes[id - 1], out);
	if (!result)
		*length = attributes[id - 1].size;
	return result;
}

/* Not in the table above, so that the PC cannot take MCP's events */
static const Attribute system_events = { "SMC", "SystemEventFlag", 0, 1, BSP_READ_ATTRIBUTE };

int bsp_read_system_events (uint8_t *flags)
{
	return read_attribute (&system_events, flags);
}

/* Sequenced by IOS-BSP per board revision through GPIO CCRIO3 and CCRIO12 (wiiubrew /dev/bsp/CCRH).
 * Mode 2, which puts the DRH in firmware-update mode, is never sent. */
static const Attribute drh_reset = { "CCRH", "Reset", 0, 4, BSP_WRITE_ATTRIBUTE };

int bsp_reset_drh (uint32_t mode)
{
	if (mode != BSP_DRH_RELEASE && mode != BSP_DRH_HOLD && mode != BSP_DRH_RESET)
		return BSP_WRITE_REFUSED;
	return write_word (&drh_reset, mode);
}

static const Attribute fan_mode = { "GPIO", "FanSpeed", 0, 4, BSP_WRITE_ATTRIBUTE };

int bsp_set_fan_mode (uint32_t mode)
{
	if (mode > 1)
		return BSP_WRITE_REFUSED;
	return write_word (&fan_mode, mode);
}
