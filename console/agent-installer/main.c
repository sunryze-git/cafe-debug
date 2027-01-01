/* Download the latest release IPX, check SHA256SUMS and install on SD only. */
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
#include "../installer-common/agent-install.h"

#define MODULE_SUFFIX "-9cafe.ipx"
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
	snprintf (pattern, sizeof pattern, "\"%s\"", key);
	const char *at = strstr (from, pattern);
	if (!at)
		return NULL;
	at += strlen (pattern);
	while (*at == ' ' || *at == '\t' || *at == '\r' || *at == '\n')
		++at;
	if (*at++ != ':')
		return NULL;
	while (*at == ' ' || *at == '\t' || *at == '\r' || *at == '\n')
		++at;
	if (*at++ != '"')
		return NULL;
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
			const char *base = strrchr (url, '/');
			if (!base || strlen (base + 1) >= sizeof release->module_name)
				return 0;
			strcpy (release->module_name, base + 1);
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

/* Returns 1 when the console should restart */
static int run (void)
{
	say ("Cafe Debug agent installer");
	say ("");
	if (!WHBMountSdCard ()) {
		say ("Could not mount the SD card.");
		return 0;
	}
	int ok = 0;
	AgentTarget target = { 0 };
	const char *error = prepare_target (WHBGetSdCardMountPath (), &target);
	if (error) {
		say ("%s", error);
		goto done;
	}

	say ("Looking up the latest release...");
	Buffer json = { 0 }, sums = { 0 }, module = { 0 };
	Release release;
	if (!fetch (RELEASE_API, MAX_JSON, &json))
		goto release_done;
	int found = parse_release ((char *) json.data, &release);
	free (json.data);
	json.data = NULL;
	if (!found) {
		say ("The latest release has no %s or SHA256SUMS.", MODULE_SUFFIX + 1);
		goto release_done;
	}
	uint8_t expected[HASH_SIZE], actual[HASH_SIZE];
	if (!fetch (release.sums_url, 64 * 1024, &sums))
		goto release_done;
	found = expected_hash ((char *) sums.data, release.module_name, expected);
	free (sums.data);
	sums.data = NULL;
	if (!found) {
		say ("SHA256SUMS does not list %s.", release.module_name);
		goto release_done;
	}
	if (target.previous && !memcmp (target.hash, expected, HASH_SIZE)) {
		say ("The agent from %s is already installed.", release.tag);
		goto release_done;
	}
	say ("Latest release: %s", release.tag);
	say ("Press A to install it and restart the console, or B to cancel.");
	if (!confirm ()) {
		say ("Cancelled.");
		goto release_done;
	}
	say ("Downloading %s...", release.module_name);
	if (!fetch (release.module_url, MAX_MODULE, &module))
		goto release_done;
	if (mbedtls_sha256_ret (module.data, module.length, actual, 0) || memcmp (actual, expected, HASH_SIZE)) {
		say ("The download does not match SHA256SUMS. Nothing was changed.");
		goto release_done;
	}
	ok = install_agent (&target, module.data, module.length);
	if (!ok)
		say ("Install failed. Check 9cafe.ipx and its backup on a PC.");
	if (ok == 2)
		say ("The previous plugin remains at 9cafe.ipx.rollback.");
	if (ok)
		say ("Installed %s. Restarting...", release.tag);
release_done:
	free (json.data);
	free (sums.data);
	free (module.data);
done:
	free (target.previous);
	if (!WHBUnmountSdCard ()) {
		say ("Could not unmount the SD card.");
		ok = 0;
	}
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
