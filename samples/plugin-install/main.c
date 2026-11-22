/* Copies the embedded file (a WUPS plugin by default) to INSTALL_DIR on the SD card, the Aroma plugins
 * folder unless the build says otherwise. An existing file is kept as a .before-<crc32>.bak copy first,
 * the new bytes are read back and compared, and a failed write restores the original. Only the last
 * folder of INSTALL_DIR is created if it is missing; nothing else is created or changed. */
#include <sys/stat.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <coreinit/thread.h>
#include <coreinit/time.h>
#include <sysapp/launch.h>
#include <whb/log.h>
#include <whb/log_udp.h>
#include <whb/proc.h>

#include "plugin_blob.h"

#define FOLDER "fs:/vol/external01/" INSTALL_DIR
#define TARGET FOLDER "/" PLUGIN_NAME

static uint32_t crc32 (const uint8_t *data, size_t length)
{
	uint32_t crc = 0xffffffffu;
	for (size_t i = 0; i < length; i++) {
		crc ^= data[i];
		for (int bit = 0; bit < 8; bit++)
			crc = crc >> 1 ^ (0xedb88320u & -(crc & 1));
	}
	return ~crc;
}

static uint8_t *read_file (const char *path, size_t *length)
{
	FILE *file = fopen (path, "rb");
	if (!file)
		return NULL;
	fseek (file, 0, SEEK_END);
	long size = ftell (file);
	fseek (file, 0, SEEK_SET);
	uint8_t *data = size >= 0 ? malloc (size ? size : 1) : NULL;
	if (data && fread (data, 1, size, file) != (size_t) size) {
		free (data);
		data = NULL;
	}
	fclose (file);
	*length = data ? (size_t) size : 0;
	return data;
}

static int write_file (const char *path, const uint8_t *data, size_t length)
{
	FILE *file = fopen (path, "wb");
	if (!file)
		return 0;
	int ok = fwrite (data, 1, length, file) == length;
	return fclose (file) == 0 && ok;
}

static int same_contents (const char *path, const uint8_t *data, size_t length)
{
	size_t actual;
	uint8_t *read = read_file (path, &actual);
	int same = read && actual == length && memcmp (read, data, length) == 0;
	free (read);
	return same;
}

static int install (void)
{
	const uint8_t *blob = plugin_blob;
	size_t blob_length = sizeof plugin_blob;
	WHBLogPrintf ("plugin-install: %s, %u bytes, CRC32 %08x", PLUGIN_NAME, (unsigned) blob_length,
		      (unsigned) crc32 (blob, blob_length));

	struct stat folder;
	if (stat (FOLDER, &folder) != 0 && mkdir (FOLDER, 0777) != 0) {
		WHBLogPrint ("plugin-install: cannot create " INSTALL_DIR);
		return 0;
	}
	size_t old_length = 0;
	uint8_t *old = read_file (TARGET, &old_length);
	if (!old) {
		if (write_file (TARGET, blob, blob_length) && same_contents (TARGET, blob, blob_length)) {
			WHBLogPrint ("plugin-install: new plugin written and verified");
			return 1;
		}
		WHBLogPrint ("plugin-install: cannot write the file");
		remove (TARGET);
		return 0;
	}

	if (old_length == blob_length && memcmp (old, blob, blob_length) == 0) {
		WHBLogPrint ("plugin-install: already installed");
		free (old);
		return 1;
	}
	char backup[256];
	snprintf (backup, sizeof backup, "%s.before-%08x.bak", TARGET, (unsigned) crc32 (old, old_length));
	if (!write_file (backup, old, old_length) || !same_contents (backup, old, old_length)) {
		WHBLogPrint ("plugin-install: backup failed, plugin unchanged");
		free (old);
		return 0;
	}
	if (!write_file (TARGET, blob, blob_length) || !same_contents (TARGET, blob, blob_length)) {
		WHBLogPrint ("plugin-install: write or verification failed; restoring original");
		int restored = write_file (TARGET, old, old_length) && same_contents (TARGET, old, old_length);
		WHBLogPrint (restored ? "plugin-install: original restored" : "plugin-install: RESTORE FAILED");
		free (old);
		return 0;
	}
	WHBLogPrint ("plugin-install: plugin replaced and verified");
	free (old);
	return 1;
}

int main (int argc, char **argv)
{
	(void) argc;
	(void) argv;
	WHBProcInit ();
	WHBLogUdpInit ();
	OSSleepTicks (OSMillisecondsToTicks (500));
	WHBLogPrint (install () ? "RESULT: plugin install success" : "RESULT: plugin install failure");
	OSSleepTicks (OSMillisecondsToTicks (500));
	SYSLaunchMenu ();
	while (WHBProcIsRunning ())
		OSSleepTicks (OSMillisecondsToTicks (100));
	WHBProcShutdown ();
	return 0;
}
