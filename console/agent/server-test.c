/* Host checks of the agent's range policy and wire reply, without IOSU calls. */
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>

/* Cache and sleep calls are recorded instead of reaching IOSU; the memory itself is mapped at its physical address */
#include "mcp.h"
#undef mcp_usleep
#undef invalidate_dcache
#undef flush_dcache
#undef shutdown_ios
#define mcp_usleep fake_usleep
#define shutdown_ios fake_shutdown
#define invalidate_dcache fake_invalidate
#define flush_dcache fake_flush
static void fake_usleep (uint32_t microseconds);
static void fake_shutdown (uint32_t reboot);
static void fake_invalidate (const volatile void *address, uint32_t length);
static void fake_flush (const volatile void *address, uint32_t length);

#include "server.c"

static uint8_t output[8192];
static uint32_t used;
static int fail_send;
static uint8_t incoming[SD_WRITE_HEADER + MAX_SD_PATH + MAX_SD_WRITE];
static uint32_t incoming_length, incoming_used;
static uint8_t candidate_input[HEADER_SIZE];
static uint32_t candidate_length, candidate_used;
static int fake_accept_result = NET_WOULD_BLOCK;
static int fake_recv_would_block, fake_option_error, fake_close_calls;
static uint32_t fake_recv_calls, fake_recv_release_after;
static uint32_t fake_entries, fake_index;
static int fake_read_error, fake_open_error, fake_close_directory;
static int fake_allocation_error, fake_sd_mounts;
static int fake_config_mode, fake_config_target_exists, fake_config_backup_exists, fake_config_temp_exists;
static int fake_config_close_error, fake_config_write_error, fake_config_short_write, fake_config_renames;
static int fake_config_rename_error;
Block block;
volatile uint32_t crash_number, text_revision, shutdown_request;

static const uint8_t fake_file_data[] = "abcdef";
static uint32_t fake_file_offset;
volatile int led_last_error;
volatile uint32_t led_state, led_transitions, led_value;

typedef struct {
	int flush;
	uint32_t address, length;
} CacheCall;
static CacheCall cache_calls[8];
static uint32_t cache_count, yields;

static void record_cache (int flush, const volatile void *address, uint32_t length)
{
	if (cache_count < sizeof cache_calls / sizeof cache_calls[0])
		cache_calls[cache_count] = (CacheCall) { flush, (uint32_t) (uintptr_t) address, length };
	cache_count++;
}

static uint32_t fake_slept, fake_shutdowns, fake_shutdown_type;
static int power_status;
static uint32_t requested_power;

int request_shutdown (uint32_t reboot)
{
	requested_power = 1 + reboot;
	return power_status;
}

static void fake_usleep (uint32_t microseconds)
{
	fake_slept += microseconds;
	yields += microseconds == THREAD_YIELD_US;
}

static void fake_shutdown (uint32_t reboot)
{
	fake_shutdowns++;
	fake_shutdown_type = reboot;
}
static void fake_invalidate (const volatile void *address, uint32_t length) { record_cache (0, address, length); }
static void fake_flush (const volatile void *address, uint32_t length) { record_cache (1, address, length); }

int net_send_all (int socket, const void *bytes, uint32_t length)
{
	assert (socket == 42 || socket == 43);
	if (fail_send)
		return -1;
	assert (used + length <= sizeof output);
	memcpy (output + used, bytes, length);
	used += length;
	return 0;
}

int net_recv (int socket, void *buffer, uint32_t length)
{
	if (socket == 43) {
		if (candidate_used == candidate_length)
			return fake_recv_would_block ? NET_WOULD_BLOCK : 0;
		uint32_t remaining = candidate_length - candidate_used;
		if (length > remaining)
			length = remaining;
		memcpy (buffer, candidate_input + candidate_used, length);
		candidate_used += length;
		return length;
	}
	assert (socket == 42);
	fake_recv_calls++;
	if (fake_recv_calls <= fake_recv_release_after)
		return NET_WOULD_BLOCK;
	if (incoming_used == incoming_length)
		return fake_recv_would_block ? NET_WOULD_BLOCK : 0;
	uint32_t remaining = incoming_length - incoming_used;
	if (length > remaining)
		length = remaining;
	memcpy (buffer, incoming + incoming_used, length);
	incoming_used += length;
	return length;
}

int net_close (int socket)
{
	(void) socket;
	fake_close_calls++;
	return 0;
}

int net_accept (int socket)
{
	(void) socket;
	int result = fake_accept_result;
	fake_accept_result = NET_WOULD_BLOCK;
	return result;
}

int net_set_option (int socket, int level, int option, int value)
{
	(void) socket;
	(void) level;
	(void) option;
	(void) value;
	return fake_option_error;
}

int fsa_open (Fsa *fsa)
{
	fsa->buffer = fake_open_error ? 0 : (uint8_t *) 1;
	return fake_open_error;
}
void fsa_close (Fsa *fsa) { fsa->buffer = 0; }
int fsa_mount_sd (Fsa *fsa)
{
	(void) fsa;
	fake_sd_mounts++;
	return 0;
}
int fsa_open_directory (Fsa *fsa, const char *path, int *handle)
{
	(void) fsa;
	assert (strcmp (path, FSA_SD_VOLUME) == 0);
	*handle = 9;
	fake_index = 0;
	return 0;
}
int fsa_read_directory (Fsa *fsa, int handle, FsaEntry *entry)
{
	(void) fsa;
	assert (handle == 9);
	if (fake_read_error && fake_index == fake_entries)
		return fake_read_error;
	if (fake_index == fake_entries)
		return FSA_STATUS_END_OF_DIRECTORY;
	memset (entry, 0, sizeof *entry);
	snprintf (entry->name, sizeof entry->name, "file%03u", fake_index++);
	entry->stat[FSA_STAT_LENGTH + 3] = 7;
	return 0;
}
int fsa_close_directory (Fsa *fsa, int handle)
{
	(void) fsa;
	assert (handle == 9);
	fake_close_directory++;
	return 0;
}
/* Through a volatile pointer, as inlining into the system log path makes GCC compare sizes and warn */
static const char *volatile expected_file = FSA_SD_VOLUME "/test.bin";
static const char *fake_open_mode;
int fsa_open_file (Fsa *fsa, const char *path, const char *mode, int *handle)
{
	(void) fsa;
	if (fake_config_mode) {
		if (!strcmp (path, AGENT_CONFIG_PATH)) {
			if (!fake_config_target_exists)
				return -0x30017;
		} else if (!strcmp (path, AGENT_CONFIG_BACKUP)) {
			if (!fake_config_backup_exists)
				return -0x30017;
		} else {
			assert (strcmp (path, AGENT_CONFIG_TEMP) == 0);
			if (!strcmp (mode, "r") && !fake_config_temp_exists)
				return -0x30017;
			assert (!strcmp (mode, "r") || !strcmp (mode, "w"));
		}
		fake_open_mode = mode;
		*handle = 10;
		fake_file_offset = 0;
		return 0;
	}
	assert (strcmp (path, expected_file) == 0);
	fake_open_mode = mode;
	*handle = 10;
	fake_file_offset = 0;
	return 0;
}
int fsa_stat_file (Fsa *fsa, int handle, uint8_t stat[FSA_STAT_SIZE])
{
	(void) fsa;
	assert (handle == 10);
	memset (stat, 0, FSA_STAT_SIZE);
	stat[FSA_STAT_LENGTH + 3] = sizeof fake_file_data - 1;
	return 0;
}
int fsa_set_position (Fsa *fsa, int handle, uint32_t position)
{
	(void) fsa;
	assert (handle == 10);
	fake_file_offset = position;
	return 0;
}
int fsa_read_file (Fsa *fsa, void *data, uint32_t length, int handle)
{
	(void) fsa;
	assert (handle == 10);
	memcpy (data, fake_file_data + fake_file_offset, length);
	fake_file_offset += length;
	return length;
}
int fsa_close_file (Fsa *fsa, int handle)
{
	(void) fsa;
	(void) handle;
	return fake_config_mode && !strcmp (fake_open_mode, "w") ? fake_config_close_error : 0;
}

static uint8_t fake_written[2 * MAX_SD_WRITE];
static uint32_t fake_written_length, fake_writes;
static int fake_write_error;
int fsa_write_file (Fsa *fsa, const void *data, uint32_t length, int handle)
{
	(void) fsa;
	assert (handle == 10 && length <= LOG_CHUNK);
	fake_writes++;
	if (fake_write_error)
		return fake_write_error;
	if (fake_config_mode && fake_config_write_error)
		return fake_config_write_error;
	if (fake_config_mode && fake_config_short_write)
		return (int) length - 1;
	if (fake_config_mode)
		fake_config_temp_exists = 1;
	memcpy (fake_written + fake_written_length, data, length);
	fake_written_length += length;
	return length;
}

/* The last path command: its number and paths */
static char fake_command, fake_path[sizeof sd_path], fake_second[sizeof sd_path];
int fsa_remove (Fsa *fsa, const char *path)
{
	(void) fsa;
	if (fake_config_mode && !strcmp (path, AGENT_CONFIG_TEMP)) {
		fake_config_temp_exists = 0;
		return 0;
	}
	if (fake_config_mode && !strcmp (path, AGENT_CONFIG_BACKUP)) {
		fake_config_backup_exists = 0;
		return 0;
	}
	fake_command = 'r';
	strcpy (fake_path, path);
	return 0;
}
int fsa_make_directory (Fsa *fsa, const char *path)
{
	(void) fsa;
	fake_command = 'd';
	strcpy (fake_path, path);
	return 0;
}
int fsa_rename (Fsa *fsa, const char *from, const char *to)
{
	(void) fsa;
	if (fake_config_mode) {
		fake_config_renames++;
		if (fake_config_renames == fake_config_rename_error)
			return -0x3001d;
		if (!strcmp (from, AGENT_CONFIG_PATH) && !strcmp (to, AGENT_CONFIG_BACKUP)
		    && fake_config_target_exists && !fake_config_backup_exists) {
			fake_config_target_exists = 0;
			fake_config_backup_exists = 1;
			return 0;
		}
		if (!strcmp (from, AGENT_CONFIG_BACKUP) && !strcmp (to, AGENT_CONFIG_PATH)
		    && fake_config_backup_exists && !fake_config_target_exists) {
			fake_config_backup_exists = 0;
			fake_config_target_exists = 1;
			return 0;
		}
		if (!strcmp (from, AGENT_CONFIG_TEMP) && !strcmp (to, AGENT_CONFIG_PATH)
		    && !fake_config_target_exists) {
			fake_config_temp_exists = 0;
			fake_config_target_exists = 1;
			return 0;
		}
		return -0x30016;
	}
	fake_command = 'm';
	strcpy (fake_path, from);
	strcpy (fake_second, to);
	return -0x30016;
}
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

int bsp_reset_drh (uint32_t mode)
{
	return mode == BSP_DRH_RESET ? 0 : BSP_WRITE_REFUSED;
}

int bsp_set_fan_mode (uint32_t mode)
{
	return mode <= 1 ? 0 : BSP_WRITE_REFUSED;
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

static uint8_t *map_memory (uint32_t address, size_t size)
{
	void *memory = mmap ((void *) (uintptr_t) address, size, PROT_READ | PROT_WRITE,
			     MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE | MAP_FIXED_NOREPLACE, -1, 0);
	assert (memory == (void *) (uintptr_t) address);
	return memory;
}

static uint32_t send_write (uint32_t address, const uint8_t *data, uint32_t count, uint32_t payload_length)
{
	uint8_t payload[WRITE_MEMORY_HEADER + MAX_WRITE + 12] = { 0 };
	put_u32 (payload, address);
	put_u32 (payload + 4, count);
	memcpy (payload + WRITE_MEMORY_HEADER, data, payload_length - WRITE_MEMORY_HEADER);
	used = 0;
	cache_count = 0;
	assert (handle_request (42, REQUEST_WRITE_MEMORY, payload, payload_length) == 0);
	return used;
}

static void check_write_memory (void)
{
	uint8_t *memory = map_memory (0x50000000, 0x40000000);
	static const uint8_t data[MAX_WRITE + 8] = {
		0xd1,
		0xe0,
		0xd1,
		0xe0,
		1,
		2,
		3,
		4,
		5,
		6,
		7,
		8,
		9,
		10,
		11,
		12,
	};
	memset (memory + 0x100000, 0xaa, 0x80);

	/* The words are stored, cleaned out of the cache over the covering lines, and read back from RAM. */
	assert (send_write (0x50100028, data, 8, WRITE_MEMORY_HEADER + 8) == HEADER_SIZE + 4 + 8);
	assert (output[3] == REPLY_WRITE_MEMORY && get_u32 (output + 4) == 12);
	assert (get_u32 (output + HEADER_SIZE) == ACCESS_OK && !memcmp (output + HEADER_SIZE + 4, data, 8));
	assert (!memcmp (memory + 0x100028, data, 8) && memory[0x100027] == 0xaa && memory[0x100030] == 0xaa);
	assert (cache_count == 3 && !cache_calls[0].flush && cache_calls[1].flush && !cache_calls[2].flush);
	assert (cache_calls[1].address == 0x50100020 && cache_calls[1].length == CACHE_LINE);
	assert (cache_calls[0].address == cache_calls[1].address && cache_calls[2].address == cache_calls[1].address);

	/* A write across a cache line boundary cleans both lines. */
	assert (send_write (0x5010003c, data, 8, WRITE_MEMORY_HEADER + 8) == HEADER_SIZE + 4 + 8);
	assert (cache_calls[1].address == 0x50100020 && cache_calls[1].length == 2 * CACHE_LINE);

	/* The first and last words of the area, and the longest write, are allowed. */
	assert (send_write (0x50000000, data, 4, WRITE_MEMORY_HEADER + 4) == HEADER_SIZE + 4 + 4);
	assert (send_write (0x8ffffffc, data, 4, WRITE_MEMORY_HEADER + 4) == HEADER_SIZE + 4 + 4);
	assert (get_u32 (memory + 0x3ffffffc) == 0xd1e0d1e0);
	assert (send_write (0x8fffffc0, data, MAX_WRITE, WRITE_MEMORY_HEADER + MAX_WRITE) == HEADER_SIZE + 4 + MAX_WRITE);
	assert (!memcmp (memory + 0x3fffffc0, data, MAX_WRITE));

	/* Anything else is refused without touching memory or the cache; addresses outside the mapping would fault. */
	static const struct {
		uint32_t address, count;
	} refused[] = {
		{ 0x50100002, 4 },
		{ 0x50100000, 6 },
		{ 0x50100000, 0 },
		{ 0x50100000, MAX_WRITE + 4 },
		{ 0x4ffffffc, 4 },
		{ 0x8ffffff8, 16 },
		{ 0x90000000, 4 },
		{ 0x00000100, 4 },
		{ 0x14000000, 4 },
		{ 0x174ffffc, 4 },
		{ 0x17a64000, 4 },
		{ 0x17a63ffc, 8 },
		{ 0x1cfffffc, 4 },
		{ 0xfffffffc, 8 },
	};
	for (uint32_t i = 0; i < sizeof refused / sizeof refused[0]; i++) {
		assert (send_write (refused[i].address, data, refused[i].count, WRITE_MEMORY_HEADER + refused[i].count)
			== HEADER_SIZE + 4);
		assert (output[3] == REPLY_WRITE_MEMORY && get_u32 (output + 4) == 4);
		assert (get_u32 (output + HEADER_SIZE) == ACCESS_REFUSED && cache_count == 0);
	}
	assert (memory[0x100002] == 0xaa && memory[0x100000] == 0xaa);

	/* A payload that is not the header plus the stated length is a framing error. */
	static const struct {
		uint32_t count, payload_length;
	} mismatched[] = {
		{ 4, 0 },
		{ 4, 7 },
		{ 4, WRITE_MEMORY_HEADER },
		{ 8, WRITE_MEMORY_HEADER + 4 },
		{ 4, WRITE_MEMORY_HEADER + 8 },
		{ 0xfffffffc, WRITE_MEMORY_HEADER + 4 },
	};
	uint8_t payload[WRITE_MEMORY_HEADER + 8] = { 0 };
	put_u32 (payload, 0x50100000);
	for (uint32_t i = 0; i < sizeof mismatched / sizeof mismatched[0]; i++) {
		put_u32 (payload + 4, mismatched[i].count);
		used = 0;
		assert (handle_request (42, REQUEST_WRITE_MEMORY, payload, mismatched[i].payload_length) == 0);
		assert (output[3] == EVENT_ERROR && get_u32 (output + HEADER_SIZE) == ERROR_BAD_LENGTH);
	}
	assert (cache_count == 0 && memory[0x100000] == 0xaa);
	put_u32 (payload + 4, 4);
	fail_send = 1;
	assert (handle_request (42, REQUEST_WRITE_MEMORY, payload, WRITE_MEMORY_HEADER + 4) == -1);
	fail_send = 0;
}

static uint32_t send_find (uint32_t start, uint32_t end, uint32_t max)
{
	uint8_t payload[FIND_THREADS_LENGTH];
	put_u32 (payload, start);
	put_u32 (payload + 4, end);
	put_u32 (payload + 8, max);
	used = 0;
	yields = 0;
	cache_count = 0;
	assert (handle_request (42, REQUEST_FIND_THREADS, payload, sizeof payload) == 0);
	assert (output[3] == REPLY_FIND_THREADS && get_u32 (output + 4) == used - HEADER_SIZE);
	assert (used == HEADER_SIZE + FIND_THREADS_HEADER + 4 * get_u32 (output + HEADER_SIZE + 8));
	return get_u32 (output + HEADER_SIZE);
}

static uint32_t find_next (void) { return get_u32 (output + HEADER_SIZE + 4); }
static uint32_t find_count (void) { return get_u32 (output + HEADER_SIZE + 8); }
static uint32_t find_thread (uint32_t index) { return get_u32 (output + HEADER_SIZE + FIND_THREADS_HEADER + 4 * index); }

static void check_find_threads (void)
{
	/* The write check mapped the application area; the second readable range is mapped here. */
	uint8_t *memory = (uint8_t *) 0x50000000;
	uint8_t *process_memory = map_memory (0x14000000, 0x09000000);
	const uint32_t start = 0x50200000, end = start + 0x3000;
	static const uint32_t tags[] = {
		0x100, /* too close to start for a thread to begin inside the range */
		0x31c, /* one word too close */
		0x320, /* the first valid tag: the thread starts at start */
		0x1020, /* in the second chunk */
		0x2ffc, /* the last word */
	};
	for (uint32_t i = 0; i < sizeof tags / sizeof tags[0]; i++)
		put_u32 (memory + 0x200000 + tags[i], THREAD_TAG);
	memcpy (memory + 0x200000 + 0x1802, "tHrD", 4); /* not word aligned */
	put_u32 (memory + 0x200000 + 0x3000, THREAD_TAG); /* at end, outside */

	assert (send_find (start, end, MAX_FIND_THREADS) == ACCESS_OK);
	assert (find_next () == end && find_count () == 3);
	assert (find_thread (0) == start && find_thread (1) == start + 0xd00 && find_thread (2) == start + 0x2cdc);

	/* Stopping at the maximum leaves the rest to be scanned from next on. */
	assert (send_find (start, end, 2) == ACCESS_OK);
	assert (find_count () == 2 && find_next () == start + 0x1024);
	assert (find_thread (0) == start && find_thread (1) == start + 0xd00);
	assert (send_find (find_next (), end, 2) == ACCESS_OK);
	assert (find_count () == 1 && find_next () == end && find_thread (0) == start + 0x2cdc);
	assert (send_find (start, end, 1) == ACCESS_OK);
	assert (find_count () == 1 && find_next () == start + 0x324);

	/* The scan finishing exactly on its last tag reports the end. */
	assert (send_find (start, end, 3) == ACCESS_OK);
	assert (find_count () == 3 && find_next () == end);

	/* Every MiB scanned yields to MCP. */
	assert (send_find (0x50400000, 0x50400000 + 0x100000 - 4, 1) == ACCESS_OK && yields == 0);
	assert (send_find (0x50400000, 0x50400000 + 0x100000, 1) == ACCESS_OK && yields == 1);
	assert (send_find (0x50400000, 0x50400000 + 0x300000, 1) == ACCESS_OK && yields == 3);

	/* The other plain-load range is scanned too, and a whole 64 MiB at once. */
	put_u32 (process_memory + 0x1000 + THREAD_TAG_OFFSET, THREAD_TAG);
	assert (send_find (0x14001000, 0x14002000, 4) == ACCESS_OK);
	assert (find_count () == 1 && find_thread (0) == 0x14001000 && find_next () == 0x14002000);
	assert (send_find (0x54000000, 0x54000000 + MAX_THREAD_SCAN, 1) == ACCESS_OK);
	assert (find_count () == 0 && find_next () == 0x54000000 + MAX_THREAD_SCAN && yields == 64);

	/* Refused: unaligned or empty or inverted or oversized ranges, bad counts, and ranges that are not
	 * wholly inside one range read with plain loads. Nothing is scanned, so unmapped addresses are safe. */
	static const uint32_t refused[][3] = {
		{ start + 2, end, 1 },
		{ start, end + 2, 1 },
		{ start, start, 1 },
		{ end, start, 1 },
		{ 0x50000000, 0x50000000 + MAX_THREAD_SCAN + 4, 1 },
		{ start, end, 0 },
		{ start, end, MAX_FIND_THREADS + 1 },
		{ 0x00001000, 0x00002000, 1 }, /* the kernel range */
		{ 0x00000000, 0x02000000, 1 },
		{ 0x1cfffff0, 0x1d000010, 1 }, /* past the end of a range */
		{ 0x8ffffff0, 0x90000010, 1 },
		{ 0x1d000000, 0x1d001000, 1 }, /* between ranges */
		{ 0x20000000, 0x50001000, 1 }, /* from a gap into a range */
		{ 0x0ffffff0, 0x14000010, 1 },
		{ 0x4ffffff0, 0x50000010, 1 },
		{ 0xfffffff0, 0x00000010, 1 },
	};
	for (uint32_t i = 0; i < sizeof refused / sizeof refused[0]; i++) {
		assert (send_find (refused[i][0], refused[i][1], refused[i][2]) == ACCESS_REFUSED);
		assert (used == HEADER_SIZE + FIND_THREADS_HEADER && find_count () == 0 && yields == 0);
	}

	static const uint32_t bad_lengths[] = { 0, 8, 11, 13, 16 };
	for (uint32_t i = 0; i < sizeof bad_lengths / sizeof bad_lengths[0]; i++) {
		uint8_t payload[16] = { 0 };
		used = 0;
		assert (handle_request (42, REQUEST_FIND_THREADS, payload, bad_lengths[i]) == 0);
		assert (output[3] == EVENT_ERROR && get_u32 (output + HEADER_SIZE) == ERROR_BAD_LENGTH);
	}
	uint8_t payload[FIND_THREADS_LENGTH] = { 0 };
	put_u32 (payload, start);
	put_u32 (payload + 4, end);
	put_u32 (payload + 8, 1);
	fail_send = 1;
	assert (handle_request (42, REQUEST_FIND_THREADS, payload, sizeof payload) == -1);
	fail_send = 0;
}

/* Queues a WriteSd payload as the server receives it after the frame header, and returns its length */
static uint32_t queue_write (const char *path, uint32_t offset, uint32_t data_length)
{
	uint32_t path_length = strlen (path);
	put_u32 (incoming, offset);
	put_u32 (incoming + 4, data_length);
	incoming[8] = path_length;
	memcpy (incoming + SD_WRITE_HEADER, path, path_length);
	for (uint32_t i = 0; i < data_length; i++)
		incoming[SD_WRITE_HEADER + path_length + i] = (uint8_t) (i * 7);
	incoming_length = SD_WRITE_HEADER + path_length + data_length;
	incoming_used = 0;
	used = 0;
	fake_written_length = fake_writes = 0;
	fake_open_mode = 0;
	return incoming_length;
}

/* Root's splash buffers take writes, which the find check's mapping of 0x14000000 lets run on the PC */
static void check_splash_write (void)
{
	static const uint8_t pixel[4] = { 0xff, 0, 0, 0xff };
	used = cache_count = 0;
	assert (send_write (0x17500000, pixel, 4, WRITE_MEMORY_HEADER + 4) == HEADER_SIZE + 4 + 4);
	assert (get_u32 (output + HEADER_SIZE) == ACCESS_OK && !memcmp ((uint8_t *) 0x17500000, pixel, 4));
	used = cache_count = 0;
	assert (send_write (0x17a63ffc, pixel, 4, WRITE_MEMORY_HEADER + 4) == HEADER_SIZE + 4 + 4);
	assert (get_u32 (output + HEADER_SIZE) == ACCESS_OK);
	used = 0;
}

static void check_sd_changes (void)
{
	/* A disconnect in chunk two must not open the live file. */
	uint32_t interrupted = queue_write ("/vol/external01/new.bin", 0, 5000);
	incoming_length--;
	assert (receive_write_sd (42, incoming, interrupted) == -1 && !fake_open_mode && !fake_writes);

	/* A new file, written in chunks */
	expected_file = FSA_SD_VOLUME "/new.bin";
	uint32_t length = queue_write ("/vol/external01/new.bin", 0, 5000);
	assert (receive_write_sd (42, incoming, length) == 0);
	assert (incoming_used == incoming_length && !strcmp (fake_open_mode, "w"));
	assert (fake_writes == 2 && fake_written_length == 5000);
	assert (!memcmp (fake_written, incoming + SD_WRITE_HEADER + 23, 5000));
	assert (output[3] == REPLY_WRITE_SD && get_u32 (output + 4) == 8);
	assert (get_u32 (output + HEADER_SIZE) == LOG_OK && get_u32 (output + HEADER_SIZE + 4) == 5000);

	/* An append at the file's size, and one elsewhere that writes nothing but still reads the data */
	expected_file = FSA_SD_VOLUME "/test.bin";
	length = queue_write ("/vol/external01/test.bin", sizeof fake_file_data - 1, 3);
	assert (receive_write_sd (42, incoming, length) == 0);
	assert (!strcmp (fake_open_mode, "r+") && fake_file_offset == sizeof fake_file_data - 1);
	assert (get_u32 (output + HEADER_SIZE) == LOG_OK);
	assert (get_u32 (output + HEADER_SIZE + 4) == sizeof fake_file_data - 1 + 3);
	length = queue_write ("/vol/external01/test.bin", 2, 3);
	assert (receive_write_sd (42, incoming, length) == 0);
	assert (incoming_used == incoming_length && !fake_writes);
	assert (get_u32 (output + HEADER_SIZE) == LOG_REFUSED && get_u32 (output + HEADER_SIZE + 4) == 0);

	/* A failed write reports the file system's status after reading all the data */
	length = queue_write ("/vol/external01/test.bin", 0, 5000);
	fake_write_error = -0x3001c;
	assert (receive_write_sd (42, incoming, length) == 0);
	fake_write_error = 0;
	assert (incoming_used == incoming_length && fake_writes == 1);
	assert ((int32_t) get_u32 (output + HEADER_SIZE) == -0x3001c);

	/* Only below the card's root */
	static const char *refused[] = { "/vol/external01", "/vol/system/x", "/vol/storage_mlc01/usr/a", "/vol/external01/../x" };
	for (uint32_t i = 0; i < sizeof refused / sizeof refused[0]; i++) {
		length = queue_write (refused[i], 0, 10);
		assert (receive_write_sd (42, incoming, length) == 0);
		assert (incoming_used == incoming_length && !fake_open_mode && !fake_writes);
		assert (get_u32 (output + HEADER_SIZE) == LOG_REFUSED);
	}

	/* A length that does not match the payload, or more data than a request may carry, is discarded */
	length = queue_write ("/vol/external01/new.bin", 0, 10);
	assert (receive_write_sd (42, incoming, length + 1) == -1);
	length = queue_write ("/vol/external01/new.bin", 0, 10);
	put_u32 (incoming + 4, MAX_SD_WRITE + 1);
	assert (receive_write_sd (42, incoming, length) == 0);
	assert (incoming_used == incoming_length && output[3] == EVENT_ERROR);
	assert (get_u32 (output + HEADER_SIZE) == ERROR_BAD_LENGTH);

	/* Remove, make a folder and rename, each confined the same way */
	uint8_t request[REQUEST_BUFFER];
	static const char folder[] = "/vol/external01/apps/new";
	request[0] = sizeof folder - 1;
	memcpy (request + 1, folder, sizeof folder - 1);
	used = 0;
	assert (handle_request (42, REQUEST_MAKE_SD_DIRECTORY, request, sizeof folder) == 0);
	assert (fake_command == 'd' && !strcmp (fake_path, FSA_SD_VOLUME "/apps/new"));
	assert (output[3] == REPLY_MAKE_SD_DIRECTORY && get_u32 (output + 4) == 4 && get_u32 (output + HEADER_SIZE) == LOG_OK);
	used = 0;
	fake_command = 0;
	assert (handle_request (42, REQUEST_REMOVE_SD, request, sizeof folder) == 0);
	assert (fake_command == 'r' && output[3] == REPLY_REMOVE_SD);
	used = 0;
	assert (handle_request (42, REQUEST_REMOVE_SD, request, sizeof folder + 1) == 0);
	assert (output[3] == EVENT_ERROR);
	static const char root[] = "/vol/external01";
	request[0] = sizeof root - 1;
	memcpy (request + 1, root, sizeof root - 1);
	used = 0;
	fake_command = 0;
	assert (handle_request (42, REQUEST_REMOVE_SD, request, sizeof root) == 0);
	assert (!fake_command && get_u32 (output + HEADER_SIZE) == LOG_REFUSED);

	static const char from[] = "/vol/external01/a.txt", to[] = "/vol/external01/b/c.txt";
	request[0] = sizeof from - 1;
	memcpy (request + 1, from, sizeof from - 1);
	request[sizeof from] = sizeof to - 1;
	memcpy (request + 1 + sizeof from, to, sizeof to - 1);
	used = 0;
	assert (handle_request (42, REQUEST_RENAME_SD, request, sizeof from + sizeof to) == 0);
	assert (fake_command == 'm' && !strcmp (fake_path, FSA_SD_VOLUME "/a.txt") && !strcmp (fake_second, FSA_SD_VOLUME "/b/c.txt"));
	assert (output[3] == REPLY_RENAME_SD && (int32_t) get_u32 (output + HEADER_SIZE) == -0x30016);
	static const char outside[] = "/vol/system/x";
	request[sizeof from] = sizeof outside - 1;
	memcpy (request + 1 + sizeof from, outside, sizeof outside - 1);
	used = 0;
	fake_command = 0;
	assert (handle_request (42, REQUEST_RENAME_SD, request, sizeof from + sizeof outside) == 0);
	assert (!fake_command && get_u32 (output + HEADER_SIZE) == LOG_REFUSED);
	used = 0;
	assert (handle_request (42, REQUEST_RENAME_SD, request, sizeof from) == 0);
	assert (output[3] == EVENT_ERROR);
	puts ("SD writes, removes, renames and folders stay below the card's root, read all their data and report the file system's status");
	fake_sd_mounts = 0;
	incoming_length = incoming_used = 0;
	used = 0;
}

static void check_agent_config_failure_safety (void)
{
	static const char path[] = "/vol/external01/wiiu/cafe-debug/agent.cfg";
	uint32_t length = queue_write (path, 0, 32);
	fake_config_mode = 1;
	fake_config_target_exists = 1;
	fake_config_backup_exists = 0;
	fake_config_temp_exists = 0;
	fake_config_renames = 0;

	/* Allocation failure drains the frame but does not open a file or rename the live config. */
	fake_allocation_error = 1;
	assert (receive_write_sd (42, incoming, length) == 0);
	assert (incoming_used == incoming_length && fake_config_renames == 0);
	assert ((int32_t) get_u32 (output + HEADER_SIZE) == -1);
	fake_allocation_error = 0;

	/* A disconnect inside the frame never opens the staging file or moves the live config. */
	length = queue_write (path, 0, 32);
	incoming_length--;
	assert (receive_write_sd (42, incoming, length) == -1);
	assert (fake_config_renames == 0 && !fake_open_mode);

	/* Never truncate an existing reserved staging path whose ownership cannot be established. */
	length = queue_write (path, 0, 32);
	fake_config_temp_exists = 1;
	assert (receive_write_sd (42, incoming, length) == 0);
	assert (incoming_used == incoming_length && fake_config_renames == 0);
	assert (get_u32 (output + HEADER_SIZE) == LOG_REFUSED);

	/* A negative or short stage write is closed and never reaches either commit rename. */
	length = queue_write (path, 0, 32);
	fake_config_temp_exists = 0;
	fake_config_write_error = -0x3001c;
	assert (receive_write_sd (42, incoming, length) == 0);
	assert (incoming_used == incoming_length && fake_config_renames == 0);
	assert ((int32_t) get_u32 (output + HEADER_SIZE) == -0x3001c);
	fake_config_write_error = 0;
	length = queue_write (path, 0, 32);
	fake_config_temp_exists = 0;
	fake_config_short_write = 1;
	assert (receive_write_sd (42, incoming, length) == 0);
	assert (incoming_used == incoming_length && fake_config_renames == 0);
	assert ((int32_t) get_u32 (output + HEADER_SIZE) == -1);
	fake_config_short_write = 0;

	/* A failed close also blocks publication of the staged bytes. */
	length = queue_write (path, 0, 32);
	fake_config_temp_exists = 0;
	fake_config_close_error = -0x3001d;
	assert (receive_write_sd (42, incoming, length) == 0);
	assert (incoming_used == incoming_length && fake_config_renames == 0);
	assert ((int32_t) get_u32 (output + HEADER_SIZE) == -0x3001d);
	fake_config_close_error = 0;

	/* A failed publish restores the original and removes only this request's stage. */
	length = queue_write (path, 0, 32);
	fake_config_rename_error = 2;
	assert (receive_write_sd (42, incoming, length) == 0);
	assert ((int32_t) get_u32 (output + HEADER_SIZE) == -0x3001d);
	assert (fake_config_renames == 3 && fake_config_target_exists && !fake_config_backup_exists && !fake_config_temp_exists);
	fake_config_rename_error = 0;

	/* A successful commit leaves no recovery files. */
	length = queue_write (path, 0, 32);
	fake_config_temp_exists = 0;
	fake_config_renames = 0;
	assert (receive_write_sd (42, incoming, length) == 0);
	assert (get_u32 (output + HEADER_SIZE) == LOG_OK);
	assert (fake_config_renames == 2 && fake_config_target_exists && !fake_config_backup_exists && !fake_config_temp_exists);
	fake_config_mode = 0;
	fake_sd_mounts = 0;
}

int main (void)
{
	uint8_t first_byte;
	/* A client that has not started a frame may keep waiting for an event past the stall limit. */
	incoming[0] = 0x57;
	incoming_length = 1;
	incoming_used = 0;
	fake_recv_release_after = 550;
	fake_recv_calls = 0;
	fake_recv_would_block = 1;
	fake_slept = 0;
	assert (receive (42, &first_byte, 1, 1) == 0 && first_byte == 0x57);
	assert (fake_slept >= RECEIVE_STALL_US);

	/* Once a frame has started, a stalled remainder is dropped after five seconds. */
	incoming_length = 1;
	incoming_used = 0;
	fake_recv_release_after = 0;
	fake_recv_calls = 0;
	fake_slept = 0;
	fake_recv_would_block = 1;
	uint8_t partial_frame[2];
	assert (receive (42, partial_frame, sizeof partial_frame, 0) == -1);
	assert (fake_slept >= RECEIVE_STALL_US && fake_slept <= RECEIVE_STALL_US + POLL_US);

	/* A valid reconnect header replaces the idle client and is consumed exactly once. */
	incoming_length = incoming_used = 0;
	fake_recv_calls = 0;
	fake_recv_would_block = 1;
	fake_accept_result = 43;
	candidate_used = 0;
	candidate_length = HEADER_SIZE;
	put_u16 (candidate_input, FRAME_MAGIC);
	candidate_input[2] = PROTOCOL_VERSION;
	candidate_input[3] = REQUEST_HELLO;
	put_u32 (candidate_input + 4, 0);
	replacement_client = -1;
	replacement_ready = 0;
	uint8_t old_header[HEADER_SIZE];
	assert (receive (42, old_header, sizeof old_header, 1) == -1);
	assert (replacement_ready && replacement_client == 43);
	used = 0;
	fake_recv_would_block = 0;
	assert (serve (43) == 0);
	assert (output[3] == REPLY_HELLO);
	/* A failed nonblocking option closes the candidate instead of serving it. */
	replacement_client = -1;
	replacement_ready = 0;
	fake_accept_result = 43;
	fake_option_error = -1;
	fake_recv_would_block = 0;
	fake_recv_release_after = 1;
	fake_recv_calls = 0;
	candidate_used = candidate_length = 0;
	int closes_before = fake_close_calls;
	assert (receive (42, old_header, sizeof old_header, 1) == -1);
	assert (replacement_client == -1 && fake_close_calls == closes_before + 1);
	fake_option_error = 0;
	fake_recv_would_block = 0;
	fake_recv_release_after = 0;
	fake_recv_calls = 0;

	check_cpu_times ();
	check_write_memory ();
	check_find_threads ();
	check_splash_write ();
	check_sd_changes ();
	check_agent_config_failure_safety ();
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
	put_u32 (bsp_payload, BSP_DRH_RESET);
	used = 0;
	assert (handle_request (42, REQUEST_RESET_DRH, bsp_payload, 4) == 0);
	assert (used == HEADER_SIZE + 4 && output[3] == REPLY_RESET_DRH && get_u32 (output + 4) == 4);
	assert (get_u32 (output + HEADER_SIZE) == 0);
	put_u32 (bsp_payload, 2);
	used = 0;
	assert (handle_request (42, REQUEST_RESET_DRH, bsp_payload, 4) == 0);
	assert ((int32_t) get_u32 (output + HEADER_SIZE) == BSP_WRITE_REFUSED);
	for (uint32_t i = 0; i < sizeof bad_restore_lengths / sizeof bad_restore_lengths[0]; i++) {
		used = 0;
		assert (handle_request (42, REQUEST_RESET_DRH, bsp_payload, bad_restore_lengths[i]) == 0);
		assert (output[3] == EVENT_ERROR && get_u32 (output + HEADER_SIZE) == ERROR_BAD_LENGTH);
	}
	put_u32 (bsp_payload, 1);
	used = 0;
	assert (handle_request (42, REQUEST_SET_FAN_MODE, bsp_payload, 4) == 0);
	assert (used == HEADER_SIZE + 4 && output[3] == REPLY_SET_FAN_MODE && !get_u32 (output + HEADER_SIZE));
	put_u32 (bsp_payload, 2);
	used = 0;
	assert (handle_request (42, REQUEST_SET_FAN_MODE, bsp_payload, 4) == 0);
	assert ((int32_t) get_u32 (output + HEADER_SIZE) == BSP_WRITE_REFUSED);
	for (uint32_t i = 0; i < sizeof bad_restore_lengths / sizeof bad_restore_lengths[0]; i++) {
		used = 0;
		assert (handle_request (42, REQUEST_SET_FAN_MODE, bsp_payload, bad_restore_lengths[i]) == 0);
		assert (output[3] == EVENT_ERROR && get_u32 (output + HEADER_SIZE) == ERROR_BAD_LENGTH);
	}
	used = 0;
	assert (handle_request (42, REQUEST_POWER_OFF, 0, 1) == 0);
	assert (output[3] == EVENT_ERROR && get_u32 (output + HEADER_SIZE) == ERROR_BAD_LENGTH);
	used = 0;
	crash_number = 1;
	fail_send = 1;
	assert (handle_request (42, REQUEST_POWER_OFF, 0, 0) == -1);
	fail_send = 0;
	assert (used == 0 && !shutdown_request && fake_shutdowns == 0);
	/* Healthy requests must report MCP refusal and never arm either hard fallback. */
	crash_number = 0;
	for (uint32_t reboot = 0; reboot < 2; reboot++) {
		uint8_t type = reboot ? REQUEST_RESTART : REQUEST_POWER_OFF;
		power_status = -22;
		used = requested_power = 0;
		assert (handle_request (42, type, 0, 0) == 0);
		assert (requested_power == 1 + reboot && output[3] == EVENT_ERROR);
		assert (get_u32 (output + HEADER_SIZE) == ERROR_POWER_REFUSED && !shutdown_request && !fake_shutdowns);
		power_status = 0;
		used = requested_power = 0;
		assert (handle_request (42, type, 0, 0) == -1);
		assert (requested_power == 1 + reboot && output[3] == (reboot ? REPLY_RESTART : REPLY_POWERING_OFF));
		assert (!shutdown_request && !fake_shutdowns);
	}
	crash_number = 1;
	/* An already selected button must not get a contradictory acknowledgement. */
	shutdown_request = 2;
	used = 0;
	assert (handle_request (42, REQUEST_POWER_OFF, 0, 0) == 0);
	assert (output[3] == EVENT_ERROR && get_u32 (output + HEADER_SIZE) == ERROR_POWER_REFUSED);
	assert (shutdown_request == 2 && !fake_shutdowns);
	/* The screen thread gets the time for a clean end before IOS_Shutdown */
	for (uint32_t reboot = 0; reboot < 2; reboot++) {
		used = fake_shutdowns = fake_slept = shutdown_request = 0;
		assert (handle_request (42, reboot ? REQUEST_RESTART : REQUEST_POWER_OFF, 0, 0) == -1);
		assert (output[3] == (reboot ? REPLY_RESTART : REPLY_POWERING_OFF) && shutdown_request == 1 + reboot);
		assert (fake_shutdowns == 1 && fake_shutdown_type == reboot && fake_slept >= 35000000);
	}
	used = fake_shutdowns = fake_slept = shutdown_request = 0;
	assert (handle_request (42, REQUEST_FORCE_RESTART, 0, 1) == 0);
	assert (output[3] == EVENT_ERROR && get_u32 (output + HEADER_SIZE) == ERROR_BAD_LENGTH);
	used = 0;
	fail_send = 1;
	assert (handle_request (42, REQUEST_FORCE_RESTART, 0, 0) == -1);
	fail_send = 0;
	assert (used == 0 && fake_shutdowns == 0);
	/* Neither the screen thread nor MCP is asked, and only the reply gets time to leave */
	assert (handle_request (42, REQUEST_FORCE_RESTART, 0, 0) == -1);
	assert (used == HEADER_SIZE && output[3] == REPLY_FORCE_RESTART && !shutdown_request);
	assert (fake_shutdowns == 1 && fake_shutdown_type == 1 && fake_slept == RESTART_DELAY_US);
	used = 0;
	assert (handle_request (42, 0x13, 0, 0) == 0);
	assert (output[3] == EVENT_ERROR && get_u32 (output + HEADER_SIZE) == ERROR_UNKNOWN_TYPE);
	used = 0;

	assert (sd_path_allowed ((const uint8_t *) "/vol/external01", 15));
	assert (sd_path_allowed ((const uint8_t *) "/vol/external01/apps/test.rpx", strlen ("/vol/external01/apps/test.rpx")));
	static const char *bad_sd_paths[] = {
		"/vol/system_other",
		"/vol/external010/apps",
		"/vol/external01/../system",
		"/vol/external01/a//b",
		"/vol/external01/./a",
		"/vol/external01/a/",
		"/vol/external01/a\\b",
		"/vol/external01/a\001b",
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
		0x57,
		0x44,
		1,
		0x87,
		0,
		0,
		0,
		40,
		0,
		0,
		0,
		3,
		0,
		0,
		0,
		0,
		2,
		0,
		0,
		0,
		0,
		0,
		0,
		0,
		0x14,
		0,
		0,
		0,
		0x1d,
		0,
		0,
		0,
		0,
		0,
		0,
		1,
		0x50,
		0,
		0,
		0,
		0x90,
		0,
		0,
		0,
		0,
		0,
		0,
		1,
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
		0x57,
		0x44,
		1,
		0x88,
		0,
		0,
		0,
		16,
		0,
		0,
		0,
		2,
		0xff,
		0xff,
		0xff,
		0xb3,
		0,
		0,
		0,
		3,
		0,
		0,
		0,
		8,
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
	puts ("power requests: clean refusal, acceptance and crash watchdog passed");
	puts ("memory writes are confined to the application area and read back");
	puts ("thread scans stay inside one plain-load range, stop at the count and yield");
	puts ("CPU idle times are read only from tagged contexts inside the application area");
	puts ("agent range policy and diagnostic wire replies passed");
	return 0;
}
