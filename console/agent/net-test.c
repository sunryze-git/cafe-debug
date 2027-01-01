/* Host checks for socket cleanup when the shared heap is temporarily exhausted. */
#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

#include "mcp.h"
#undef open_device
#undef ioctl
#undef ioctlv
#undef mcp_usleep
int fake_open_device (const char *path, int mode);
int fake_ioctl (int handle, uint32_t command, const void *input, uint32_t input_length, void *output,
		uint32_t output_length);
int fake_ioctlv (int handle, uint32_t command, uint32_t input_count, uint32_t output_count, void *vectors);
void fake_usleep (uint32_t microseconds);
#define open_device fake_open_device
#define ioctl fake_ioctl
#define ioctlv fake_ioctlv
#define mcp_usleep fake_usleep

#include "net.c"

static int allocation_failures = 1;
static int sleep_calls;
static int close_calls;
static int close_socket;

int fake_open_device (const char *path, int mode)
{
	assert (path[0] == '/' && mode == 0);
	return 0;
}

int fake_ioctl (int handle, uint32_t command, const void *input, uint32_t input_length, void *output,
		uint32_t output_length)
{
	(void) output;
	(void) output_length;
	assert (handle == 0 && command == COMMAND_CLOSE && input_length == 4);
	close_calls++;
	close_socket = *(const uint32_t *) input;
	return 0;
}

int fake_ioctlv (int handle, uint32_t command, uint32_t input_count, uint32_t output_count, void *vectors)
{
	(void) handle;
	(void) command;
	(void) input_count;
	(void) output_count;
	(void) vectors;
	return NET_FAILED;
}

void fake_usleep (uint32_t microseconds)
{
	assert (microseconds == OPEN_RETRY_US);
	sleep_calls++;
}

void *shared_alloc (uint32_t size)
{
	assert (size == 4);
	if (allocation_failures) {
		allocation_failures--;
		return 0;
	}
	return calloc (1, size);
}

void shared_free (void *memory) { free (memory); }

int main (void)
{
	net_open ();
	assert (sleep_calls == 1);
	allocation_failures = 1;
	assert (net_close (19) == 0);
	assert (close_calls == 1 && close_socket == 19);
	puts ("reserved shared close request survives transient heap exhaustion");
	return 0;
}
