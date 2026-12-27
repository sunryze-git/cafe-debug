/* The plugin's side of "Remote control" in docs/protocol.md. The frames are the agent's. */
#pragma once
#include <stdint.h>

#define REMOTE_PORT 7972
#define REMOTE_VERSION 1
#define FRAME_MAGIC 0x5744
#define FRAME_VERSION 1
#define FRAME_HEADER 8
#define FRAME_MAX_PAYLOAD 0x10010

enum {
	REQUEST_HELLO = 0x20,
	REQUEST_CAPTURE = 0x21,
	REQUEST_CAPTURE_ROWS = 0x22,
	REQUEST_INPUT = 0x23,
	REPLY_BIT = 0x80,
	REPLY_ERROR = 0xff,
};

enum {
	ERROR_UNKNOWN_TYPE = 1,
	ERROR_BAD_LENGTH = 2,
	ERROR_BAD_HEADER = 3,
};

enum {
	CAPTURE_OK = 0,
	CAPTURE_NO_FRAME = 1,
	CAPTURE_NO_MEMORY = 2,
	CAPTURE_REFUSED = 3,
};

enum {
	INPUT_DONE = 0,
	INPUT_REFUSED = 1,
	INPUT_NOT_READ = 2,
	INPUT_NO_CALIBRATION = 3,
};

static inline uint32_t get_u16 (const uint8_t *bytes)
{
	return (uint32_t) bytes[0] << 8 | bytes[1];
}

static inline uint32_t get_u32 (const uint8_t *bytes)
{
	return get_u16 (bytes) << 16 | get_u16 (bytes + 2);
}

static inline void put_u32 (uint8_t *bytes, uint32_t value)
{
	bytes[0] = value >> 24;
	bytes[1] = value >> 16;
	bytes[2] = value >> 8;
	bytes[3] = value;
}
