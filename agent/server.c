/* The TCP server of docs/app.md: serves one client at a time on SERVER_PORT in a thread of its own, so
 * that it keeps answering after the PowerPC crashed. */
#include "server.h"
#include "mcp.h"
#include "net.h"
#include "protocol.h"

#define AGENT_NAME "wiiu-debug iosu agent"
#define LISTEN_BACKLOG 1
#define POLL_US 10000
#define RETRY_US 1000000
#define RESTART_DELAY_US 200000
#define REWRITE_WAIT_US 1000
#define CHUNK_SIZE 0x1000
#define CACHE_LINE 32
#define READ_MEMORY_LENGTH 8

typedef enum {
	METHOD_KERNEL,
	METHOD_LOADS,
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

static int listener;
static uint32_t announced_crash;
static uint8_t chunk[CHUNK_SIZE];
static char report_text[REPORT_TEXT];

static const Range *find_range (uint32_t address, uint32_t length)
{
	for (uint32_t i = 0; i < sizeof readable_ranges / sizeof readable_ranges[0]; i++) {
		const Range *range = &readable_ranges[i];
		if (address >= range->start && address < range->end && length <= range->end - address)
			return range;
	}
	return 0;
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

static void read_through_loads (uint32_t address, uint8_t *out, uint32_t length)
{
	uint32_t first_line = address & ~(CACHE_LINE - 1u);
	uint32_t end_line = (address + length + CACHE_LINE - 1) & ~(CACHE_LINE - 1u);
	invalidate_dcache ((const volatile void *) first_line, end_line - first_line);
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

/* 0 when length bytes arrived, -1 when the client is gone */
static int receive (int client, void *buffer, uint32_t length)
{
	uint8_t *bytes = buffer;
	while (length) {
		int count = net_recv (client, bytes, length);
		if (count == NET_WOULD_BLOCK) {
			if (announce_crash (client) < 0)
				return -1;
			mcp_usleep (POLL_US);
			continue;
		}
		if (count <= 0)
			return -1;
		bytes += count;
		length -= count;
	}
	return 0;
}

static int discard (int client, uint32_t length)
{
	while (length) {
		uint32_t part = length < sizeof chunk ? length : sizeof chunk;
		if (receive (client, chunk, part) < 0)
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
			report_text[i] = block.text[i];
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
	return net_send_all (client, report_text, length);
}

static int handle_restart (int client)
{
	send_header (client, REPLY_RESTART, 0);
	mcp_usleep (RESTART_DELAY_US);
	net_close (client);
	net_close (listener);
	shutdown_ios (1);
	return -1;
}

/* 0 to go on, -1 to drop the client */
static int handle_request (int client, uint8_t type, const uint8_t *payload, uint32_t length)
{
	switch (type) {
	case REQUEST_HELLO:
		return length ? send_error (client, ERROR_BAD_LENGTH) : handle_hello (client);
	case REQUEST_READ_MEMORY:
		return length != READ_MEMORY_LENGTH ? send_error (client, ERROR_BAD_LENGTH)
			: handle_read_memory (client, payload);
	case REQUEST_CRASH_REPORT:
		return length ? send_error (client, ERROR_BAD_LENGTH) : handle_crash_report (client);
	case REQUEST_RESTART:
		return length ? send_error (client, ERROR_BAD_LENGTH) : handle_restart (client);
	default:
		return send_error (client, ERROR_UNKNOWN_TYPE);
	}
}

static void serve (int client)
{
	uint8_t header[HEADER_SIZE];
	uint8_t payload[READ_MEMORY_LENGTH];
	announced_crash = crash_number;
	for (;;) {
		if (receive (client, header, sizeof header) < 0)
			return;
		if (get_u16 (header) != FRAME_MAGIC || header[2] != PROTOCOL_VERSION) {
			send_error (client, ERROR_BAD_HEADER);
			return;
		}
		uint32_t length = get_u32 (header + 4);
		if (length > MAX_PAYLOAD) {
			send_error (client, ERROR_BAD_LENGTH);
			return;
		}
		if (length <= sizeof payload) {
			if (receive (client, payload, length) < 0)
				return;
		} else if (discard (client, length) < 0) {
			return;
		}
		if (handle_request (client, header[3], payload, length) < 0)
			return;
	}
}

static int open_listener (void)
{
	int socket = net_socket ();
	if (socket < 0)
		return socket;
	if (net_set_option (socket, SOCKET_LEVEL, SOCKET_REUSE_ADDRESS, 1) < 0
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
			if (client < 0)
				break;
			if (prepare_client (client) == 0)
				serve (client);
			net_close (client);
		}
		net_close (listener);
		mcp_usleep (RETRY_US);
	}
	return 0;
}
