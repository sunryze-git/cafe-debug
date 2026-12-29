/* Copies an embedded optional plugin to INSTALL_DIR using a verified backup and staged replacement. */
#include <errno.h>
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
#include "../installer-common/sd-files.h"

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
	int target_state = probe_file (NULL, TARGET);
	if (target_state < 0) {
		WHBLogPrint ("plugin-install: target status could not be read safely");
		return 0;
	}
	size_t old_length = 0;
	uint8_t *old = target_state == 1 ? read_sd_file (TARGET, &old_length) : NULL;
	if (target_state == 1 && !old) {
		WHBLogPrint ("plugin-install: existing file could not be read; target unchanged");
		return 0;
	}
	if (target_state == 1 && old_length == blob_length && memcmp (old, blob, blob_length) == 0) {
		WHBLogPrint ("plugin-install: already installed");
		free (old);
		return 1;
	}
	char backup[640], staged[640];
	if (snprintf (backup, sizeof backup, "%s.before-%08x.bak", TARGET, (unsigned) crc32 (old, old_length))
		    >= (int) sizeof backup
	    || snprintf (staged, sizeof staged, "%s.new", TARGET) >= (int) sizeof staged) {
		free (old);
		WHBLogPrint ("plugin-install: install path is too long");
		return 0;
	}
	int installed = installer_replace (&sd_files, TARGET, staged, backup, old, old_length, blob, blob_length);
	if (installed == 2)
		WHBLogPrint ("plugin-install: installed; cleanup failed and prior file remains as .rollback");
	else
		WHBLogPrint (installed ? "plugin-install: plugin replaced and verified"
				       : "plugin-install: install failed; verified backup retained when present");
	free (old);
	return installed;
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
