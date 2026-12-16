/* The frames of docs/protocol.md */
#pragma once
#include <stdint.h>

#define FRAME_MAGIC 0x5744
#define PROTOCOL_VERSION 1
#define HEADER_SIZE 8
#define MAX_PAYLOAD 0x10010
#define MAX_READ 0x10000
#define MAX_WRITE 64
/* A whole WriteSd frame stays within MAX_PAYLOAD */
#define MAX_SD_WRITE 0x8000
#define MAX_FIND_THREADS 256
#define MAX_THREAD_SCAN 0x04000000

enum {
	REQUEST_HELLO = 0x01,
	REQUEST_READ_MEMORY = 0x02,
	REQUEST_CRASH_REPORT = 0x03,
	REQUEST_RESTART = 0x04,
	REQUEST_LIST_SYSTEM_LOGS = 0x05,
	REQUEST_READ_SYSTEM_LOG = 0x06,
	REQUEST_MEMORY_REGIONS = 0x07,
	REQUEST_LED_STATUS = 0x08,
	REQUEST_LIST_SD = 0x09,
	REQUEST_READ_SD = 0x0a,
	REQUEST_READ_BSP = 0x0b,
	REQUEST_PULSE_LED = 0x0c,
	REQUEST_BSP_LED_STATUS = 0x0d,
	REQUEST_POWER_OFF = 0x0e,
	REQUEST_CPU_TIMES = 0x0f,
	REQUEST_RESTORE_LED = 0x10,
	REQUEST_WRITE_MEMORY = 0x11,
	REQUEST_FIND_THREADS = 0x12,
	REQUEST_WRITE_SD = 0x13,
	REQUEST_REMOVE_SD = 0x14,
	REQUEST_RENAME_SD = 0x15,
	REQUEST_MAKE_SD_DIRECTORY = 0x16,
	REQUEST_DISPLAY_TRACE = 0x17,
	REQUEST_RESET_DRH = 0x18,
	REQUEST_SET_FAN_MODE = 0x19,
	REQUEST_START_DRC_PAIRING = 0x1a,
	REQUEST_STOP_DRC_PAIRING = 0x1b,
	REQUEST_DRC_PAIRING_STATUS = 0x1c,
	REQUEST_DRC_WLAN_SETTINGS = 0x1d,
	REPLY_HELLO = 0x81,
	REPLY_READ_MEMORY = 0x82,
	REPLY_CRASH_REPORT = 0x83,
	REPLY_RESTART = 0x84,
	REPLY_LIST_SYSTEM_LOGS = 0x85,
	REPLY_READ_SYSTEM_LOG = 0x86,
	REPLY_MEMORY_REGIONS = 0x87,
	REPLY_LED_STATUS = 0x88,
	REPLY_LIST_SD = 0x89,
	REPLY_READ_SD = 0x8a,
	REPLY_READ_BSP = 0x8b,
	REPLY_PULSE_LED = 0x8c,
	REPLY_BSP_LED_STATUS = 0x8d,
	REPLY_POWERING_OFF = 0x8e,
	REPLY_CPU_TIMES = 0x8f,
	REPLY_RESTORE_LED = 0x90,
	REPLY_WRITE_MEMORY = 0x91,
	REPLY_FIND_THREADS = 0x92,
	REPLY_WRITE_SD = 0x93,
	REPLY_REMOVE_SD = 0x94,
	REPLY_RENAME_SD = 0x95,
	REPLY_MAKE_SD_DIRECTORY = 0x96,
	REPLY_DISPLAY_TRACE = 0x97,
	REPLY_RESET_DRH = 0x98,
	REPLY_SET_FAN_MODE = 0x99,
	REPLY_START_DRC_PAIRING = 0x9a,
	REPLY_STOP_DRC_PAIRING = 0x9b,
	REPLY_DRC_PAIRING_STATUS = 0x9c,
	REPLY_DRC_WLAN_SETTINGS = 0x9d,
	EVENT_CRASH = 0xc1,
	EVENT_ERROR = 0xff,
};

enum {
	READ_OK = 0,
	READ_REFUSED = 1,
};

/* Status of WriteMemory and FindThreads replies */
enum {
	ACCESS_OK = 0,
	ACCESS_REFUSED = 1,
};

/* The system log replies' other status words are the file system's, which are negative */
enum {
	LOG_OK = 0,
	LOG_REFUSED = 1,
};

/* Status of one core in a CpuTimes reply */
enum {
	CPU_OK = 0,
	CPU_NOT_FOUND = 1,
	CPU_UNREADABLE = 2,
	CPU_BAD_TAG = 3,
	CPU_UNSTABLE = 4,
};

enum {
	ERROR_UNKNOWN_TYPE = 1,
	ERROR_BAD_LENGTH = 2,
	ERROR_BAD_HEADER = 3,
};

static inline uint32_t get_u16 (const uint8_t *bytes)
{
	return bytes[0] << 8 | bytes[1];
}

static inline uint32_t get_u32 (const uint8_t *bytes)
{
	return get_u16 (bytes) << 16 | get_u16 (bytes + 2);
}

static inline void put_u16 (uint8_t *bytes, uint32_t value)
{
	bytes[0] = value >> 8;
	bytes[1] = value;
}

static inline void put_u32 (uint8_t *bytes, uint32_t value)
{
	put_u16 (bytes, value >> 16);
	put_u16 (bytes + 2, value);
}
