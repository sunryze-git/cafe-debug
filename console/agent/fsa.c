#include "fsa.h"
#include "mcp.h"
#include "shared.h"

#define FSA_DEVICE "/dev/fsa"
#define BUFFER_SIZE 0x828
#define INPUT_SIZE 0x520
#define OUTPUT_OFFSET 0x520
#define OUTPUT_SIZE 0x293
#define VECTORS_OFFSET 0x7c0
#define PATH_OFFSET 4
#define PATH_SIZE 0x27f
#define MODE_OFFSET 0x284
#define MODE_SIZE 0x10
/* The second path of Rename and the permission word of MakeDir */
#define SECOND_FIELD_OFFSET 0x284
#define DIRECTORY_PERMISSION 0x660
#define RESULT_OFFSET 4
#define VOLUME_OFFSET 0x284
#define MOUNT_FLAGS_WORD (0x504 / 4)
/* As MochaPayload's own SD mount in MCP (mcp_loadfile.c) */
#define MOUNT_FLAGS 2
#define SD_DEVICE "/dev/sdcard01"

enum {
	COMMAND_MOUNT = 0x01,
	COMMAND_MAKE_DIRECTORY = 0x07,
	COMMAND_REMOVE = 0x08,
	COMMAND_RENAME = 0x09,
	COMMAND_OPEN_DIRECTORY = 0x0a,
	COMMAND_READ_DIRECTORY = 0x0b,
	COMMAND_CLOSE_DIRECTORY = 0x0d,
	COMMAND_OPEN_FILE = 0x0e,
	COMMAND_READ_FILE = 0x0f,
	COMMAND_WRITE_FILE = 0x10,
	COMMAND_SET_POSITION = 0x12,
	COMMAND_STAT_FILE = 0x14,
	COMMAND_CLOSE_FILE = 0x15,
};

enum {
	READ_SIZE_WORD = 2,
	READ_COUNT_WORD = 3,
	READ_HANDLE_WORD = 5,
	READ_FLAGS_WORD = 6,
	READ_INPUT_VECTORS = 1,
	READ_OUTPUT_VECTORS = 2,
	WRITE_INPUT_VECTORS = 2,
	WRITE_OUTPUT_VECTORS = 1,
};

static uint32_t *input (Fsa *fsa)
{
	return (uint32_t *) fsa->buffer;
}

static uint32_t *output (Fsa *fsa)
{
	return (uint32_t *) (fsa->buffer + OUTPUT_OFFSET);
}

static void clear (Fsa *fsa)
{
	uint32_t *words = input (fsa);
	for (uint32_t i = 0; i < BUFFER_SIZE / 4; i++)
		words[i] = 0;
}

static void put_text (Fsa *fsa, uint32_t offset, uint32_t size, const char *text)
{
	for (uint32_t i = 0; i < size && text[i]; i++)
		fsa->buffer[offset + i] = text[i];
}

static int command (Fsa *fsa, uint32_t number)
{
	return ioctl (fsa->device, number, fsa->buffer, INPUT_SIZE, fsa->buffer + OUTPUT_OFFSET, OUTPUT_SIZE);
}

int fsa_open (Fsa *fsa)
{
	fsa->buffer = shared_alloc (BUFFER_SIZE);
	if (!fsa->buffer)
		return -1;
	fsa->device = open_device (FSA_DEVICE, 0);
	if (fsa->device < 0) {
		shared_free (fsa->buffer);
		fsa->buffer = 0;
		return fsa->device;
	}
	return 0;
}

void fsa_close (Fsa *fsa)
{
	if (fsa->buffer) {
		close_device (fsa->device);
		shared_free (fsa->buffer);
		fsa->buffer = 0;
	}
}

int fsa_mount_sd (Fsa *fsa)
{
	Vector *vectors = (Vector *) (fsa->buffer + VECTORS_OFFSET);
	clear (fsa);
	put_text (fsa, PATH_OFFSET, PATH_SIZE, SD_DEVICE);
	put_text (fsa, VOLUME_OFFSET, PATH_SIZE, FSA_SD_VOLUME);
	input (fsa)[MOUNT_FLAGS_WORD] = MOUNT_FLAGS;
	vectors[0].pointer = fsa->buffer;
	vectors[0].length = INPUT_SIZE;
	vectors[1].pointer = 0;
	vectors[1].length = 0;
	vectors[2].pointer = fsa->buffer + OUTPUT_OFFSET;
	vectors[2].length = OUTPUT_SIZE;
	return ioctlv (fsa->device, COMMAND_MOUNT, 2, 1, vectors);
}

static int open_handle (Fsa *fsa, uint32_t number, const char *path, const char *mode, int *handle)
{
	clear (fsa);
	put_text (fsa, PATH_OFFSET, PATH_SIZE, path);
	if (mode)
		put_text (fsa, MODE_OFFSET, MODE_SIZE, mode);
	int status = command (fsa, number);
	if (status == 0)
		*handle = output (fsa)[1];
	return status;
}

static int use_handle (Fsa *fsa, uint32_t number, int handle)
{
	clear (fsa);
	input (fsa)[1] = handle;
	return command (fsa, number);
}

int fsa_open_directory (Fsa *fsa, const char *path, int *handle)
{
	return open_handle (fsa, COMMAND_OPEN_DIRECTORY, path, 0, handle);
}

int fsa_read_directory (Fsa *fsa, int handle, FsaEntry *entry)
{
	int status = use_handle (fsa, COMMAND_READ_DIRECTORY, handle);
	if (status == 0) {
		const uint8_t *result = fsa->buffer + OUTPUT_OFFSET + RESULT_OFFSET;
		for (uint32_t i = 0; i < sizeof *entry; i++)
			((uint8_t *) entry)[i] = result[i];
	}
	return status;
}

int fsa_close_directory (Fsa *fsa, int handle)
{
	return use_handle (fsa, COMMAND_CLOSE_DIRECTORY, handle);
}

int fsa_open_file (Fsa *fsa, const char *path, const char *mode, int *handle)
{
	return open_handle (fsa, COMMAND_OPEN_FILE, path, mode, handle);
}

int fsa_stat_file (Fsa *fsa, int handle, uint8_t stat[FSA_STAT_SIZE])
{
	int status = use_handle (fsa, COMMAND_STAT_FILE, handle);
	if (status == 0) {
		const uint8_t *result = fsa->buffer + OUTPUT_OFFSET + RESULT_OFFSET;
		for (uint32_t i = 0; i < FSA_STAT_SIZE; i++)
			stat[i] = result[i];
	}
	return status;
}

int fsa_set_position (Fsa *fsa, int handle, uint32_t position)
{
	clear (fsa);
	input (fsa)[1] = handle;
	input (fsa)[2] = position;
	return command (fsa, COMMAND_SET_POSITION);
}

/* Reads and writes share a layout and differ in whether the data vector is an input or an output */
static int transfer (Fsa *fsa, uint32_t number, void *data, uint32_t length, int handle, uint32_t inputs,
		     uint32_t outputs)
{
	Vector *vectors = (Vector *) (fsa->buffer + VECTORS_OFFSET);
	clear (fsa);
	input (fsa)[READ_SIZE_WORD] = 1;
	input (fsa)[READ_COUNT_WORD] = length;
	input (fsa)[READ_HANDLE_WORD] = handle;
	input (fsa)[READ_FLAGS_WORD] = 0;
	vectors[0].pointer = fsa->buffer;
	vectors[0].length = INPUT_SIZE;
	vectors[1].pointer = data;
	vectors[1].length = length;
	vectors[2].pointer = fsa->buffer + OUTPUT_OFFSET;
	vectors[2].length = OUTPUT_SIZE;
	return ioctlv (fsa->device, number, inputs, outputs, vectors);
}

int fsa_read_file (Fsa *fsa, void *data, uint32_t length, int handle)
{
	return transfer (fsa, COMMAND_READ_FILE, data, length, handle, READ_INPUT_VECTORS, READ_OUTPUT_VECTORS);
}

int fsa_write_file (Fsa *fsa, const void *data, uint32_t length, int handle)
{
	return transfer (fsa, COMMAND_WRITE_FILE, (void *) data, length, handle, WRITE_INPUT_VECTORS,
			 WRITE_OUTPUT_VECTORS);
}

int fsa_close_file (Fsa *fsa, int handle)
{
	return use_handle (fsa, COMMAND_CLOSE_FILE, handle);
}

static int path_command (Fsa *fsa, uint32_t number, const char *path)
{
	clear (fsa);
	put_text (fsa, PATH_OFFSET, PATH_SIZE, path);
	return command (fsa, number);
}

int fsa_remove (Fsa *fsa, const char *path)
{
	return path_command (fsa, COMMAND_REMOVE, path);
}

int fsa_rename (Fsa *fsa, const char *from, const char *to)
{
	clear (fsa);
	put_text (fsa, PATH_OFFSET, PATH_SIZE, from);
	put_text (fsa, SECOND_FIELD_OFFSET, PATH_SIZE, to);
	return command (fsa, COMMAND_RENAME);
}

int fsa_make_directory (Fsa *fsa, const char *path)
{
	clear (fsa);
	put_text (fsa, PATH_OFFSET, PATH_SIZE, path);
	input (fsa)[SECOND_FIELD_OFFSET / 4] = DIRECTORY_PERMISSION;
	return command (fsa, COMMAND_MAKE_DIRECTORY);
}
