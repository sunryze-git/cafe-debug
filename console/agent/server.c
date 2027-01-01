/* The TCP server of docs/protocol.md: serves one client at a time on SERVER_PORT in a thread of its own, so
 * that it keeps answering after the PowerPC crashed. */
#include "server.h"
#include "bsp.h"
#include "config.h"
#include "fsa.h"
#include "mcp.h"
#include "net.h"
#include "protocol.h"
#include "shared.h"
#include "led.h"

#ifndef AGENT_BUILD_ID
#define AGENT_BUILD_ID "development"
#endif
#define AGENT_NAME "cafe-debug iosu agent ipx build:" AGENT_BUILD_ID
#define LISTEN_BACKLOG 1
#define POLL_US 10000
#define RECEIVE_STALL_US 5000000
#define CANDIDATE_STALL_US 2000000
#define RETRY_US 1000000
#define RESTART_DELAY_US 200000
/* More than the screen thread waits for MCP to store a crash's logs and then for a clean end */
#define SHUTDOWN_LIMIT_US 40000000
#define REWRITE_WAIT_US 1000
#define CHUNK_SIZE 0x1000
#define CACHE_LINE 32
#define READ_MEMORY_LENGTH 8
#define WRITE_MEMORY_HEADER 8
#define FIND_THREADS_LENGTH 12
#define FIND_THREADS_HEADER 12

#define SYSTEM_LOGS "/vol/system/logs/"
#define MAX_LOG_NAME 8
#define MAX_LOG_DIGITS 3
#define MAX_LOG_ENTRIES 256
#define MAX_DIRECTORY_READS 1024
#define LOG_ENTRY_SIZE (4 + 2 * FSA_STAT_TIME_SIZE + 1 + MAX_LOG_NAME)
#define READ_LOG_HEADER 9
#define LOG_REQUEST_BUFFER (READ_LOG_HEADER + MAX_LOG_NAME)
#define LOG_CHUNK 0x1000
#define MAX_SD_PATH 255
#define SD_LIST_LIMIT 16
#define SD_LIST_HEADER 7
#define SD_READ_HEADER 9
#define SD_WRITE_HEADER 9
#define AGENT_CONFIG_PATH FSA_SD_VOLUME CONFIG_PATH
#define AGENT_CONFIG_TEMP AGENT_CONFIG_PATH ".new"
#define AGENT_CONFIG_BACKUP AGENT_CONFIG_PATH ".bak"
/* The longest request the buffer holds is a RenameSd with two paths */
#define REQUEST_BUFFER (2 + 2 * MAX_SD_PATH)
#define SD_ENTRY_MAX (4 + 4 + 1 + MAX_SD_PATH)
#define SD_LIST_BUFFER (12 + SD_LIST_LIMIT * SD_ENTRY_MAX)

/* An OSThread carries the tag "tHrD" at offset 0x320 (docs/protocol.md, FindThreads) */
#define THREAD_TAG 0x74487244
#define THREAD_TAG_OFFSET 0x320
#define THREAD_YIELD_BYTES 0x100000
#define THREAD_YIELD_US 1000

/*
 * Cafe OS keeps one idle OSContext per core, tagged "iDlEcNtX", three in a row in coreinit's data,
 * and adds the time the core spends idle to coretime[core]. They sit at 0x10055e90 in the coreinit this was measured on; elsewhere the
 * start of the PowerPC application area is searched. That area, [0x10000000, 0x50000000), is read at
 * physical effective + 0x40000000.
 */
#define CPU_CORES 3
#define CPU_KNOWN_CONTEXTS 0x10055e90
#define CPU_SEARCH_START 0x10000000
#define CPU_SEARCH_END 0x10100000
#define CPU_TAG_ALIGNMENT 0x10
#define CPU_IDLE_CONTEXT_BYTES 0x320
#define CPU_CORETIME_OFFSET 0x2e0
#define CPU_STARTTIME_OFFSET 0x2f8
#define CPU_TIMES_BYTES 0x20
#define CPU_APP_EFFECTIVE_START 0x10000000
#define CPU_APP_EFFECTIVE_END 0x50000000
#define CPU_APP_PHYSICAL_DELTA 0x40000000
#define CPU_READ_ATTEMPTS 4
#define CPU_CORE_REPLY 20

typedef enum {
	METHOD_KERNEL = 0,
	METHOD_LOADS = 1,
} ReadMethod;

typedef struct {
	uint32_t start, end;
	ReadMethod method;
} Range;

static const Range readable_ranges[] = {
	{ 0x00000000, 0x02000000, METHOD_KERNEL },
	{ 0x14000000, 0x1d000000, METHOD_LOADS },
	{ 0x50000000, 0x90000000, METHOD_LOADS },
};

/*
 * The IOSU kernel maps 0x28000000..0xd0000000 read/write and cacheable for MCP. Writes are limited to
 * the application area, and to root's splash buffers for the TV and the GamePad, where they were measured
 * during a title switch.
 */
static const Range writable_ranges[] = {
	{ 0x17500000, 0x17a64000, METHOD_LOADS },
	{ 0x50000000, 0x90000000, METHOD_LOADS },
};

static int listener;
static int replacement_client = -1;
static uint8_t replacement_header[HEADER_SIZE];
static uint32_t replacement_header_used;
static uint32_t replacement_stalled;
static int replacement_ready;
static int prepare_client (int client);
static uint32_t announced_crash;
static uint8_t chunk[CHUNK_SIZE];
/* The server answers one request at a time. */
static union {
	char report_text[REPORT_TEXT];
	uint8_t log_list[4 + MAX_LOG_ENTRIES * LOG_ENTRY_SIZE];
} large_reply;
static char log_path[sizeof SYSTEM_LOGS + MAX_LOG_NAME];
static uint8_t sd_list[SD_LIST_BUFFER];
static uint8_t thread_reply[FIND_THREADS_HEADER + 4 * MAX_FIND_THREADS];
/* The SD card as the PC names it; sd_path holds the request's path with it replaced by FSA_SD_VOLUME */
static const char sd_root[] = "/vol/external01";
static char sd_path[MAX_SD_PATH + sizeof FSA_SD_VOLUME - sizeof sd_root + 1];
static char sd_rename_from[sizeof sd_path];
static int sd_on_card;

static const Range *find_in (const Range *ranges, uint32_t count, uint32_t address, uint32_t length)
{
	for (uint32_t i = 0; i < count; i++) {
		const Range *range = &ranges[i];
		if (address >= range->start && address < range->end && length <= range->end - address)
			return range;
	}
	return 0;
}

static const Range *find_range (uint32_t address, uint32_t length)
{
	return find_in (readable_ranges, sizeof readable_ranges / sizeof readable_ranges[0], address, length);
}

static const Range *find_writable (uint32_t address, uint32_t length)
{
	return find_in (writable_ranges, sizeof writable_ranges / sizeof writable_ranges[0], address, length);
}

static void read_through_kernel (uint32_t address, uint8_t *out, uint32_t length)
{
	uint32_t word_address = 0;
	uint32_t word = 0;
	int loaded = 0;
	for (uint32_t i = 0; i < length; i++) {
		uint32_t byte_address = address + i;
		if (!loaded || (byte_address & ~3u) != word_address) {
			word_address = byte_address & ~3u;
			word = kernel_command (KERNEL_READ32, word_address, 0, 0);
			loaded = 1;
		}
		out[i] = word >> (8 * (3 - (byte_address & 3)));
	}
}

/* The cache lines covering [address, address + length) */
static void line_span (uint32_t address, uint32_t length, uint32_t *first, uint32_t *size)
{
	*first = address & ~(CACHE_LINE - 1u);
	*size = ((address + length + CACHE_LINE - 1) & ~(CACHE_LINE - 1u)) - *first;
}

static void read_through_loads (uint32_t address, uint8_t *out, uint32_t length)
{
	uint32_t first_line, span;
	line_span (address, length, &first_line, &span);
	invalidate_dcache ((const volatile void *) first_line, span);
	const volatile uint8_t *memory = (const volatile uint8_t *) address;
	for (uint32_t i = 0; i < length; i++)
		out[i] = memory[i];
}

static void read_memory (const Range *range, uint32_t address, uint8_t *out, uint32_t length)
{
	if (range->method == METHOD_KERNEL)
		read_through_kernel (address, out, length);
	else
		read_through_loads (address, out, length);
}

/*
 * Stores the words, then cleans them out of MCP's cache and reads them back from RAM. The lines are
 * invalidated first so that cleaning cannot write back stale bytes around the stored words.
 */
static void write_through_stores (uint32_t address, const uint8_t *data, uint32_t length, uint8_t *readback)
{
	uint32_t first_line, span;
	line_span (address, length, &first_line, &span);
	invalidate_dcache ((const volatile void *) first_line, span);
	volatile uint32_t *memory = (volatile uint32_t *) address;
	for (uint32_t i = 0; i < length / 4; i++) {
		uint32_t word;
		uint8_t *bytes = (uint8_t *) &word;
		for (uint32_t j = 0; j < 4; j++)
			bytes[j] = data[4 * i + j];
		memory[i] = word;
	}
	flush_dcache ((const volatile void *) first_line, span);
	read_through_loads (address, readback, length);
}

/*
 * Writes the address of every OSThread whose tag lies in [start, end) into out as big-endian words, at
 * most max of them. The tag must be far enough from start for the thread to begin inside the range.
 * next is where the scan stopped: end, or the first address not yet scanned.
 */
static uint32_t find_threads (uint32_t start, uint32_t end, uint32_t max, uint8_t *out, uint32_t *next)
{
	uint32_t count = 0;
	uint32_t since_yield = 0;
	for (uint32_t address = start; address < end;) {
		uint32_t part = end - address < CHUNK_SIZE ? end - address : CHUNK_SIZE;
		read_through_loads (address, chunk, part);
		for (uint32_t offset = 0; offset < part; offset += 4) {
			uint32_t tag = address + offset;
			if (get_u32 (chunk + offset) != THREAD_TAG || tag - start < THREAD_TAG_OFFSET)
				continue;
			put_u32 (out + 4 * count++, tag - THREAD_TAG_OFFSET);
			if (count == max) {
				*next = tag + 4;
				return count;
			}
		}
		address += part;
		since_yield += part;
		if (since_yield >= THREAD_YIELD_BYTES) {
			mcp_usleep (THREAD_YIELD_US);
			since_yield = 0;
		}
	}
	*next = end;
	return count;
}

typedef void (*ReadFunction) (uint32_t address, uint8_t *out, uint32_t length);

static const uint8_t idle_tag[8] = { 'i', 'D', 'l', 'E', 'c', 'N', 't', 'X' };

/* Where the idle context of a core is readable, or a CPU_ status explaining why not */
static uint32_t idle_context_address (uint32_t first, uint32_t core, uint32_t *physical)
{
	uint32_t effective = first + core * CPU_IDLE_CONTEXT_BYTES;
	if (first < CPU_APP_EFFECTIVE_START || first >= CPU_APP_EFFECTIVE_END
	    || effective > CPU_APP_EFFECTIVE_END - CPU_IDLE_CONTEXT_BYTES)
		return CPU_NOT_FOUND;
	*physical = effective + CPU_APP_PHYSICAL_DELTA;
	return find_range (*physical, CPU_IDLE_CONTEXT_BYTES) ? CPU_OK : CPU_UNREADABLE;
}

static int has_idle_tag (const uint8_t *bytes)
{
	for (uint32_t i = 0; i < sizeof idle_tag; i++) {
		if (bytes[i] != idle_tag[i])
			return 0;
	}
	return 1;
}

/* Whether all cores' idle contexts are readable from first and carry the tag */
static int idle_contexts_at (uint32_t first, ReadFunction read_loads)
{
	for (uint32_t core = 0; core < CPU_CORES; core++) {
		uint32_t physical;
		uint8_t tag[sizeof idle_tag];
		if (idle_context_address (first, core, &physical) != CPU_OK)
			return 0;
		read_loads (physical, tag, sizeof tag);
		if (!has_idle_tag (tag))
			return 0;
	}
	return 1;
}

/* The address of core 0's idle context, or 0. Tries the last one found, the known one, then searches. */
static uint32_t locate_idle_contexts (ReadFunction read_loads)
{
	static uint32_t found;
	if (found && idle_contexts_at (found, read_loads))
		return found;
	found = 0;
	if (idle_contexts_at (CPU_KNOWN_CONTEXTS, read_loads))
		return found = CPU_KNOWN_CONTEXTS;
	for (uint32_t block = CPU_SEARCH_START; block < CPU_SEARCH_END; block += CHUNK_SIZE) {
		read_loads (block + CPU_APP_PHYSICAL_DELTA, chunk, CHUNK_SIZE);
		for (uint32_t offset = 0; offset < CHUNK_SIZE; offset += CPU_TAG_ALIGNMENT) {
			if (has_idle_tag (chunk + offset) && idle_contexts_at (block + offset, read_loads))
				return found = block + offset;
		}
	}
	return 0;
}

/*
 * One core's idle time: coretime[core] and starttime of its idle context, in PowerPC timebase
 * ticks. starttime is nonzero while the idle context is running; its running part is not yet in
 * coretime. The pair is read until two reads agree, since the kernel updates it from the core.
 */
static uint32_t read_idle_times (uint32_t first, uint32_t core, ReadFunction read_loads,
				 uint64_t *coretime, uint64_t *start)
{
	uint32_t context;
	uint32_t status = idle_context_address (first, core, &context);
	if (status != CPU_OK)
		return status;
	uint8_t tag[sizeof idle_tag];
	read_loads (context, tag, sizeof tag);
	if (!has_idle_tag (tag))
		return CPU_BAD_TAG;
	uint8_t reads[2][CPU_TIMES_BYTES];
	for (uint32_t attempt = 0; attempt < CPU_READ_ATTEMPTS; attempt++) {
		read_loads (context + CPU_CORETIME_OFFSET, reads[0], CPU_TIMES_BYTES);
		read_loads (context + CPU_CORETIME_OFFSET, reads[1], CPU_TIMES_BYTES);
		uint32_t same = 1;
		for (uint32_t i = 0; i < CPU_TIMES_BYTES; i++)
			same &= reads[0][i] == reads[1][i];
		if (!same)
			continue;
		const uint8_t *slot = reads[0] + core * 8;
		*coretime = (uint64_t) get_u32 (slot) << 32 | get_u32 (slot + 4);
		const uint8_t *begun = reads[0] + (CPU_STARTTIME_OFFSET - CPU_CORETIME_OFFSET);
		*start = (uint64_t) get_u32 (begun) << 32 | get_u32 (begun + 4);
		return CPU_OK;
	}
	return CPU_UNSTABLE;
}

/* One 20-byte reply entry per core: u32 status, u64 coretime, u64 starttime */
static void cpu_times (uint8_t *reply, ReadFunction read_loads)
{
	uint32_t first = locate_idle_contexts (read_loads);
	for (uint32_t core = 0; core < CPU_CORES; core++) {
		uint8_t *entry = reply + core * CPU_CORE_REPLY;
		uint64_t coretime = 0, start = 0;
		uint32_t status = first ? read_idle_times (first, core, read_loads, &coretime, &start)
					: CPU_NOT_FOUND;
		if (status != CPU_OK)
			coretime = start = 0;
		put_u32 (entry, status);
		put_u32 (entry + 4, coretime >> 32);
		put_u32 (entry + 8, coretime);
		put_u32 (entry + 12, start >> 32);
		put_u32 (entry + 16, start);
	}
}

static int send_header (int client, uint8_t type, uint32_t payload_length)
{
	uint8_t header[HEADER_SIZE];
	put_u16 (header, FRAME_MAGIC);
	header[2] = PROTOCOL_VERSION;
	header[3] = type;
	put_u32 (header + 4, payload_length);
	return net_send_all (client, header, sizeof header);
}

/* A frame whose payload starts with a word, then continues with tail_length bytes the caller sends */
static int send_with_word (int client, uint8_t type, uint32_t word, uint32_t tail_length)
{
	uint8_t start[HEADER_SIZE + 4];
	put_u16 (start, FRAME_MAGIC);
	start[2] = PROTOCOL_VERSION;
	start[3] = type;
	put_u32 (start + 4, 4 + tail_length);
	put_u32 (start + HEADER_SIZE, word);
	return net_send_all (client, start, sizeof start);
}

static int send_error (int client, uint32_t code)
{
	return send_with_word (client, EVENT_ERROR, code, 0);
}

static int announce_crash (int client)
{
	uint32_t number = crash_number;
	if (number == announced_crash)
		return 0;
	announced_crash = number;
	return send_with_word (client, EVENT_CRASH, number, 0);
}

/* A queued client must send a valid frame header before it can replace an idle client. */
static int check_replacement (void)
{
	if (replacement_client < 0) {
		int candidate = net_accept (listener);
		if (candidate < 0)
			return 0;
		if (prepare_client (candidate) < 0) {
			net_close (candidate);
			return 0;
		}
		replacement_client = candidate;
		replacement_header_used = 0;
		replacement_stalled = 0;
	}

	int count = net_recv (replacement_client, replacement_header + replacement_header_used,
			      sizeof replacement_header - replacement_header_used);
	if (count == NET_WOULD_BLOCK) {
		replacement_stalled += POLL_US;
		if (replacement_stalled < CANDIDATE_STALL_US)
			return 0;
	} else if (count > 0) {
		replacement_header_used += count;
		replacement_stalled = 0;
		if (replacement_header_used == sizeof replacement_header
		    && get_u16 (replacement_header) == FRAME_MAGIC
		    && replacement_header[2] == PROTOCOL_VERSION
		    && get_u32 (replacement_header + 4) <= MAX_PAYLOAD) {
			replacement_ready = 1;
			return 1;
		}
		if (replacement_header_used < sizeof replacement_header)
			return 0;
	}

	net_close (replacement_client);
	replacement_client = -1;
	replacement_header_used = 0;
	replacement_stalled = 0;
	return 0;
}

/* 0 when length bytes arrived, -1 when the client is gone or a valid replacement arrived */
static int receive (int client, void *buffer, uint32_t length, int allow_idle)
{
	uint8_t *bytes = buffer;
	uint32_t stalled = 0;
	int partial = !allow_idle;
	while (length) {
		int count = net_recv (client, bytes, length);
		if (count == NET_WOULD_BLOCK) {
			if (announce_crash (client) < 0)
				return -1;
			if (allow_idle && !partial && client != replacement_client && check_replacement ())
				return -1;
			if (partial && stalled >= RECEIVE_STALL_US)
				return -1;
			if (partial)
				stalled += POLL_US;
			mcp_usleep (POLL_US);
			continue;
		}
		if (count <= 0)
			return -1;
		bytes += count;
		length -= count;
		partial = 1;
		stalled = 0;
	}
	return 0;
}

static int discard (int client, uint32_t length)
{
	while (length) {
		uint32_t part = length < sizeof chunk ? length : sizeof chunk;
		if (receive (client, chunk, part, 0) < 0)
			return -1;
		length -= part;
	}
	return 0;
}

static int handle_hello (int client)
{
	static const char name[] = AGENT_NAME;
	if (send_with_word (client, REPLY_HELLO, PROTOCOL_VERSION << 16, sizeof name - 1) < 0)
		return -1;
	return net_send_all (client, name, sizeof name - 1);
}

static int handle_memory_regions (int client)
{
	uint32_t count = sizeof readable_ranges / sizeof readable_ranges[0];
	if (send_with_word (client, REPLY_MEMORY_REGIONS, count, count * 12) < 0)
		return -1;
	for (uint32_t i = 0; i < count; i++) {
		uint8_t entry[12];
		put_u32 (entry, readable_ranges[i].start);
		put_u32 (entry + 4, readable_ranges[i].end);
		put_u32 (entry + 8, readable_ranges[i].method);
		if (net_send_all (client, entry, sizeof entry) < 0)
			return -1;
	}
	return 0;
}

static int handle_cpu_times (int client)
{
	uint8_t reply[CPU_CORES * CPU_CORE_REPLY];
	cpu_times (reply, read_through_loads);
	if (send_with_word (client, REPLY_CPU_TIMES, CPU_CORES, sizeof reply) < 0)
		return -1;
	return net_send_all (client, reply, sizeof reply);
}

static int handle_read_bsp (int client, const uint8_t *payload)
{
	uint8_t value[BSP_READ_MAX];
	uint32_t length = 0;
	int status = bsp_read (get_u32 (payload), value, &length);
	if (status)
		return send_with_word (client, REPLY_READ_BSP, (uint32_t) status, 0);
	if (length > sizeof value)
		return send_error (client, ERROR_BAD_LENGTH);
	if (send_with_word (client, REPLY_READ_BSP, 0, length) < 0)
		return -1;
	return net_send_all (client, value, length);
}

static int handle_pulse_led (int client, const uint8_t *payload)
{
	uint32_t ticket = 0;
	int status = led_pulse (get_u32 (payload), get_u32 (payload + 4), &ticket);
	uint8_t reply[8];
	put_u32 (reply, (uint32_t) status);
	put_u32 (reply + 4, status ? 0 : ticket);
	if (send_header (client, REPLY_PULSE_LED, sizeof reply) < 0)
		return -1;
	return net_send_all (client, reply, sizeof reply);
}

static int handle_restore_led (int client, const uint8_t *payload)
{
	int status = led_pulse_restore (get_u32 (payload));
	return send_with_word (client, REPLY_RESTORE_LED, (uint32_t) status, 0);
}

static int handle_reset_drh (int client, const uint8_t *payload)
{
	int status = bsp_reset_drh (get_u32 (payload));
	return send_with_word (client, REPLY_RESET_DRH, (uint32_t) status, 0);
}

static int handle_set_fan_mode (int client, const uint8_t *payload)
{
	int status = bsp_set_fan_mode (get_u32 (payload));
	return send_with_word (client, REPLY_SET_FAN_MODE, (uint32_t) status, 0);
}

static int handle_bsp_led_status (int client)
{
	LedPulseStatus status;
	led_pulse_status (&status);
	uint8_t reply[24];
	put_u32 (reply, status.ticket);
	put_u32 (reply + 4, status.state);
	put_u32 (reply + 8, (uint32_t) status.error);
	put_u32 (reply + 12, status.color);
	put_u32 (reply + 16, status.original);
	put_u32 (reply + 20, status.duration_ms);
	if (send_header (client, REPLY_BSP_LED_STATUS, sizeof reply) < 0)
		return -1;
	return net_send_all (client, reply, sizeof reply);
}

static int handle_read_memory (int client, const uint8_t *payload)
{
	uint32_t address = get_u32 (payload);
	uint32_t length = get_u32 (payload + 4);
	if (length > MAX_READ)
		return send_error (client, ERROR_BAD_LENGTH);
	const Range *range = find_range (address, length);
	if (!range)
		return send_with_word (client, REPLY_READ_MEMORY, READ_REFUSED, 0);
	if (send_with_word (client, REPLY_READ_MEMORY, READ_OK, length) < 0)
		return -1;
	while (length) {
		uint32_t part = length < sizeof chunk ? length : sizeof chunk;
		read_memory (range, address, chunk, part);
		if (net_send_all (client, chunk, part) < 0)
			return -1;
		address += part;
		length -= part;
	}
	return 0;
}

static int handle_write_memory (int client, const uint8_t *payload, uint32_t length)
{
	if (length < WRITE_MEMORY_HEADER)
		return send_error (client, ERROR_BAD_LENGTH);
	uint32_t address = get_u32 (payload);
	uint32_t count = get_u32 (payload + 4);
	if (length - WRITE_MEMORY_HEADER != count)
		return send_error (client, ERROR_BAD_LENGTH);
	if (count < 4 || count > MAX_WRITE || count % 4 || address % 4 || !find_writable (address, count))
		return send_with_word (client, REPLY_WRITE_MEMORY, ACCESS_REFUSED, 0);
	uint8_t readback[MAX_WRITE];
	write_through_stores (address, payload + WRITE_MEMORY_HEADER, count, readback);
	if (send_with_word (client, REPLY_WRITE_MEMORY, ACCESS_OK, count) < 0)
		return -1;
	return net_send_all (client, readback, count);
}

static int thread_scan_allowed (uint32_t start, uint32_t end, uint32_t max)
{
	if (start % 4 || end % 4 || end <= start || end - start > MAX_THREAD_SCAN
	    || max < 1 || max > MAX_FIND_THREADS)
		return 0;
	const Range *range = find_range (start, end - start);
	return range && range->method == METHOD_LOADS;
}

static int handle_find_threads (int client, const uint8_t *payload)
{
	uint32_t start = get_u32 (payload);
	uint32_t end = get_u32 (payload + 4);
	uint32_t max = get_u32 (payload + 8);
	uint32_t next = start;
	uint32_t count = 0;
	uint32_t status = ACCESS_REFUSED;
	if (thread_scan_allowed (start, end, max)) {
		status = ACCESS_OK;
		count = find_threads (start, end, max, thread_reply + FIND_THREADS_HEADER, &next);
	}
	put_u32 (thread_reply, status);
	put_u32 (thread_reply + 4, next);
	put_u32 (thread_reply + 8, count);
	uint32_t used = FIND_THREADS_HEADER + 4 * count;
	if (send_header (client, REPLY_FIND_THREADS, used) < 0)
		return -1;
	return net_send_all (client, thread_reply, used);
}

static int handle_led_status (int client)
{
	uint8_t payload[16];
	put_u32 (payload, led_state);
	put_u32 (payload + 4, (uint32_t) led_last_error);
	put_u32 (payload + 8, led_transitions);
	put_u32 (payload + 12, led_value);
	if (send_header (client, REPLY_LED_STATUS, sizeof payload) < 0)
		return -1;
	return net_send_all (client, payload, sizeof payload);
}

/* The screen thread may be rewriting block.text: copy until it was not */
static uint32_t copy_report (uint32_t *number)
{
	for (;;) {
		uint32_t revision = text_revision;
		if (revision & 1) {
			mcp_usleep (REWRITE_WAIT_US);
			continue;
		}
		compiler_barrier ();
		*number = crash_number;
		uint32_t length = block.text_length < REPORT_TEXT ? block.text_length : REPORT_TEXT;
		for (uint32_t i = 0; i < length; i++)
			large_reply.report_text[i] = block.text[i];
		compiler_barrier ();
		if (text_revision == revision)
			return length;
	}
}

static int handle_crash_report (int client)
{
	uint32_t number;
	uint32_t length = copy_report (&number);
	if (send_with_word (client, REPLY_CRASH_REPORT, number, length) < 0)
		return -1;
	return net_send_all (client, large_reply.report_text, length);
}

static int is_digit (uint8_t character)
{
	return character >= '0' && character <= '9';
}

static int name_is (const uint8_t *name, uint32_t length, const char *expected)
{
	uint32_t i = 0;
	while (i < length && expected[i] && name[i] == (uint8_t) expected[i])
		i++;
	return i == length && !expected[i];
}

/* meta.bin, or up to MAX_LOG_DIGITS digits and .log or .dsc: the files MCP stores its fatal logs in */
static int log_name_allowed (const uint8_t *name, uint32_t length)
{
	if (name_is (name, length, "meta.bin"))
		return 1;
	uint32_t digits = 0;
	while (digits < length && is_digit (name[digits]))
		digits++;
	if (digits == 0 || digits > MAX_LOG_DIGITS)
		return 0;
	return name_is (name + digits, length - digits, ".log")
	       || name_is (name + digits, length - digits, ".dsc");
}

static uint32_t entry_name_length (const FsaEntry *entry)
{
	uint32_t length = 0;
	while (length < FSA_NAME_SIZE && entry->name[length])
		length++;
	return length;
}

static uint32_t write_log_entry (uint8_t *out, const FsaEntry *entry, uint32_t name_length)
{
	uint32_t offset = 0;
	put_u32 (out, fsa_stat_word (entry->stat, FSA_STAT_LENGTH));
	offset += 4;
	for (uint32_t i = 0; i < FSA_STAT_TIME_SIZE; i++)
		out[offset++] = entry->stat[FSA_STAT_CREATED + i];
	for (uint32_t i = 0; i < FSA_STAT_TIME_SIZE; i++)
		out[offset++] = entry->stat[FSA_STAT_MODIFIED + i];
	out[offset++] = name_length;
	for (uint32_t i = 0; i < name_length; i++)
		out[offset++] = entry->name[i];
	return offset;
}

/* Read access is confined to canonical paths below known storage mounts. */
static int sd_path_allowed (const uint8_t *path, uint32_t length)
{
	static const struct {
		const char *path;
		uint32_t length;
	} roots[] = {
		{ sd_root, sizeof sd_root - 1 },
		{ "/vol/storage_mlc01", sizeof "/vol/storage_mlc01" - 1 },
		{ "/vol/storage_usb01", sizeof "/vol/storage_usb01" - 1 },
		{ "/vol/system", sizeof "/vol/system" - 1 },
		{ "/vol/system_slc", sizeof "/vol/system_slc" - 1 },
		{ "/vol/storage_slccmpt01", sizeof "/vol/storage_slccmpt01" - 1 },
	};
	uint32_t prefix_length = 0;
	if (length > MAX_SD_PATH)
		return 0;
	for (uint32_t root = 0; root < sizeof roots / sizeof roots[0]; root++) {
		uint32_t n = roots[root].length;
		uint32_t i = 0;
		while (i < n && i < length && path[i] == (uint8_t) roots[root].path[i])
			i++;
		if (i == n && length >= n && (length == n || path[n] == '/')) {
			prefix_length = n;
			break;
		}
	}
	if (!prefix_length)
		return 0;
	if (length == prefix_length)
		return 1;
	if (path[prefix_length] != '/')
		return 0;
	uint32_t component = prefix_length + 1;
	if (component == length)
		return 0;
	for (uint32_t i = component; i <= length; i++) {
		if (i < length && (path[i] < 0x20 || path[i] > 0x7e || path[i] == '\\'))
			return 0;
		if (i == length || path[i] == '/') {
			uint32_t component_length = i - component;
			if (!component_length || (component_length == 1 && path[component] == '.')
			    || (component_length == 2 && path[component] == '.' && path[component + 1] == '.'))
				return 0;
			component = i + 1;
		}
	}
	return 1;
}

static int sd_entry_name_allowed (const FsaEntry *entry, uint32_t length)
{
	if (!length || length > MAX_SD_PATH)
		return 0;
	if ((length == 1 && entry->name[0] == '.')
	    || (length == 2 && entry->name[0] == '.' && entry->name[1] == '.'))
		return 0;
	for (uint32_t i = 0; i < length; i++)
		if ((uint8_t) entry->name[i] < 0x20 || (uint8_t) entry->name[i] > 0x7e
		    || entry->name[i] == '/' || entry->name[i] == '\\')
			return 0;
	return 1;
}

static int copy_sd_path (const uint8_t *bytes, uint32_t length)
{
	if (!sd_path_allowed (bytes, length))
		return 0;
	uint32_t from = 0, to = 0;
	while (from < sizeof sd_root - 1 && from < length && bytes[from] == (uint8_t) sd_root[from])
		from++;
	sd_on_card = from == sizeof sd_root - 1;
	if (sd_on_card)
		for (; to < sizeof FSA_SD_VOLUME - 1; to++)
			sd_path[to] = FSA_SD_VOLUME[to];
	else
		from = 0;
	for (; from < length; from++)
		sd_path[to++] = bytes[from];
	sd_path[to] = 0;
	return 1;
}

/* A failed mount is normal, as MochaPayload mounts the card at boot; opening the path reports what matters */
static int open_fsa_for_path (Fsa *fsa)
{
	int status = fsa_open (fsa);
	if (!status && sd_on_card)
		fsa_mount_sd (fsa);
	return status;
}

static int handle_list_sd (int client, const uint8_t *payload, uint32_t length)
{
	if (length < SD_LIST_HEADER)
		return send_error (client, ERROR_BAD_LENGTH);
	uint32_t offset = get_u32 (payload);
	uint32_t path_length = payload[6];
	if (length != SD_LIST_HEADER + path_length || get_u16 (payload + 4) != SD_LIST_LIMIT)
		return send_error (client, ERROR_BAD_LENGTH);
	if (offset > 0xffffffffu - SD_LIST_LIMIT - 1
	    || !copy_sd_path (payload + SD_LIST_HEADER, path_length)) {
		put_u32 (sd_list, LOG_REFUSED);
		put_u32 (sd_list + 4, 0xffffffffu);
		put_u32 (sd_list + 8, 0);
		if (send_header (client, REPLY_LIST_SD, 12) < 0)
			return -1;
		return net_send_all (client, sd_list, 12);
	}
	Fsa fsa;
	int status = open_fsa_for_path (&fsa);
	int directory = -1;
	if (!status)
		status = fsa_open_directory (&fsa, sd_path, &directory);
	uint32_t count = 0;
	uint32_t skipped = 0;
	uint32_t used = 12;
	int more = 0;
	uint32_t reads = 0;
	FsaEntry entry;
	if (!status) {
		for (; reads < MAX_DIRECTORY_READS; reads++) {
			int read_status = fsa_read_directory (&fsa, directory, &entry);
			if (read_status == FSA_STATUS_END_OF_DIRECTORY)
				break;
			if (read_status) {
				status = read_status;
				break;
			}
			uint32_t name_length = entry_name_length (&entry);
			if (!sd_entry_name_allowed (&entry, name_length))
				continue;
			if (skipped < offset) {
				skipped++;
				continue;
			}
			if (count == SD_LIST_LIMIT) {
				more = 1;
				break;
			}
			uint8_t *out = sd_list + used;
			put_u32 (out, fsa_stat_word (entry.stat, FSA_STAT_LENGTH));
			put_u32 (out + 4, (fsa_stat_word (entry.stat, FSA_STAT_FLAGS) & FSA_FLAG_DIRECTORY) ? 1 : 0);
			out[8] = name_length;
			for (uint32_t i = 0; i < name_length; i++)
				out[9 + i] = entry.name[i];
			used += 9 + name_length;
			count++;
		}
		if (!status && reads == MAX_DIRECTORY_READS) {
			int read_status = fsa_read_directory (&fsa, directory, &entry);
			if (read_status != FSA_STATUS_END_OF_DIRECTORY)
				status = read_status ? read_status : -1;
		}
		fsa_close_directory (&fsa, directory);
	}
	if (fsa.buffer)
		fsa_close (&fsa);
	if (more && offset > 0xffffffffu - count)
		status = -1;
	if (status) {
		count = 0;
		used = 12;
		more = 0;
	}
	put_u32 (sd_list, status ? (uint32_t) status : LOG_OK);
	put_u32 (sd_list + 4, more ? offset + count : 0xffffffffu);
	put_u32 (sd_list + 8, count);
	if (send_header (client, REPLY_LIST_SD, used) < 0)
		return -1;
	return net_send_all (client, sd_list, used);
}

static int handle_read_sd (int client, const uint8_t *payload, uint32_t length)
{
	if (length < SD_READ_HEADER)
		return send_error (client, ERROR_BAD_LENGTH);
	uint32_t offset = get_u32 (payload);
	uint32_t read_length = get_u32 (payload + 4);
	uint32_t path_length = payload[8];
	if (length != SD_READ_HEADER + path_length || read_length > MAX_READ)
		return send_error (client, ERROR_BAD_LENGTH);
	if (!copy_sd_path (payload + SD_READ_HEADER, path_length))
		return send_with_word (client, REPLY_READ_SD, LOG_REFUSED, 0);
	Fsa fsa;
	int status = open_fsa_for_path (&fsa);
	if (status)
		return send_with_word (client, REPLY_READ_SD, (uint32_t) status, 0);
	int handle;
	status = fsa_open_file (&fsa, sd_path, "r", &handle);
	int result;
	if (status) {
		result = send_with_word (client, REPLY_READ_SD, (uint32_t) status, 0);
	} else {
		uint8_t stat[FSA_STAT_SIZE];
		status = fsa_stat_file (&fsa, handle, stat);
		if (status) {
			result = send_with_word (client, REPLY_READ_SD, (uint32_t) status, 0);
		} else {
			uint32_t size = fsa_stat_word (stat, FSA_STAT_LENGTH);
			uint32_t amount = offset >= size ? 0 : size - offset;
			if (amount > read_length)
				amount = read_length;
			if (amount && offset && (status = fsa_set_position (&fsa, handle, offset)) != 0) {
				result = send_with_word (client, REPLY_READ_SD, (uint32_t) status, 0);
			} else {
				uint8_t *data = amount ? shared_alloc (LOG_CHUNK) : 0;
				if (amount && !data) {
					result = send_with_word (client, REPLY_READ_SD, (uint32_t) -1, 0);
				} else {
					put_u32 (sd_list, LOG_OK);
					put_u32 (sd_list + 4, size);
					result = send_header (client, REPLY_READ_SD, 8 + amount);
					if (!result)
						result = net_send_all (client, sd_list, 8);
					while (!result && amount) {
						uint32_t part = amount < LOG_CHUNK ? amount : LOG_CHUNK;
						int count = fsa_read_file (&fsa, data, part, handle);
						if (count != (int) part || net_send_all (client, data, part) < 0)
							result = -1;
						amount -= part;
					}
					if (data)
						shared_free (data);
				}
			}
		}
		fsa_close_file (&fsa, handle);
	}
	fsa_close (&fsa);
	return result;
}

/* Changes are confined to the SD card, below its root */
static int copy_sd_change_path (const uint8_t *bytes, uint32_t length)
{
	return length > sizeof sd_root - 1 && copy_sd_path (bytes, length) && sd_on_card;
}

/* Opens the file for a write at offset: a new or emptied file at 0, otherwise an append to a file of
 * exactly that size. Returns LOG_REFUSED for any other offset. */
static int open_for_write (Fsa *fsa, uint32_t offset, int *handle)
{
	int status = fsa_open_file (fsa, sd_path, offset ? "r+" : "w", handle);
	if (status || !offset)
		return status;
	uint8_t stat[FSA_STAT_SIZE];
	status = fsa_stat_file (fsa, *handle, stat);
	if (!status && fsa_stat_word (stat, FSA_STAT_LENGTH) != offset)
		status = LOG_REFUSED;
	if (!status)
		status = fsa_set_position (fsa, *handle, offset);
	if (status)
		fsa_close_file (fsa, *handle);
	return status;
}

static int sd_path_equals (const char *left, const char *right)
{
	while (*left && *left == *right) {
		left++;
		right++;
	}
	return *left == *right;
}

static int path_exists (Fsa *fsa, const char *path)
{
	int handle;
	int status = fsa_open_file (fsa, path, "r", &handle);
	if (!status) {
		status = fsa_close_file (fsa, handle);
		return status ? status : 1;
	}
	return status == FSA_NOT_FOUND ? 0 : status;
}

/* The old settings stay at .bak during the two non-replacing renames. Never use
 * an existing staging or backup file as scratch. */
static int save_config (Fsa *fsa, const uint8_t *data, uint32_t length)
{
	int target = path_exists (fsa, AGENT_CONFIG_PATH);
	if (target < 0)
		return target;
	int status = path_exists (fsa, AGENT_CONFIG_TEMP);
	if (!status)
		status = path_exists (fsa, AGENT_CONFIG_BACKUP);
	if (status)
		return status < 0 ? status : LOG_REFUSED;
	int handle;
	status = fsa_open_file (fsa, AGENT_CONFIG_TEMP, "w", &handle);
	if (status)
		return status;
	int count = fsa_write_file (fsa, data, length, handle);
	status = fsa_close_file (fsa, handle);
	if (count != (int) length)
		status = count < 0 ? count : -1;
	if (!status && target)
		status = fsa_rename (fsa, AGENT_CONFIG_PATH, AGENT_CONFIG_BACKUP);
	if (status) {
		fsa_remove (fsa, AGENT_CONFIG_TEMP);
		return status;
	}
	status = fsa_rename (fsa, AGENT_CONFIG_TEMP, AGENT_CONFIG_PATH);
	if (status) {
		if (target && fsa_rename (fsa, AGENT_CONFIG_BACKUP, AGENT_CONFIG_PATH))
			return status;
		fsa_remove (fsa, AGENT_CONFIG_TEMP);
	} else if (target)
		status = fsa_remove (fsa, AGENT_CONFIG_BACKUP);
	return status;
}

/* Receive the whole bounded frame before any truncating open. A failed allocation
 * still drains the frame so the connection stays synchronized. */
static int handle_write_sd (int client, const uint8_t *payload, uint32_t path_length, uint32_t data_length)
{
	uint32_t offset = get_u32 (payload);
	int status = copy_sd_change_path (payload + SD_WRITE_HEADER, path_length) ? 0 : LOG_REFUSED;
	int config = !status && sd_path_equals (sd_path, AGENT_CONFIG_PATH);
	if (config && (offset || data_length > CONFIG_MAX))
		status = LOG_REFUSED;
	uint8_t *data = status ? 0 : shared_alloc (data_length ? data_length : 1);
	if (!status && !data)
		status = -1;
	for (uint32_t pos = 0; pos < data_length;) {
		uint32_t part = data_length - pos < LOG_CHUNK ? data_length - pos : LOG_CHUNK;
		if (receive (client, data ? data + pos : chunk, part, 0) < 0) {
			shared_free (data);
			return -1;
		}
		pos += part;
	}
	Fsa fsa = { 0 };
	if (!status)
		status = open_fsa_for_path (&fsa);
	int handle;
	if (!status && config)
		status = save_config (&fsa, data, data_length);
	else if (!status && !(status = open_for_write (&fsa, offset, &handle))) {
		for (uint32_t pos = 0; pos < data_length;) {
			uint32_t part = data_length - pos < LOG_CHUNK ? data_length - pos : LOG_CHUNK;
			int count = fsa_write_file (&fsa, data + pos, part, handle);
			if (count != (int) part) {
				status = count < 0 ? count : -1;
				break;
			}
			pos += part;
		}
		int closed = fsa_close_file (&fsa, handle);
		if (!status)
			status = closed;
	}
	shared_free (data);
	if (fsa.buffer)
		fsa_close (&fsa);
	uint8_t size[4];
	put_u32 (size, status ? 0 : offset + data_length);
	if (send_with_word (client, REPLY_WRITE_SD, (uint32_t) status, sizeof size) < 0)
		return -1;
	return net_send_all (client, size, sizeof size);
}

/* WriteSd's data follows its path and can be larger than the request buffer, so its handler receives it */
static int receive_write_sd (int client, uint8_t *payload, uint32_t length)
{
	if (length < SD_WRITE_HEADER) {
		if (receive (client, payload, length, 0) < 0)
			return -1;
		return send_error (client, ERROR_BAD_LENGTH);
	}
	if (receive (client, payload, SD_WRITE_HEADER, 0) < 0)
		return -1;
	uint32_t data_length = get_u32 (payload + 4);
	uint32_t path_length = payload[8];
	if (data_length > MAX_SD_WRITE || length != SD_WRITE_HEADER + path_length + data_length) {
		if (discard (client, length - SD_WRITE_HEADER) < 0)
			return -1;
		return send_error (client, ERROR_BAD_LENGTH);
	}
	if (receive (client, payload + SD_WRITE_HEADER, path_length, 0) < 0)
		return -1;
	return handle_write_sd (client, payload, path_length, data_length);
}

/* RemoveSd and MakeSdDirectory: one path, and a reply of only the status */
static int handle_sd_path_change (int client, const uint8_t *payload, uint32_t length, uint8_t reply,
				  int (*change) (Fsa *, const char *))
{
	if (!length || length != 1u + payload[0])
		return send_error (client, ERROR_BAD_LENGTH);
	if (!copy_sd_change_path (payload + 1, payload[0]))
		return send_with_word (client, reply, LOG_REFUSED, 0);
	Fsa fsa;
	int status = open_fsa_for_path (&fsa);
	if (!status) {
		status = change (&fsa, sd_path);
		fsa_close (&fsa);
	}
	return send_with_word (client, reply, (uint32_t) status, 0);
}

static int handle_rename_sd (int client, const uint8_t *payload, uint32_t length)
{
	if (!length || length < 2u + payload[0] || length != 2u + payload[0] + payload[1 + payload[0]])
		return send_error (client, ERROR_BAD_LENGTH);
	uint32_t from_length = payload[0];
	const uint8_t *to = payload + 1 + from_length;
	if (!copy_sd_change_path (payload + 1, from_length))
		return send_with_word (client, REPLY_RENAME_SD, LOG_REFUSED, 0);
	for (uint32_t i = 0; i < sizeof sd_path; i++)
		sd_rename_from[i] = sd_path[i];
	if (!copy_sd_change_path (to + 1, to[0]))
		return send_with_word (client, REPLY_RENAME_SD, LOG_REFUSED, 0);
	Fsa fsa;
	int status = open_fsa_for_path (&fsa);
	if (!status) {
		status = fsa_rename (&fsa, sd_rename_from, sd_path);
		fsa_close (&fsa);
	}
	return send_with_word (client, REPLY_RENAME_SD, (uint32_t) status, 0);
}

/* Lists the regular files with a name log_name_allowed accepts into large_reply.log_list after its count word.
 * The directory ending is the same failure as a broken read, so the entries read so far are kept. */
static int list_system_logs (Fsa *fsa, uint32_t *count, uint32_t *used)
{
	int handle;
	int status = fsa_open_directory (fsa, "/vol/system/logs", &handle);
	if (status)
		return status;
	FsaEntry entry;
	for (uint32_t reads = 0; reads < MAX_DIRECTORY_READS && *count < MAX_LOG_ENTRIES
				 && fsa_read_directory (fsa, handle, &entry) == 0;
	     reads++) {
		uint32_t name_length = entry_name_length (&entry);
		if ((fsa_stat_word (entry.stat, FSA_STAT_FLAGS) & FSA_FLAG_DIRECTORY)
		    || !log_name_allowed ((const uint8_t *) entry.name, name_length))
			continue;
		*used += write_log_entry (large_reply.log_list + 4 + *used, &entry, name_length);
		(*count)++;
	}
	fsa_close_directory (fsa, handle);
	return 0;
}

static int handle_list_system_logs (int client)
{
	Fsa fsa;
	uint32_t count = 0;
	uint32_t used = 0;
	int status = fsa_open (&fsa);
	if (status == 0) {
		status = list_system_logs (&fsa, &count, &used);
		fsa_close (&fsa);
	}
	if (status) {
		count = 0;
		used = 0;
	}
	put_u32 (large_reply.log_list, count);
	if (send_with_word (client, REPLY_LIST_SYSTEM_LOGS, status, 4 + used) < 0)
		return -1;
	return net_send_all (client, large_reply.log_list, 4 + used);
}

static int send_log_status (int client, uint32_t status)
{
	return send_with_word (client, REPLY_READ_SYSTEM_LOG, status, 0);
}

/* The file ending before the reply is complete leaves a frame that cannot be finished: -1 drops the client */
static int send_log_bytes (int client, Fsa *fsa, int handle, uint32_t offset, uint32_t length)
{
	uint8_t stat[FSA_STAT_SIZE];
	int status = fsa_stat_file (fsa, handle, stat);
	if (status)
		return send_log_status (client, status);
	uint32_t size = fsa_stat_word (stat, FSA_STAT_LENGTH);
	uint32_t remaining = offset >= size ? 0 : size - offset;
	if (remaining > length)
		remaining = length;
	if (remaining && offset && (status = fsa_set_position (fsa, handle, offset)) != 0)
		return send_log_status (client, status);
	uint8_t *data = shared_alloc (LOG_CHUNK);
	if (!data)
		return send_log_status (client, (uint32_t) -1);
	int result = send_with_word (client, REPLY_READ_SYSTEM_LOG, LOG_OK, remaining);
	while (result == 0 && remaining) {
		uint32_t part = remaining < LOG_CHUNK ? remaining : LOG_CHUNK;
		int count = fsa_read_file (fsa, data, part, handle);
		if (count != (int) part)
			result = -1;
		else
			result = net_send_all (client, data, part) < 0 ? -1 : 0;
		remaining -= part;
	}
	shared_free (data);
	return result;
}

static int handle_read_system_log (int client, const uint8_t *payload, uint32_t length)
{
	if (length < READ_LOG_HEADER)
		return send_error (client, ERROR_BAD_LENGTH);
	if (length > LOG_REQUEST_BUFFER)
		return send_log_status (client, LOG_REFUSED);
	uint32_t name_length = payload[READ_LOG_HEADER - 1];
	uint32_t read_length = get_u32 (payload + 4);
	if (length != READ_LOG_HEADER + name_length || read_length > MAX_READ)
		return send_error (client, ERROR_BAD_LENGTH);
	const uint8_t *name = payload + READ_LOG_HEADER;
	if (!log_name_allowed (name, name_length))
		return send_log_status (client, LOG_REFUSED);
	uint32_t prefix = sizeof SYSTEM_LOGS - 1;
	for (uint32_t i = 0; i < prefix; i++)
		log_path[i] = SYSTEM_LOGS[i];
	for (uint32_t i = 0; i < name_length; i++)
		log_path[prefix + i] = name[i];
	log_path[prefix + name_length] = 0;

	Fsa fsa;
	int result;
	int status = fsa_open (&fsa);
	if (status)
		return send_log_status (client, status);
	int handle;
	status = fsa_open_file (&fsa, log_path, "r", &handle);
	if (status) {
		result = send_log_status (client, status);
	} else {
		result = send_log_bytes (client, &fsa, handle, get_u32 (payload), read_length);
		fsa_close_file (&fsa, handle);
	}
	fsa_close (&fsa);
	return result;
}

/* Only crash recovery needs the screen thread and the hard shutdown watchdog. */
static int handle_power (int client, uint32_t reboot)
{
	int recovery = crash_number != 0;
	if (recovery && shutdown_request && shutdown_request != 1 + reboot)
		return send_error (client, ERROR_POWER_REFUSED);
	if (!recovery && request_shutdown (reboot) != 0)
		return send_error (client, ERROR_POWER_REFUSED);
	uint8_t reply = reboot ? REPLY_RESTART : REPLY_POWERING_OFF;
	if (send_header (client, reply, 0) < 0)
		return -1;
	mcp_usleep (RESTART_DELAY_US);
	if (recovery) {
		if (!shutdown_request)
			shutdown_request = 1 + reboot;
		mcp_usleep (SHUTDOWN_LIMIT_US);
		shutdown_ios (shutdown_request - 1);
	}
	return -1;
}

/* Resets the hardware from this thread at once, without MCP or the screen thread. What IOS-FS has not written
 * yet is lost. */
static int handle_force_restart (int client)
{
	if (send_header (client, REPLY_FORCE_RESTART, 0) < 0)
		return -1;
	mcp_usleep (RESTART_DELAY_US);
	net_close (client);
	net_close (listener);
	shutdown_ios (1);
	return -1;
}

/* 0 to go on, -1 to drop the client */
static int handle_request (int client, uint8_t type, const uint8_t *payload, uint32_t length)
{
	if (length > REQUEST_BUFFER)
		return send_error (client, ERROR_BAD_LENGTH);
	switch (type) {
	case REQUEST_HELLO:
		return length ? send_error (client, ERROR_BAD_LENGTH) : handle_hello (client);
	case REQUEST_READ_MEMORY:
		return length != READ_MEMORY_LENGTH ? send_error (client, ERROR_BAD_LENGTH)
						    : handle_read_memory (client, payload);
	case REQUEST_WRITE_MEMORY:
		return handle_write_memory (client, payload, length);
	case REQUEST_REMOVE_SD:
		return handle_sd_path_change (client, payload, length, REPLY_REMOVE_SD, fsa_remove);
	case REQUEST_RENAME_SD:
		return handle_rename_sd (client, payload, length);
	case REQUEST_MAKE_SD_DIRECTORY:
		return handle_sd_path_change (client, payload, length, REPLY_MAKE_SD_DIRECTORY, fsa_make_directory);
	case REQUEST_FIND_THREADS:
		return length != FIND_THREADS_LENGTH ? send_error (client, ERROR_BAD_LENGTH)
						     : handle_find_threads (client, payload);
	case REQUEST_CRASH_REPORT:
		return length ? send_error (client, ERROR_BAD_LENGTH) : handle_crash_report (client);
	case REQUEST_RESTART:
		return length ? send_error (client, ERROR_BAD_LENGTH) : handle_power (client, 1);
	case REQUEST_LIST_SYSTEM_LOGS:
		return length ? send_error (client, ERROR_BAD_LENGTH) : handle_list_system_logs (client);
	case REQUEST_READ_SYSTEM_LOG:
		return handle_read_system_log (client, payload, length);
	case REQUEST_MEMORY_REGIONS:
		return length ? send_error (client, ERROR_BAD_LENGTH) : handle_memory_regions (client);
	case REQUEST_LED_STATUS:
		return length ? send_error (client, ERROR_BAD_LENGTH) : handle_led_status (client);
	case REQUEST_READ_BSP:
		return length != 4 ? send_error (client, ERROR_BAD_LENGTH) : handle_read_bsp (client, payload);
	case REQUEST_PULSE_LED:
		return length != 8 ? send_error (client, ERROR_BAD_LENGTH) : handle_pulse_led (client, payload);
	case REQUEST_BSP_LED_STATUS:
		return length ? send_error (client, ERROR_BAD_LENGTH) : handle_bsp_led_status (client);
	case REQUEST_RESTORE_LED:
		return length != 4 ? send_error (client, ERROR_BAD_LENGTH) : handle_restore_led (client, payload);
	case REQUEST_RESET_DRH:
		return length != 4 ? send_error (client, ERROR_BAD_LENGTH) : handle_reset_drh (client, payload);
	case REQUEST_SET_FAN_MODE:
		return length != 4 ? send_error (client, ERROR_BAD_LENGTH) : handle_set_fan_mode (client, payload);
	case REQUEST_POWER_OFF:
		return length ? send_error (client, ERROR_BAD_LENGTH) : handle_power (client, 0);
	case REQUEST_FORCE_RESTART:
		return length ? send_error (client, ERROR_BAD_LENGTH) : handle_force_restart (client);
	case REQUEST_CPU_TIMES:
		return length ? send_error (client, ERROR_BAD_LENGTH) : handle_cpu_times (client);
	case REQUEST_LIST_SD:
		return handle_list_sd (client, payload, length);
	case REQUEST_READ_SD:
		return handle_read_sd (client, payload, length);
	default:
		return send_error (client, ERROR_UNKNOWN_TYPE);
	}
}

static int serve (int client)
{
	uint8_t header[HEADER_SIZE];
	uint8_t payload[REQUEST_BUFFER];
	announced_crash = crash_number;
	int header_ready = replacement_ready && client == replacement_client;
	if (header_ready) {
		for (uint32_t i = 0; i < sizeof header; i++)
			header[i] = replacement_header[i];
		replacement_ready = 0;
		replacement_client = -1;
		replacement_header_used = 0;
	}
	for (;;) {
		if (!header_ready && receive (client, header, sizeof header, 1) < 0)
			return replacement_ready ? 1 : 0;
		header_ready = 0;
		if (get_u16 (header) != FRAME_MAGIC || header[2] != PROTOCOL_VERSION) {
			send_error (client, ERROR_BAD_HEADER);
			return 0;
		}
		uint32_t length = get_u32 (header + 4);
		if (length > MAX_PAYLOAD) {
			send_error (client, ERROR_BAD_LENGTH);
			return 0;
		}
		if (header[3] == REQUEST_WRITE_SD) {
			if (receive_write_sd (client, payload, length) < 0)
				return replacement_ready ? 1 : 0;
			continue;
		}
		if (length <= sizeof payload) {
			if (receive (client, payload, length, 0) < 0)
				return replacement_ready ? 1 : 0;
		} else if (discard (client, length) < 0) {
			return replacement_ready ? 1 : 0;
		}
		if (handle_request (client, header[3], payload, length) < 0)
			return 0;
	}
}

static int open_listener (void)
{
	int socket = net_socket ();
	if (socket < 0)
		return socket;
	if (net_set_option (socket, SOCKET_LEVEL, SOCKET_NON_BLOCKING, 1) < 0
	    || net_set_option (socket, SOCKET_LEVEL, SOCKET_REUSE_ADDRESS, 1) < 0
	    || net_bind (socket, SERVER_PORT) < 0 || net_listen (socket, LISTEN_BACKLOG) < 0) {
		net_close (socket);
		return NET_FAILED;
	}
	return socket;
}

static int prepare_client (int client)
{
	if (net_set_option (client, SOCKET_LEVEL, SOCKET_NON_BLOCKING, 1) < 0)
		return -1;
	return net_set_option (client, TCP_LEVEL, TCP_NO_DELAY, 1);
}

int server_run (void *argument)
{
	(void) argument;
	net_open ();
	for (;;) {
		listener = open_listener ();
		if (listener < 0) {
			mcp_usleep (RETRY_US);
			continue;
		}
		for (;;) {
			int client = net_accept (listener);
			if (client == NET_WOULD_BLOCK) {
				mcp_usleep (POLL_US);
				continue;
			}
			if (client < 0)
				break;
			if (prepare_client (client) < 0) {
				net_close (client);
				continue;
			}
			for (;;) {
				int replaced = serve (client);
				net_close (client);
				if (!replaced) {
					if (replacement_client >= 0)
						net_close (replacement_client);
					replacement_client = -1;
					replacement_header_used = 0;
					replacement_ready = 0;
					break;
				}
				client = replacement_client;
				if (client < 0)
					break;
			}
		}
		net_close (listener);
		mcp_usleep (RETRY_US);
	}
	return 0;
}
