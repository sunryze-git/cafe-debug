/* Host checks of the agent's range policy and wire reply, without IOSU calls. */
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "server.c"

static uint8_t output[8192];
static uint32_t used;
static int fail_send;
static uint8_t incoming[HEADER_SIZE + SD_READ_HEADER + MAX_SD_PATH];
static uint32_t incoming_length, incoming_used;
static uint32_t fake_entries, fake_index;
static int fake_read_error, fake_open_error, fake_close_directory;
static int fake_allocation_error, fake_sd_mounts;
Block block;
volatile uint32_t crash_number, text_revision;
static const uint8_t fake_file_data[] = "abcdef";
static uint32_t fake_file_offset;
volatile int led_last_error;
volatile uint32_t led_state, led_transitions, led_value;

int net_send_all (int socket, const void *bytes, uint32_t length)
{
	assert (socket == 42);
	if (fail_send)
		return -1;
	assert (used + length <= sizeof output);
	memcpy (output + used, bytes, length);
	used += length;
	return 0;
}

int net_recv (int socket, void *buffer, uint32_t length)
{
	assert (socket == 42);
	if (incoming_used == incoming_length)
		return 0;
	uint32_t remaining = incoming_length - incoming_used;
	if (length > remaining)
		length = remaining;
	memcpy (buffer, incoming + incoming_used, length);
	incoming_used += length;
	return length;
}

int net_close (int socket) { (void) socket; return 0; }

int fsa_open (Fsa *fsa) { fsa->buffer = fake_open_error ? 0 : (uint8_t *) 1; return fake_open_error; }
void fsa_close (Fsa *fsa) { fsa->buffer = 0; }
int fsa_mount_sd (Fsa *fsa) { (void) fsa; fake_sd_mounts++; return 0; }
int fsa_open_directory (Fsa *fsa, const char *path, int *handle) { (void) fsa; assert (strcmp (path, FSA_SD_VOLUME) == 0); *handle = 9; fake_index = 0; return 0; }
int fsa_read_directory (Fsa *fsa, int handle, FsaEntry *entry)
{
	(void) fsa; assert (handle == 9);
	if (fake_read_error && fake_index == fake_entries)
		return fake_read_error;
	if (fake_index == fake_entries)
		return FSA_STATUS_END_OF_DIRECTORY;
	memset (entry, 0, sizeof *entry);
	snprintf (entry->name, sizeof entry->name, "file%03u", fake_index++);
	entry->stat[FSA_STAT_LENGTH + 3] = 7;
	return 0;
}
int fsa_close_directory (Fsa *fsa, int handle) { (void) fsa; assert (handle == 9); fake_close_directory++; return 0; }
/* Through a volatile pointer, as inlining into the system log path makes GCC compare sizes and warn */
static const char *volatile expected_file = FSA_SD_VOLUME "/test.bin";
int fsa_open_file (Fsa *fsa, const char *path, int *handle) { (void) fsa; assert (strcmp (path, expected_file) == 0); *handle = 10; fake_file_offset = 0; return 0; }
int fsa_stat_file (Fsa *fsa, int handle, uint8_t stat[FSA_STAT_SIZE]) { (void) fsa; assert (handle == 10); memset (stat, 0, FSA_STAT_SIZE); stat[FSA_STAT_LENGTH + 3] = sizeof fake_file_data - 1; return 0; }
int fsa_set_position (Fsa *fsa, int handle, uint32_t position) { (void) fsa; assert (handle == 10); fake_file_offset = position; return 0; }
int fsa_read_file (Fsa *fsa, void *data, uint32_t length, int handle) { (void) fsa; assert (handle == 10); memcpy (data, fake_file_data + fake_file_offset, length); fake_file_offset += length; return length; }
int fsa_close_file (Fsa *fsa, int handle) { (void) fsa; (void) handle; return 0; }
void *shared_alloc (uint32_t size) { return fake_allocation_error ? 0 : malloc (size); }
void shared_free (void *memory) { free (memory); }

int bsp_read (uint32_t id, uint8_t *out, uint32_t *length)
{
	if (id != BSP_BOARD_REVISION)
		return BSP_READ_REFUSED;
	out[0] = 0x12;
	out[1] = 0x34;
	*length = 2;
	return 0;
}

int led_pulse (uint32_t color, uint32_t duration_ms, uint32_t *ticket)
{
	assert (color == 0x20 && duration_ms == 1000);
	*ticket = 7;
	return 0;
}

int led_pulse_restore (uint32_t ticket)
{
	return ticket == 7 ? 0 : LED_PULSE_INVALID;
}

void led_pulse_status (LedPulseStatus *status)
{
	*status = (LedPulseStatus) { 7, LED_PULSE_RESTORED, 0, 0x20, 0x08, 1000 };
}

static uint32_t fake_first;
static uint32_t fake_bad_tag_core = 99, fake_unstable_core = 99, flip, fake_reads;

/* Idle contexts of a made-up console, or nothing when fake_first is 0: core n has coretime[n] = (n + 1) << 32 | 7 */
static void fake_read_loads (uint32_t address, uint8_t *out, uint32_t length)
{
	fake_reads++;
	memset (out, 0, length);
	uint32_t base = fake_first + CPU_APP_PHYSICAL_DELTA;
	if (!fake_first || address + length <= base || address >= base + 3 * CPU_IDLE_CONTEXT_BYTES)
		return;
	uint8_t image[3 * CPU_IDLE_CONTEXT_BYTES] = { 0 };
	for (uint32_t core = 0; core < 3; core++) {
		uint8_t *context = image + core * CPU_IDLE_CONTEXT_BYTES;
		memcpy (context, core == fake_bad_tag_core ? "IdleCntx" : (const char *) idle_tag, 8);
		put_u32 (context + CPU_CORETIME_OFFSET + core * 8, core + 1);
		put_u32 (context + CPU_CORETIME_OFFSET + core * 8 + 4,
			 core == fake_unstable_core ? 7 + flip++ : 7);
		put_u32 (context + CPU_STARTTIME_OFFSET + 4, 0x55);
	}
	for (uint32_t i = 0; i < length; i++) {
		uint32_t at = address + i;
		if (at >= base && at < base + sizeof image)
			out[i] = image[at - base];
	}
}

static void check_cpu_times (void)
{
	uint8_t reply[CPU_CORES * CPU_CORE_REPLY];

	/* The context location this was measured on is read without searching. */
	fake_first = CPU_KNOWN_CONTEXTS;
	cpu_times (reply, fake_read_loads);
	for (uint32_t core = 0; core < CPU_CORES; core++) {
		const uint8_t *entry = reply + core * CPU_CORE_REPLY;
		assert (get_u32 (entry) == CPU_OK);
		assert (get_u32 (entry + 4) == core + 1 && get_u32 (entry + 8) == 7);
		assert (get_u32 (entry + 12) == 0 && get_u32 (entry + 16) == 0x55);
	}
	assert (fake_reads < 40);

	/* After they move, the application area is searched and the new place is remembered. */
	fake_first = 0x100a0040;
	cpu_times (reply, fake_read_loads);
	assert (get_u32 (reply) == CPU_OK && get_u32 (reply + CPU_CORE_REPLY) == CPU_OK);
	assert (get_u32 (reply + 2 * CPU_CORE_REPLY) == CPU_OK && get_u32 (reply + 2 * CPU_CORE_REPLY + 4) == 3);
	fake_reads = 0;
	cpu_times (reply, fake_read_loads);
	assert (get_u32 (reply) == CPU_OK && fake_reads < 40);

	/* A tag the search cannot find, or one beyond the searched part, reports every core as not found. */
	for (uint32_t i = 0; i < 2; i++) {
		fake_first = i ? CPU_SEARCH_END : 0;
		cpu_times (reply, fake_read_loads);
		for (uint32_t core = 0; core < CPU_CORES; core++) {
			assert (get_u32 (reply + core * CPU_CORE_REPLY) == CPU_NOT_FOUND);
			assert (get_u32 (reply + core * CPU_CORE_REPLY + 8) == 0);
		}
	}

	/* A context whose times never settle is reported for that core only. */
	fake_first = CPU_KNOWN_CONTEXTS;
	fake_unstable_core = 2;
	cpu_times (reply, fake_read_loads);
	assert (get_u32 (reply) == CPU_OK && get_u32 (reply + CPU_CORE_REPLY) == CPU_OK);
	assert (get_u32 (reply + 2 * CPU_CORE_REPLY) == CPU_UNSTABLE);
	fake_unstable_core = 99;

	/* A context pair that overlaps the end of the area is not offered. */
	uint32_t physical;
	assert (idle_context_address (CPU_APP_EFFECTIVE_END - 2 * CPU_IDLE_CONTEXT_BYTES, 2, &physical) == CPU_NOT_FOUND);
	assert (idle_context_address (CPU_APP_EFFECTIVE_END - 3 * CPU_IDLE_CONTEXT_BYTES, 2, &physical) == CPU_OK);
	assert (idle_context_address (0x0fffffff, 0, &physical) == CPU_NOT_FOUND);
	assert (idle_context_address (0x50000000, 0, &physical) == CPU_NOT_FOUND);
	assert (CPU_CORES * CPU_CORE_REPLY == 60);

	used = 0;
	assert (handle_request (42, REQUEST_CPU_TIMES, 0, 1) == 0);
	assert (output[3] == EVENT_ERROR && get_u32 (output + HEADER_SIZE) == ERROR_BAD_LENGTH);
	used = 0;
}

int main (void)
{
	check_cpu_times ();
	uint8_t bsp_payload[8];
	put_u32 (bsp_payload, BSP_BOARD_REVISION);
	used = 0;
	assert (handle_request (42, REQUEST_READ_BSP, bsp_payload, 4) == 0);
	assert (output[3] == REPLY_READ_BSP && get_u32 (output + 4) == 6);
	assert (!get_u32 (output + HEADER_SIZE) && output[12] == 0x12 && output[13] == 0x34);
	put_u32 (bsp_payload, 99);
	used = 0;
	assert (handle_request (42, REQUEST_READ_BSP, bsp_payload, 4) == 0);
	assert ((int32_t) get_u32 (output + HEADER_SIZE) == BSP_READ_REFUSED);
	put_u32 (bsp_payload, 0x20);
	put_u32 (bsp_payload + 4, 1000);
	used = 0;
	assert (handle_request (42, REQUEST_PULSE_LED, bsp_payload, 8) == 0);
	assert (output[3] == REPLY_PULSE_LED && get_u32 (output + 12) == 7);
	used = 0;
	assert (handle_request (42, REQUEST_BSP_LED_STATUS, 0, 0) == 0);
	assert (output[3] == REPLY_BSP_LED_STATUS && get_u32 (output + 4) == 24);
	assert (get_u32 (output + 8) == 7 && get_u32 (output + 12) == LED_PULSE_RESTORED);
	put_u32 (bsp_payload, 7);
	used = 0;
	assert (handle_request (42, REQUEST_RESTORE_LED, bsp_payload, 4) == 0);
	assert (used == HEADER_SIZE + 4 && output[3] == REPLY_RESTORE_LED && get_u32 (output + 4) == 4);
	assert (get_u32 (output + HEADER_SIZE) == 0);
	put_u32 (bsp_payload, 8);
	used = 0;
	assert (handle_request (42, REQUEST_RESTORE_LED, bsp_payload, 4) == 0);
	assert (output[3] == REPLY_RESTORE_LED);
	assert ((int32_t) get_u32 (output + HEADER_SIZE) == LED_PULSE_INVALID);
	static const uint32_t bad_restore_lengths[] = { 0, 3, 8 };
	for (uint32_t i = 0; i < sizeof bad_restore_lengths / sizeof bad_restore_lengths[0]; i++) {
		used = 0;
		assert (handle_request (42, REQUEST_RESTORE_LED, bsp_payload, bad_restore_lengths[i]) == 0);
		assert (output[3] == EVENT_ERROR && get_u32 (output + HEADER_SIZE) == ERROR_BAD_LENGTH);
	}
	used = 0;
	assert (handle_request (42, REQUEST_POWER_OFF, 0, 1) == 0);
	assert (output[3] == EVENT_ERROR && get_u32 (output + HEADER_SIZE) == ERROR_BAD_LENGTH);
	used = 0;
	fail_send = 1;
	assert (handle_request (42, REQUEST_POWER_OFF, 0, 0) == -1);
	fail_send = 0;
	assert (used == 0);
	assert (handle_request (42, 0x11, 0, 0) == 0);
	assert (output[3] == EVENT_ERROR && get_u32 (output + HEADER_SIZE) == ERROR_UNKNOWN_TYPE);
	used = 0;

	assert (sd_path_allowed ((const uint8_t *) "/vol/external01", 15));
	assert (sd_path_allowed ((const uint8_t *) "/vol/external01/apps/test.rpx", strlen ("/vol/external01/apps/test.rpx")));
	static const char *bad_sd_paths[] = {
		"/vol/system_other", "/vol/external010/apps", "/vol/external01/../system",
		"/vol/external01/a//b", "/vol/external01/./a", "/vol/external01/a/",
		"/vol/external01/a\\b", "/vol/external01/a\001b",
	};
	for (uint32_t i = 0; i < sizeof bad_sd_paths / sizeof bad_sd_paths[0]; i++)
		assert (!sd_path_allowed ((const uint8_t *) bad_sd_paths[i], strlen (bad_sd_paths[i])));
	assert (sd_path_allowed ((const uint8_t *) "/vol/system", strlen ("/vol/system")));
	assert (sd_path_allowed ((const uint8_t *) "/vol/storage_mlc01/usr", strlen ("/vol/storage_mlc01/usr")));
	assert (!sd_path_allowed ((const uint8_t *) "/vol/external01", MAX_SD_PATH + 1));
	static const char sd_root[] = "/vol/external01";
	uint8_t sd_request[SD_LIST_HEADER + sizeof sd_root - 1] = { 0 };
	put_u16 (sd_request + 4, SD_LIST_LIMIT);
	sd_request[6] = sizeof sd_root - 1;
	memcpy (sd_request + SD_LIST_HEADER, sd_root, sizeof sd_root - 1);
	fake_entries = SD_LIST_LIMIT + 1;
	used = 0;
	assert (handle_list_sd (42, sd_request, sizeof sd_request) == 0);
	assert (output[3] == REPLY_LIST_SD && get_u32 (output + HEADER_SIZE) == 0);
	assert (get_u32 (output + HEADER_SIZE + 4) == SD_LIST_LIMIT);
	assert (get_u32 (output + HEADER_SIZE + 8) == SD_LIST_LIMIT);
	assert (fake_close_directory == 1 && fake_sd_mounts == 1);
	Fsa other;
	assert (copy_sd_path ((const uint8_t *) "/vol/storage_mlc01/usr", 22) && !strcmp (sd_path, "/vol/storage_mlc01/usr"));
	assert (open_fsa_for_path (&other) == 0 && fake_sd_mounts == 1);
	assert (copy_sd_path ((const uint8_t *) "/vol/external01/a", 17) && !strcmp (sd_path, FSA_SD_VOLUME "/a"));
	assert (open_fsa_for_path (&other) == 0 && fake_sd_mounts == 2);
	static uint8_t longest[MAX_SD_PATH];
	memcpy (longest, sd_root, sizeof sd_root - 1);
	memset (longest + sizeof sd_root - 1, 'a', MAX_SD_PATH - (sizeof sd_root - 1));
	longest[sizeof sd_root - 1] = '/';
	assert (copy_sd_path (longest, MAX_SD_PATH) && strlen (sd_path) == MAX_SD_PATH + sizeof FSA_SD_VOLUME - sizeof sd_root);
	fake_sd_mounts = 1;
	fake_entries = SD_LIST_LIMIT;
	used = 0;
	assert (handle_list_sd (42, sd_request, sizeof sd_request) == 0);
	assert (get_u32 (output + HEADER_SIZE + 4) == 0xffffffffu);
	fake_entries = 1;
	incoming_length = HEADER_SIZE + SD_LIST_HEADER + 15;
	incoming_used = 0;
	put_u16 (incoming, FRAME_MAGIC);
	incoming[2] = PROTOCOL_VERSION;
	incoming[3] = REQUEST_LIST_SD;
	put_u32 (incoming + 4, SD_LIST_HEADER + 15);
	put_u32 (incoming + HEADER_SIZE, 0);
	put_u16 (incoming + HEADER_SIZE + 4, SD_LIST_LIMIT);
	incoming[HEADER_SIZE + 6] = 15;
	memcpy (incoming + HEADER_SIZE + SD_LIST_HEADER, "/vol/external01", 15);
	used = 0;
	serve (42);
	assert (output[3] == REPLY_LIST_SD);
	assert (get_u32 (output + HEADER_SIZE) == LOG_OK);
	fake_entries = 3;
	fake_read_error = -7;
	used = 0;
	assert (handle_list_sd (42, sd_request, sizeof sd_request) == 0);
	assert (get_u32 (output + HEADER_SIZE) == (uint32_t) -7);
	assert (get_u32 (output + HEADER_SIZE + 8) == 0);
	fake_read_error = 0;
	fake_entries = MAX_DIRECTORY_READS + 1;
	put_u32 (sd_request, MAX_DIRECTORY_READS);
	used = 0;
	assert (handle_list_sd (42, sd_request, sizeof sd_request) == 0);
	assert (get_u32 (output + HEADER_SIZE) == 0xffffffffu);
	assert (get_u32 (output + HEADER_SIZE + 8) == 0);
	put_u32 (sd_request, 0);
	fake_open_error = -9;
	used = 0;
	assert (handle_list_sd (42, sd_request, sizeof sd_request) == 0);
	assert (get_u32 (output + HEADER_SIZE) == (uint32_t) -9);
	fake_open_error = 0;
	fake_entries = 0;
	put_u32 (sd_request, 0xfffffff0u);
	used = 0;
	assert (handle_list_sd (42, sd_request, sizeof sd_request) == 0);
	assert (get_u32 (output + HEADER_SIZE) == LOG_REFUSED);
	put_u32 (sd_request, 0);
	used = 0;
	static const uint8_t expected[] = {
		0x57, 0x44, 1, 0x87, 0, 0, 0, 40,
		0, 0, 0, 3,
		0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0,
		0x14, 0, 0, 0, 0x1d, 0, 0, 0, 0, 0, 0, 1,
		0x50, 0, 0, 0, 0x90, 0, 0, 0, 0, 0, 0, 1,
	};
	assert (handle_memory_regions (42) == 0);
	assert (used == sizeof expected);
	assert (memcmp (output, expected, sizeof expected) == 0);
	fail_send = 1;
	assert (handle_memory_regions (42) == -1);
	fail_send = 0;
	used = 0;
	led_state = 2;
	led_last_error = -77;
	led_transitions = 3;
	led_value = 8;
	static const uint8_t expected_led[] = {
		0x57, 0x44, 1, 0x88, 0, 0, 0, 16,
		0, 0, 0, 2, 0xff, 0xff, 0xff, 0xb3,
		0, 0, 0, 3, 0, 0, 0, 8,
	};
	assert (handle_led_status (42) == 0);
	assert (used == sizeof expected_led);
	assert (memcmp (output, expected_led, sizeof expected_led) == 0);

	for (uint32_t i = 0; i < sizeof readable_ranges / sizeof readable_ranges[0]; i++) {
		const Range *range = &readable_ranges[i];
		assert (find_range (range->start, 0) == range);
		assert (find_range (range->start, range->end - range->start) == range);
		assert (find_range (range->end - 1, 1) == range);
		assert (!find_range (range->end - 1, 2));
		assert (!find_range (range->end, 0));
	}
	assert (!find_range (0xfffffff0, 0x20));
	assert (!find_range (0x10000000, 4));
	assert (!find_range (0x0d800000, 4));
	used = 0;
	static const uint8_t refused_path[] = "/vol/system_other";
	uint8_t list_request[SD_LIST_HEADER + sizeof refused_path - 1] = { 0 };
	put_u16 (list_request + 4, SD_LIST_LIMIT);
	list_request[6] = sizeof refused_path - 1;
	memcpy (list_request + SD_LIST_HEADER, refused_path, sizeof refused_path - 1);
	assert (handle_list_sd (42, list_request, sizeof list_request) == 0);
	assert (get_u32 (output + HEADER_SIZE) == LOG_REFUSED);
	assert (get_u32 (output + HEADER_SIZE + 8) == 0);
	used = 0;
	uint8_t read_request[SD_READ_HEADER + sizeof refused_path - 1] = { 0 };
	read_request[8] = sizeof refused_path - 1;
	memcpy (read_request + SD_READ_HEADER, refused_path, sizeof refused_path - 1);
	assert (handle_read_sd (42, read_request, sizeof read_request) == 0);
	assert (get_u32 (output + HEADER_SIZE) == LOG_REFUSED);
	static const uint8_t file_path[] = "/vol/external01/test.bin";
	uint8_t read_file_request[SD_READ_HEADER + sizeof file_path - 1] = { 0 };
	put_u32 (read_file_request, 2);
	put_u32 (read_file_request + 4, 3);
	read_file_request[8] = sizeof file_path - 1;
	memcpy (read_file_request + SD_READ_HEADER, file_path, sizeof file_path - 1);
	used = 0;
	assert (handle_read_sd (42, read_file_request, sizeof read_file_request) == 0);
	assert (output[3] == REPLY_READ_SD && get_u32 (output + 4) == 11);
	assert (get_u32 (output + HEADER_SIZE) == LOG_OK);
	assert (get_u32 (output + HEADER_SIZE + 4) == sizeof fake_file_data - 1);
	assert (memcmp (output + HEADER_SIZE + 8, "cde", 3) == 0);
	fake_allocation_error = 1;
	used = 0;
	assert (handle_read_sd (42, read_file_request, sizeof read_file_request) == 0);
	assert (get_u32 (output + 4) == 4);
	assert (get_u32 (output + HEADER_SIZE) == 0xffffffffu);
	fake_allocation_error = 0;
	used = 0;
	assert (handle_list_sd (42, list_request, SD_LIST_HEADER - 1) == 0);
	assert (get_u32 (output + HEADER_SIZE) == ERROR_BAD_LENGTH);
	puts ("SD path confinement and refusal replies passed");
	puts ("power operation validates payloads and requires a delivered acknowledgment");
	puts ("CPU idle times are read only from tagged contexts inside the application area");
	puts ("agent range policy and diagnostic wire replies passed");
	return 0;
}
