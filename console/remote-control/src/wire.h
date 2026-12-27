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
	REQUEST_PROGRAM = 0x24,
	REQUEST_TITLES = 0x25,
	REQUEST_START_TITLE = 0x26,
	REQUEST_START_FILE = 0x27,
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

enum {
	TITLE_KIND_GAME = 0,
	TITLE_KIND_DEMO = 1,
	TITLE_KIND_SYSTEM = 2,
	/* Runs in Wii mode, where neither the agent nor this plugin does */
	TITLE_KIND_WII = 3,
};

enum {
	TITLES_OK = 0,
	TITLES_REFUSED = 1,
	TITLES_UNREADABLE = 2,
};

enum {
	START_OK = 0,
	START_NOT_INSTALLED = 1,
	START_WII = 2,
	START_UNREADABLE = 3,
	START_REFUSED = 4,
	/* The HOME Menu or a system message covers the program, which cannot start anything then */
	START_COVERED = 5,
};

#define TITLES_PER_REPLY 16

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
