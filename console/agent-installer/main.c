/* Installs the agent from the latest stable Cafe Debug release on GitHub: downloads the release's
 * 00_mocha.rpx, checks it against the release's SHA256SUMS, backs up the SD card's module, writes the
 * new one and restarts the console. */
#include <errno.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>

#include <coreinit/launch.h>
#include <coreinit/thread.h>
#include <coreinit/time.h>
#include <curl/curl.h>
#include <mbedtls/sha256.h>
#include <sysapp/launch.h>
#include <vpad/input.h>
#include <whb/log.h>
#include <whb/log_console.h>
#include <whb/log_udp.h>
#include <whb/proc.h>
#include <whb/sdcard.h>

#include "ca_blob.h"

#define MODULE_SUFFIX "-00_mocha.rpx"
#define MODULE_PATH "/wiiu/environments/aroma/modules/setup/00_mocha.rpx"
#define MAX_JSON (512 * 1024)
#define MAX_MODULE (2 * 1024 * 1024)
#define HASH_SIZE 32

typedef struct {
	uint8_t *data;
	size_t length, limit;
} Buffer;

typedef struct {
	char tag[64];
	char module_name[128];
	char module_url[512];
	char sums_url[512];
} Release;

static void say (const char *format, ...)
{
	char line[512];
	va_list arguments;
	va_start (arguments, format);
	vsnprintf (line, sizeof line, format, arguments);
	va_end (arguments);
	WHBLogPrint (line);
	WHBLogConsoleDraw ();
}

static size_t append (char *data, size_t size, size_t count, void *context)
{
	Buffer *buffer = context;
	size_t length = size * count;
	if (buffer->length + length > buffer->limit)
		return 0;
	uint8_t *grown = realloc (buffer->data, buffer->length + length + 1);
	if (!grown)
		return 0;
	memcpy (grown + buffer->length, data, length);
	buffer->data = grown;
	buffer->length += length;
	buffer->data[buffer->length] = 0;
	return length;
}

/* Fills BUFFER with the body at URL, NUL-terminated. Fails on anything but HTTP 200. */
static int fetch (const char *url, size_t limit, Buffer *buffer)
{
	*buffer = (Buffer) { .limit = limit };
	CURL *curl = curl_easy_init ();
	if (!curl)
		return 0;
	struct curl_blob ca = { (void *) ca_blob, sizeof ca_blob, CURL_BLOB_NOCOPY };
	struct curl_slist *headers = curl_slist_append (NULL, "Accept: application/vnd.github+json");
	curl_easy_setopt (curl, CURLOPT_URL, url);
	curl_easy_setopt (curl, CURLOPT_CAINFO_BLOB, &ca);
	curl_easy_setopt (curl, CURLOPT_HTTPHEADER, headers);
	curl_easy_setopt (curl, CURLOPT_USERAGENT, "cafe-debug-agent-installer");
	curl_easy_setopt (curl, CURLOPT_FOLLOWLOCATION, 1L);
	curl_easy_setopt (curl, CURLOPT_TIMEOUT, 60L);
	curl_easy_setopt (curl, CURLOPT_WRITEFUNCTION, append);
	curl_easy_setopt (curl, CURLOPT_WRITEDATA, buffer);
	CURLcode result = curl_easy_perform (curl);
	long status = 0;
	curl_easy_getinfo (curl, CURLINFO_RESPONSE_CODE, &status);
	curl_slist_free_all (headers);
	curl_easy_cleanup (curl);
	if (result != CURLE_OK)
		say ("Download failed: %s", curl_easy_strerror (result));
	else if (status != 200)
		say ("Download failed: HTTP %ld", status);
	if (result != CURLE_OK || status != 200 || !buffer->data) {
		free (buffer->data);
		buffer->data = NULL;
		return 0;
	}
	return 1;
}

/* Copies the string value of the JSON field KEY found at or after FROM, without unescaping, which
 * GitHub's tag names and download URLs do not need. Returns the position after it, or NULL. */
static const char *string_field (const char *from, const char *key, char *out, size_t size)
{
	char pattern[64];
	snprintf (pattern, sizeof pattern, "\"%s\":\"", key);
	const char *at = strstr (from, pattern);
	if (!at)
		return NULL;
	at += strlen (pattern);
	const char *end = strchr (at, '"');
	if (!end || (size_t) (end - at) >= size)
		return NULL;
	memcpy (out, at, end - at);
	out[end - at] = 0;
	return end;
}

static int ends_with (const char *text, const char *suffix)
{
	size_t length = strlen (text), suffix_length = strlen (suffix);
	return length >= suffix_length && strcmp (text + length - suffix_length, suffix) == 0;
}

static int parse_release (const char *json, Release *release)
{
	memset (release, 0, sizeof *release);
	if (!string_field (json, "tag_name", release->tag, sizeof release->tag))
		return 0;
	char url[sizeof release->module_url];
	for (const char *at = json; (at = string_field (at, "browser_download_url", url, sizeof url));) {
		if (ends_with (url, MODULE_SUFFIX)) {
			strcpy (release->module_url, url);
			strncpy (release->module_name, strrchr (url, '/') + 1, sizeof release->module_name - 1);
		} else if (ends_with (url, "/SHA256SUMS"))
			strcpy (release->sums_url, url);
	}
	return release->module_url[0] && release->sums_url[0];
}

static int parse_hex (const char *text, uint8_t hash[HASH_SIZE])
{
	for (int i = 0; i < HASH_SIZE; i++) {
		unsigned byte;
		if (sscanf (text + 2 * i, "%2x", &byte) != 1)
			return 0;
		hash[i] = byte;
	}
	return 1;
}

/* Finds NAME's hash in a `sha256sum` listing */
static int expected_hash (const char *sums, const char *name, uint8_t hash[HASH_SIZE])
{
	for (const char *line = sums; *line;) {
		const char *end = strchr (line, '\n');
		size_t length = end ? (size_t) (end - line) : strlen (line);
		size_t name_length = strlen (name);
		if (length == 2 * HASH_SIZE + 2 + name_length && strncmp (line + 2 * HASH_SIZE + 2, name, name_length) == 0)
			return parse_hex (line, hash);
		line += length + (end ? 1 : 0);
	}
	return 0;
}

static void sha256 (const Buffer *buffer, uint8_t hash[HASH_SIZE])
{
	mbedtls_sha256_ret (buffer->data, buffer->length, hash, 0);
}

static int read_file (const char *path, Buffer *buffer)
{
	*buffer = (Buffer) { .limit = MAX_MODULE };
	FILE *file = fopen (path, "rb");
	if (!file)
		return 0;
	uint8_t chunk[0x4000];
	size_t got;
	int ok = 1;
	while (ok && (got = fread (chunk, 1, sizeof chunk, file)) > 0)
		ok = append ((char *) chunk, 1, got, buffer) == got;
	ok = ok && !ferror (file);
	if (fclose (file) != 0 || !ok) {
		free (buffer->data);
		buffer->data = NULL;
		return 0;
	}
	return 1;
}

static int write_file (const char *path, const Buffer *buffer)
{
	FILE *file = fopen (path, "wb");
	if (!file)
		return 0;
	int ok = fwrite (buffer->data, 1, buffer->length, file) == buffer->length;
	return fclose (file) == 0 && ok;
}

/* Writes BUFFER to PATH and reads it back */
static int write_verified (const char *path, const Buffer *buffer)
{
	Buffer back;
	int ok = write_file (path, buffer) && read_file (path, &back);
	ok = ok && back.length == buffer->length && memcmp (back.data, buffer->data, back.length) == 0;
	if (ok)
		free (back.data);
	return ok;
}

static int exists (const char *path)
{
	struct stat info;
	return stat (path, &info) == 0 || errno != ENOENT;
}

static int is_elf (const Buffer *buffer)
{
	return buffer->length >= 4 && memcmp (buffer->data, "\x7f"
							    "ELF",
					      4)
					      == 0;
}

/* Waits for A (1) or B or HOME (0) */
static int confirm (void)
{
	while (WHBProcIsRunning ()) {
		VPADStatus status;
		VPADReadError error;
		if (VPADRead (VPAD_CHAN_0, &status, 1, &error) == 1 && error == VPAD_READ_SUCCESS) {
			if (status.trigger & VPAD_BUTTON_A)
				return 1;
			if (status.trigger & VPAD_BUTTON_B)
				return 0;
		}
		OSSleepTicks (OSMillisecondsToTicks (16));
	}
	return 0;
}

/* Replaces the module at TARGET with REPLACEMENT after backing up CURRENT */
static int install (const char *target, const Buffer *current, const Buffer *replacement)
{
	uint8_t hash[HASH_SIZE];
	sha256 (current, hash);
	char backup[256], temporary[256]; /* room for TARGET, at most 200 bytes, and a suffix */
	snprintf (backup, sizeof backup, "%s.%02x%02x%02x%02x.bak", target, hash[0], hash[1], hash[2], hash[3]);
	snprintf (temporary, sizeof temporary, "%s.new", target);

	if (exists (backup)) {
		Buffer prior;
		int same = read_file (backup, &prior) && prior.length == current->length
			   && memcmp (prior.data, current->data, prior.length) == 0;
		free (prior.data);
		if (!same) {
			say ("A different backup already exists at %s; not replacing it.", backup);
			return 0;
		}
	} else if (!write_verified (backup, current)) {
		say ("Could not write the backup %s.", backup);
		return 0;
	}
	say ("Backed up the current module to %s", strrchr (backup, '/') + 1);

	if (!write_verified (temporary, replacement)) {
		remove (temporary);
		say ("Could not write the new module. The installed one is unchanged.");
		return 0;
	}
	/* rename () is not guaranteed to replace an existing file here, so the old one goes first; the backup covers the gap */
	if (remove (target) != 0 || rename (temporary, target) != 0) {
		say ("Could not move the new module into place; restoring the backup.");
		if (!write_verified (target, current))
			say ("Restoring failed. Copy %s back to 00_mocha.rpx by hand.", strrchr (backup, '/') + 1);
		return 0;
	}
	Buffer check;
	int ok = read_file (target, &check) && check.length == replacement->length
		 && memcmp (check.data, replacement->data, check.length) == 0;
	free (check.data);
	if (!ok)
		say ("The installed module does not read back correctly. Copy %s back by hand.", strrchr (backup, '/') + 1);
	return ok;
}

/* Returns 1 when the console should restart */
static int run (void)
{
	say ("Cafe Debug agent installer");
	say ("");
	if (!WHBMountSdCard ()) {
		say ("Could not mount the SD card.");
		return 0;
	}
	char target[200];
	snprintf (target, sizeof target, "%s" MODULE_PATH, WHBGetSdCardMountPath ());
	Buffer current;
	if (!read_file (target, &current) || !is_elf (&current)) {
		say ("No readable 00_mocha.rpx on the SD card. Is Aroma installed?");
		free (current.data);
		return 0;
	}

	say ("Looking up the latest release...");
	Buffer json, sums;
	Release release;
	if (!fetch (RELEASE_API, MAX_JSON, &json))
		return 0;
	int found = parse_release ((char *) json.data, &release);
	free (json.data);
	if (!found) {
		say ("The latest release has no %s or SHA256SUMS.", MODULE_SUFFIX + 1);
		return 0;
	}
	uint8_t expected[HASH_SIZE], actual[HASH_SIZE];
	if (!fetch (release.sums_url, 64 * 1024, &sums))
		return 0;
	found = expected_hash ((char *) sums.data, release.module_name, expected);
	free (sums.data);
	if (!found) {
		say ("SHA256SUMS does not list %s.", release.module_name);
		return 0;
	}

	sha256 (&current, actual);
	if (memcmp (actual, expected, HASH_SIZE) == 0) {
		say ("The agent from %s is already installed.", release.tag);
		return 0;
	}
	say ("Latest release: %s", release.tag);
	say ("");
	say ("Press A to install it and restart the console, or B to cancel.");
	if (!confirm ()) {
		say ("Cancelled.");
		return 0;
	}

	say ("Downloading %s...", release.module_name);
	Buffer module;
	if (!fetch (release.module_url, MAX_MODULE, &module))
		return 0;
	sha256 (&module, actual);
	int ok = memcmp (actual, expected, HASH_SIZE) == 0 && is_elf (&module);
	if (!ok)
		say ("The download does not match SHA256SUMS. Nothing was changed.");
	ok = ok && install (target, &current, &module);
	free (module.data);
	free (current.data);
	if (!WHBUnmountSdCard ())
		ok = 0;
	if (ok)
		say ("Installed %s. Restarting...", release.tag);
	return ok;
}

int main (void)
{
	WHBProcInit ();
	WHBLogUdpInit ();
	WHBLogConsoleInit ();
	curl_global_init (CURL_GLOBAL_DEFAULT);

	int restart = run ();
	WHBLogPrint (restart ? "RESULT: install success" : "RESULT: no install");
	curl_global_cleanup ();
	if (restart) {
		OSSleepTicks (OSMillisecondsToTicks (2000));
		OSForceFullRelaunch ();
	} else {
		say ("");
		say ("Press B or HOME to leave.");
		confirm ();
	}
	SYSLaunchMenu ();
	while (WHBProcIsRunning ())
		;
	WHBLogConsoleFree ();
	WHBProcShutdown ();
	return 0;
}
