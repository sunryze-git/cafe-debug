/* Access to the file system through the ioctls of /dev/fsa. Layouts are those of MCP's own FSA library,
 * MochaPayload's ios_mcp (fsa.c) and wut's FSARequest structures. */
#pragma once
#include <stdint.h>

#define FSA_STAT_SIZE 0x64
#define FSA_NAME_SIZE 0x100
#define FSA_STAT_FLAGS 0x00
#define FSA_STAT_LENGTH 0x10
#define FSA_STAT_CREATED 0x28
#define FSA_STAT_MODIFIED 0x30
#define FSA_STAT_TIME_SIZE 8
#define FSA_FLAG_DIRECTORY 0x80000000u
/* IOSU FSA status returned by ReadDir after the final entry. */
#define FSA_NOT_FOUND (-0x30017)
#define FSA_STATUS_END_OF_DIRECTORY (-0x30004)

typedef struct {
	int device;
	uint8_t *buffer;
} Fsa;

/* Where MochaPayload mounts the SD card in MCP (mcp_loadfile.c), at every boot that loads Aroma */
#define FSA_SD_VOLUME "/vol/storage_iosu_homebrew"

/* A directory entry as ReadDir returns it */
typedef struct {
	uint8_t stat[FSA_STAT_SIZE];
	char name[FSA_NAME_SIZE];
} FsaEntry;

/* The calls return 0 or a count when they worked and the device's negative status when they did not */
int fsa_open (Fsa *fsa);
void fsa_close (Fsa *fsa);

/* Mounts the SD card at FSA_SD_VOLUME as MochaPayload does, in case it has not. The mount outlives the
 * client and stays, since MochaPayload's loader uses it; /vol/external01 is mounted only for PowerPC
 * processes, so MCP's clients get FSA 0xfffcffe9 (NOT_FOUND) there. */
int fsa_mount_sd (Fsa *fsa);

int fsa_open_directory (Fsa *fsa, const char *path, int *handle);
/* Fails once there is no entry left */
int fsa_read_directory (Fsa *fsa, int handle, FsaEntry *entry);
int fsa_close_directory (Fsa *fsa, int handle);

/* mode is an FSA open mode such as "r", "w" or "r+" */
int fsa_open_file (Fsa *fsa, const char *path, const char *mode, int *handle);
int fsa_stat_file (Fsa *fsa, int handle, uint8_t stat[FSA_STAT_SIZE]);
int fsa_set_position (Fsa *fsa, int handle, uint32_t position);
/* The bytes read, into memory of the shared heap (shared.h) */
int fsa_read_file (Fsa *fsa, void *data, uint32_t length, int handle);
/* The bytes written, from memory of the shared heap */
int fsa_write_file (Fsa *fsa, const void *data, uint32_t length, int handle);
int fsa_close_file (Fsa *fsa, int handle);

/* A file or an empty directory */
int fsa_remove (Fsa *fsa, const char *path);
int fsa_rename (Fsa *fsa, const char *from, const char *to);
int fsa_make_directory (Fsa *fsa, const char *path);

static inline uint32_t fsa_stat_word (const uint8_t *stat, uint32_t offset)
{
	return stat[offset] << 24 | stat[offset + 1] << 16 | stat[offset + 2] << 8 | stat[offset + 3];
}
