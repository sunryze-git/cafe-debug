#pragma once
#include <errno.h>
#include <stdlib.h>
#include <sys/stat.h>
#include "file-transaction.h"

static uint8_t *read_sd_file (const char *path, size_t *length)
{
	FILE *file = fopen (path, "rb");
	if (!file)
		return NULL;
	int ok = fseek (file, 0, SEEK_END) == 0;
	long size = ok ? ftell (file) : -1;
	ok = ok && size >= 0 && size <= 2 * 1024 * 1024 && fseek (file, 0, SEEK_SET) == 0;
	uint8_t *data = ok ? malloc (size ? (size_t) size : 1) : NULL;
	if (data && (fread (data, 1, (size_t) size, file) != (size_t) size || ferror (file))) {
		free (data);
		data = NULL;
	}
	if (fclose (file) != 0) {
		free (data);
		data = NULL;
	}
	*length = data ? (size_t) size : 0;
	return data;
}

static int write_sd_file (const char *path, const uint8_t *data, size_t length)
{
	FILE *file = fopen (path, "wb");
	if (!file)
		return 0;
	int ok = length == 0 || fwrite (data, 1, length, file) == length;
	return fclose (file) == 0 && ok;
}

static int probe_file (void *context, const char *path)
{
	(void) context;
	struct stat info;
	if (stat (path, &info) == 0)
		return S_ISREG (info.st_mode) ? 1 : -1;
	return errno == ENOENT ? 0 : -1;
}

static int tx_read (void *context, const char *path, uint8_t **data, size_t *length)
{
	(void) context;
	*data = read_sd_file (path, length);
	return *data != NULL;
}

static int tx_write (void *context, const char *path, const uint8_t *data, size_t length)
{
	(void) context;
	return write_sd_file (path, data, length);
}

static int tx_rename (void *context, const char *from, const char *to)
{
	(void) context;
	return rename (from, to);
}

static int tx_remove (void *context, const char *path)
{
	(void) context;
	return remove (path);
}

static void tx_release (void *context, uint8_t *data)
{
	(void) context;
	free (data);
}

static const InstallerFileOps sd_files = { NULL, probe_file, tx_read, tx_write, tx_rename, tx_remove, tx_release };
