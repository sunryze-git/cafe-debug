/* Host test of src/server.c over a socket pair, with Cafe OS and the frame copy stubbed. Needs WUPS' and
 * wut's headers: -std=gnu99 -Ibuild/deps/prefix/wups/include -idirafter "$DEVKITPRO/wut/include". gnu99 leaves
 * out wut's checks of structure sizes, which hold only on the console. */
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

#include "src/server.c"

#define CHECK(condition) \
	do { \
		if (!(condition)) { \
			fprintf (stderr, "%s:%d: %s\n", __FILE__, __LINE__, #condition); \
			exit (1); \
		} \
	} while (0)

volatile uint32_t capture_frames[SCREEN_COUNT] = { 7, 9 };
static uint32_t pixels[4 * 3];
static uint32_t frees;
static bool calibrated = true;

OSTime OSGetTime (void)
{
	struct timespec now;
	clock_gettime (CLOCK_MONOTONIC, &now);
	return OSMillisecondsToTicks (now.tv_sec * 1000ll + now.tv_nsec / 1000000);
}

OSSystemInfo *OSGetSystemInfo (void)
{
	static OSSystemInfo info = { .busClockSpeed = 248625000 };
	return &info;
}

static pthread_mutex_t mutex = PTHREAD_MUTEX_INITIALIZER;
BOOL OSUninterruptibleSpinLock_Acquire (OSSpinLock *lock) { return (void) lock, pthread_mutex_lock (&mutex) == 0; }
BOOL OSUninterruptibleSpinLock_Release (OSSpinLock *lock) { return (void) lock, pthread_mutex_unlock (&mutex) == 0; }
uint64_t OSGetTitleID (void) { return 0x0005000012345678; }

void capture_reset (void) {}
void OSInitSpinLock (OSSpinLock *lock) { (void) lock; }
void OSReport (const char *format, ...) { (void) format; }
void OSSetThreadName (OSThread *created, const char *text) { (void) created, (void) text; }
void OSSleepTicks (OSTime ticks) { (void) ticks; }

static uint32_t threads_created, threads_joined;

BOOL OSCreateThread (OSThread *created, OSThreadEntryPointFn entry, int32_t argc, char *argv, void *top, uint32_t size,
		     int32_t priority, OSThreadAttributes attributes)
{
	(void) created, (void) entry, (void) argc, (void) argv, (void) top, (void) size, (void) priority, (void) attributes;
	threads_created++;
	return true;
}

int32_t OSResumeThread (OSThread *created) { return (void) created, 1; }

BOOL OSJoinThread (OSThread *joined, int *result)
{
	(void) joined, (void) result;
	threads_joined++;
	return true;
}

uint32_t capture_take (uint32_t screen, uint32_t timeout_ms, const volatile bool *stopped, Capture *capture)
{
	(void) timeout_ms;
	(void) stopped;
	if (screen == SCREEN_INDEX_GAMEPAD)
		return CAPTURE_NO_FRAME;
	*capture = (Capture) { pixels, 3, 3, 4, true };
	return CAPTURE_OK;
}

void capture_free (Capture *capture)
{
	frees += capture->pixels != NULL;
	memset (capture, 0, sizeof *capture);
}

void VPADGetTPCalibratedPointEx (VPADChan channel, VPADTouchPadResolution resolution, VPADTouchData *out, const VPADTouchData *in)
{
	(void) channel;
	(void) resolution;
	*out = *in;
	out->x = calibrated ? in->x / 5 : 0;
	out->y = calibrated ? (4000 - in->y) / 10 : 0;
}

static int32_t no_gamepad (VPADChan channel, VPADStatus *samples, uint32_t size, VPADReadError *error)
{
	(void) channel;
	(void) samples;
	(void) size;
	*error = VPAD_READ_INVALID_CONTROLLER;
	return 0;
}

static void *serve_one (void *client)
{
	while (answer (*(int *) client))
		;
	close (*(int *) client);
	capture_free (&frame);
	return NULL;
}

static int sockets[2];
static pthread_t server;

static void connect_client (void)
{
	CHECK (socketpair (AF_UNIX, SOCK_STREAM, 0, sockets) == 0);
	CHECK (pthread_create (&server, NULL, serve_one, &sockets[1]) == 0);
}

static void disconnect_client (void)
{
	close (sockets[0]);
	pthread_join (server, NULL);
}

static void ask (uint8_t type, const uint8_t *payload, uint32_t length)
{
	uint8_t header[FRAME_HEADER] = { 0x57, 0x44, 1, type };
	put_u32 (header + 4, length);
	CHECK (write (sockets[0], header, sizeof header) == sizeof header);
	CHECK (!length || write (sockets[0], payload, length) == (ssize_t) length);
}

static uint8_t got[1024];

static uint32_t receive (uint8_t type)
{
	uint8_t header[FRAME_HEADER];
	CHECK (recv (sockets[0], header, sizeof header, MSG_WAITALL) == sizeof header);
	CHECK (header[3] == type);
	uint32_t length = get_u32 (header + 4);
	CHECK (length <= sizeof got && recv (sockets[0], got, length, MSG_WAITALL) == (ssize_t) length);
	return length;
}

static void ask_two (uint8_t type, uint32_t a, uint32_t b)
{
	uint8_t payload[8];
	put_u32 (payload, a);
	put_u32 (payload + 4, b);
	ask (type, payload, sizeof payload);
}

/* The program reads the GamePad once */
static VPADStatus poll_pad (void)
{
	VPADStatus sample;
	input_blank (&sample);
	my_VPADRead (VPAD_CHAN_0, &sample, 1, NULL);
	return sample;
}

static void wait_active (bool active)
{
	for (int i = 0; i < 1000 && input.active != active; i++)
		usleep (1000);
	CHECK (input.active == active);
}

static void test_hello_and_errors (void)
{
	connect_client ();
	ask (REQUEST_HELLO, NULL, 0);
	CHECK (receive (0xa0) == 24 + sizeof name - 1);
	CHECK (get_u32 (got) == REMOTE_VERSION && get_u32 (got + 4) == 0x00050000 && get_u32 (got + 8) == 0x12345678);
	CHECK (get_u32 (got + 16) == 7 && get_u32 (got + 20) == 9);
	ask (0x70, NULL, 0);
	CHECK (receive (REPLY_ERROR) == 4 && get_u32 (got) == ERROR_UNKNOWN_TYPE);
	ask (REQUEST_CAPTURE, NULL, 0);
	CHECK (receive (REPLY_ERROR) == 4 && get_u32 (got) == ERROR_BAD_LENGTH);
	disconnect_client ();
}

static void test_capture (void)
{
	for (uint32_t i = 0; i < 12; i++)
		pixels[i] = i << 24 | 0x00aabbff;
	connect_client ();
	ask_two (REQUEST_CAPTURE_ROWS, 0, 1);
	CHECK (receive (0xa2) == 4 && get_u32 (got) == CAPTURE_REFUSED);
	ask_two (REQUEST_CAPTURE, SCREEN_INDEX_GAMEPAD, 100);
	CHECK (receive (0xa1) == 16 && get_u32 (got) == CAPTURE_NO_FRAME);
	ask_two (REQUEST_CAPTURE, SCREEN_COUNT, 100);
	CHECK (receive (0xa1) == 16 && get_u32 (got) == CAPTURE_REFUSED);
	ask_two (REQUEST_CAPTURE, SCREEN_INDEX_TV, 100);
	CHECK (receive (0xa1) == 16 && get_u32 (got) == CAPTURE_OK);
	CHECK (get_u32 (got + 4) == 3 && get_u32 (got + 8) == 3 && get_u32 (got + 12) == 1);
	/* The second and third row, without the padding pixel at the end of each */
	ask_two (REQUEST_CAPTURE_ROWS, 1, 2);
	CHECK (receive (0xa2) == 4 + 2 * 9 && get_u32 (got) == CAPTURE_OK);
	CHECK (got[4] == 4 && got[5] == 0xaa && got[6] == 0xbb && got[7] == 5 && got[13] == 8);
	ask_two (REQUEST_CAPTURE_ROWS, 1, 3);
	CHECK (receive (0xa2) == 4 && get_u32 (got) == CAPTURE_REFUSED);
	ask_two (REQUEST_CAPTURE_ROWS, 1, UINT32_MAX);
	CHECK (receive (0xa2) == 4 && get_u32 (got) == CAPTURE_REFUSED);
	frees = 0;
	disconnect_client ();
	CHECK (frees == 1);
}

static void put_step (uint8_t *step, uint32_t duration, uint32_t buttons, bool touched)
{
	memset (step, 0, INPUT_STEP_SIZE);
	put_u32 (step, duration);
	put_u32 (step + 4, buttons);
	step[17] = touched ? 100 : 0;
	step[19] = touched ? 200 : 0;
	put_u32 (step + 20, touched);
}

static void test_input (void)
{
	uint8_t step[INPUT_STEP_SIZE];
	put_step (step, 50, VPAD_BUTTON_A, true);
	connect_client ();
	ask (REQUEST_INPUT, step, sizeof step);
	wait_active (true);
	VPADStatus sample = poll_pad ();
	CHECK (sample.hold == VPAD_BUTTON_A && sample.tpNormal.touched);
	CHECK (sample.tpNormal.x == 500 && sample.tpNormal.y == 2000);
	usleep (60000);
	CHECK (poll_pad ().release == VPAD_BUTTON_A);
	CHECK (receive (0xa3) == 8 && get_u32 (got) == INPUT_DONE && get_u32 (got + 4) == 1);

	ask (REQUEST_INPUT, step, sizeof step - 1);
	CHECK (receive (0xa3) == 8 && get_u32 (got) == INPUT_REFUSED && get_u32 (got + 4) == 0);
	calibrated = false;
	ask (REQUEST_INPUT, step, sizeof step);
	CHECK (receive (0xa3) == 8 && get_u32 (got) == INPUT_NO_CALIBRATION);
	calibrated = true;

	/* Nobody reads the GamePad */
	ask (REQUEST_INPUT, step, sizeof step);
	CHECK (receive (0xa3) == 8 && get_u32 (got) == INPUT_NOT_READ && get_u32 (got + 4) == 0);
	disconnect_client ();
}

static void test_disconnect_releases (void)
{
	uint8_t step[INPUT_STEP_SIZE];
	put_step (step, 60000, VPAD_BUTTON_B, false);
	connect_client ();
	ask (REQUEST_INPUT, step, sizeof step);
	wait_active (true);
	CHECK (poll_pad ().hold == VPAD_BUTTON_B);
	disconnect_client ();
	VPADStatus sample = poll_pad ();
	CHECK (!sample.hold && sample.release == VPAD_BUTTON_B);
	/* With nothing left to merge, the program sees that there is no GamePad */
	VPADReadError error;
	CHECK (my_VPADRead (VPAD_CHAN_0, &sample, 1, &error) == 0 && error == VPAD_READ_INVALID_CONTROLLER);
}

/* A program can end without server_stop, and its threads end with it. This memory stays, so the next program
 * must not take the old thread for its own. */
static void test_starts_after_a_program_that_did_not_stop_it (void)
{
	server_reset ();
	server_start ();
	server_start ();
	CHECK (threads_created == 1);
	server_reset ();
	server_start ();
	CHECK (threads_created == 2 && threads_joined == 0);
	server_stop ();
	server_stop ();
	CHECK (threads_joined == 1);
}

int main (void)
{
	real_VPADRead = no_gamepad;
	test_hello_and_errors ();
	test_capture ();
	test_input ();
	test_disconnect_releases ();
	test_starts_after_a_program_that_did_not_stop_it ();
	puts ("server-test: ok");
	return 0;
}
