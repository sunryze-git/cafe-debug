/* The socket calls are the ioctls of /dev/socket; layouts are those MochaPayload's ios_mcp uses
 * (socket.c). Ports are stored as they are on the wire, the processor being big-endian too. */
#include "net.h"
#include "mcp.h"

#define SOCKET_DEVICE "/dev/socket"
#define SHARED_HEAP 0xcaff
#define SHARED_ALIGNMENT 0x40
#define OPEN_RETRY_US 100000
#define SEND_RETRY_US 1000
#define SEND_STALL_US 5000000
#define SEND_PART 0x1000

#define ADDRESS_FAMILY_INET 2
#define SOCKET_TYPE_STREAM 1
#define ADDRESS_LENGTH 0x10

enum {
	COMMAND_ACCEPT = 0x1,
	COMMAND_BIND = 0x2,
	COMMAND_CLOSE = 0x3,
	COMMAND_SET_OPTION = 0x9,
	COMMAND_LISTEN = 0xa,
	COMMAND_RECV = 0xc,
	COMMAND_SEND = 0xe,
	COMMAND_SOCKET = 0x11,
};

typedef struct {
	void *pointer;
	uint32_t length, unused;
} Vector;

typedef struct {
	uint32_t socket;
	uint16_t family, port;
	uint32_t address, zero[2], length;
} AddressRequest;

/* The first vector holds the arguments, the others the data */
typedef struct {
	Vector vectors[4];
	uint32_t socket, flags;
} Transfer;

/* The second vector covers the whole request, which MochaPayload's setsockopt does as well */
typedef struct {
	Vector value, request;
	uint32_t socket, level, option;
} OptionRequest;

static int socket_handle;

static void *shared_alloc (uint32_t size)
{
	size = (size + SHARED_ALIGNMENT - 1) & ~(SHARED_ALIGNMENT - 1);
	uint32_t *memory = alloc_align (SHARED_HEAP, size, SHARED_ALIGNMENT);
	if (memory)
		for (uint32_t i = 0; i < size / 4; i++)
			memory[i] = 0;
	return memory;
}

static void shared_free (void *memory)
{
	if (memory)
		free_memory (SHARED_HEAP, memory);
}

void net_open (void)
{
	int handle;
	while ((handle = open_device (SOCKET_DEVICE, 0)) <= 0)
		mcp_usleep (OPEN_RETRY_US);
	socket_handle = handle;
}

static int call (uint32_t command, const void *input, uint32_t input_length, void *output,
	uint32_t output_length)
{
	return ioctl (socket_handle, command, input, input_length, output, output_length);
}

int net_socket (void)
{
	uint32_t *request = shared_alloc (3 * 4);
	if (!request)
		return NET_NO_MEMORY;
	request[0] = ADDRESS_FAMILY_INET;
	request[1] = SOCKET_TYPE_STREAM;
	request[2] = 0;
	int result = call (COMMAND_SOCKET, request, 3 * 4, 0, 0);
	shared_free (request);
	return result;
}

int net_close (int socket)
{
	uint32_t *request = shared_alloc (4);
	if (!request)
		return NET_NO_MEMORY;
	request[0] = socket;
	int result = call (COMMAND_CLOSE, request, 4, 0, 0);
	shared_free (request);
	return result;
}

int net_set_option (int socket, int level, int option, int value)
{
	uint32_t *data = shared_alloc (4);
	OptionRequest *request = shared_alloc (sizeof *request);
	int result = NET_NO_MEMORY;
	if (data && request) {
		*data = value;
		request->value.pointer = data;
		request->value.length = 4;
		request->request.pointer = request;
		request->request.length = sizeof *request;
		request->socket = socket;
		request->level = level;
		request->option = option;
		result = ioctlv (socket_handle, COMMAND_SET_OPTION, 2, 0, request);
	}
	shared_free (request);
	shared_free (data);
	return result;
}

int net_bind (int socket, uint16_t port)
{
	AddressRequest *request = shared_alloc (sizeof *request);
	if (!request)
		return NET_NO_MEMORY;
	request->socket = socket;
	request->family = ADDRESS_FAMILY_INET;
	request->port = port;
	request->length = ADDRESS_LENGTH;
	int result = call (COMMAND_BIND, request, sizeof *request, 0, 0);
	shared_free (request);
	return result;
}

int net_listen (int socket, int backlog)
{
	uint32_t *request = shared_alloc (2 * 4);
	if (!request)
		return NET_NO_MEMORY;
	request[0] = socket;
	request[1] = backlog;
	int result = call (COMMAND_LISTEN, request, 2 * 4, 0, 0);
	shared_free (request);
	return result;
}

int net_accept (int socket)
{
	AddressRequest *request = shared_alloc (sizeof *request);
	if (!request)
		return NET_NO_MEMORY;
	request->socket = socket;
	request->length = ADDRESS_LENGTH;
	int result = call (COMMAND_ACCEPT, request, sizeof *request, request, sizeof *request);
	shared_free (request);
	return result;
}

int net_recv (int socket, void *buffer, uint32_t length)
{
	Transfer *transfer = shared_alloc (sizeof *transfer);
	uint8_t *data = shared_alloc (length);
	int result = NET_NO_MEMORY;
	if (transfer && data) {
		transfer->socket = socket;
		transfer->vectors[0].pointer = &transfer->socket;
		transfer->vectors[0].length = 2 * 4;
		transfer->vectors[1].pointer = data;
		transfer->vectors[1].length = length;
		result = ioctlv (socket_handle, COMMAND_RECV, 1, 3, transfer);
		for (int i = 0; i < result && i < (int) length; i++)
			((uint8_t *) buffer)[i] = data[i];
	}
	shared_free (data);
	shared_free (transfer);
	return result;
}

static int send_part (int socket, const uint8_t *buffer, uint32_t length)
{
	Transfer *transfer = shared_alloc (sizeof *transfer);
	uint8_t *data = shared_alloc (length);
	int result = NET_NO_MEMORY;
	if (transfer && data) {
		for (uint32_t i = 0; i < length; i++)
			data[i] = buffer[i];
		transfer->socket = socket;
		transfer->vectors[0].pointer = &transfer->socket;
		transfer->vectors[0].length = 2 * 4;
		transfer->vectors[1].pointer = data;
		transfer->vectors[1].length = length;
		result = ioctlv (socket_handle, COMMAND_SEND, 4, 0, transfer);
	}
	shared_free (data);
	shared_free (transfer);
	return result;
}

int net_send_all (int socket, const void *buffer, uint32_t length)
{
	const uint8_t *bytes = buffer;
	uint32_t stalled = 0;
	while (length) {
		int sent = send_part (socket, bytes, length < SEND_PART ? length : SEND_PART);
		if (sent == NET_WOULD_BLOCK || sent == 0) {
			stalled += SEND_RETRY_US;
			if (stalled > SEND_STALL_US)
				return NET_FAILED;
			mcp_usleep (SEND_RETRY_US);
			continue;
		}
		if (sent < 0)
			return sent;
		stalled = 0;
		bytes += sent;
		length -= sent;
	}
	return 0;
}
