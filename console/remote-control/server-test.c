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

static Title installed[20];
static bool readable = true;
static bool in_front = true;
/* The HOME Menu opens after this many more looks at what is in front, or 0 for never */
static uint32_t looks_until_covered;
static uint64_t started_title = 1;
static char started_path[PROGRAM_PATH_SIZE], running_path[PROGRAM_PATH_SIZE];

bool titles_load (TitleList *list)
{
	*list = (TitleList) { installed, readable ? 20 : 0 };
	return readable;
}

void titles_free (TitleList *list) { memset (list, 0, sizeof *list); }
void title_name (uint64_t id, char out[TITLE_NAME_SIZE]) { snprintf (out, TITLE_NAME_SIZE, "Title %x", (unsigned) id); }
void program_path (char path[PROGRAM_PATH_SIZE]) { strcpy (path, running_path); }
bool program_in_front (void)
{
	bool now = in_front;
	if (looks_until_covered && !--looks_until_covered)
		in_front = false;
	return now;
}
void title_start (uint64_t id) { started_title = id; }
void program_start (const char *path) { strcpy (started_path, path); }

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

static void test_program (void)
{
	connect_client ();
	ask (REQUEST_PROGRAM, NULL, 0);
	CHECK (receive (0xa4) == 8 + 1 + 14 + 1 && got[8] == 14 && !memcmp (got + 9, "Title 12345678", 14) && got[23] == 0);
	CHECK (get_u32 (got + 4) == 1);
	in_front = false;
	ask (REQUEST_PROGRAM, NULL, 0);
	CHECK (receive (0xa4) == 8 + 1 + 14 + 1 && get_u32 (got + 4) == 0);
	in_front = true;
	/* The next program's path does not count before it starts */
	strcpy (running_path, "wiiu/apps/a.wuhb");
	ask (REQUEST_PROGRAM, NULL, 0);
	CHECK (receive (0xa4) == 8 + 1 + 14 + 1);
	server_reset ();
	ask (REQUEST_PROGRAM, NULL, 0);
	CHECK (receive (0xa4) == 8 + 1 + 1 + 16 && got[8] == 0 && got[9] == 16 && !memcmp (got + 10, running_path, 16));
	disconnect_client ();
}

static void test_titles (void)
{
	for (uint32_t i = 0; i < 20; i++)
		installed[i] = (Title) { 0x0005000000000000 + i, i == 19 ? TITLE_KIND_WII : TITLE_KIND_GAME };
	connect_client ();
	ask_two (REQUEST_TITLES, 0, TITLES_PER_REPLY);
	CHECK (receive (0xa5) == 12 + 16 * (13 + 7) && get_u32 (got) == TITLES_OK);
	CHECK (get_u32 (got + 4) == 20 && get_u32 (got + 8) == 16);
	ask_two (REQUEST_TITLES, 18, TITLES_PER_REPLY);
	CHECK (receive (0xa5) == 12 + 2 * (13 + 8) && get_u32 (got + 8) == 2);
	CHECK (get_u32 (got + 12) == 0x00050000 && get_u32 (got + 16) == 18 && got[24] == 8 && !memcmp (got + 25, "Title 12", 8));
	CHECK (get_u32 (got + 12 + 21 + 8) == TITLE_KIND_WII);
	ask_two (REQUEST_TITLES, UINT32_MAX, 1);
	CHECK (receive (0xa5) == 12 && get_u32 (got) == TITLES_OK && get_u32 (got + 8) == 0);
	ask_two (REQUEST_TITLES, 0, TITLES_PER_REPLY + 1);
	CHECK (receive (0xa5) == 12 && get_u32 (got) == TITLES_REFUSED);
	readable = false;
	ask_two (REQUEST_TITLES, 0, 1);
	CHECK (receive (0xa5) == 12 && get_u32 (got) == TITLES_UNREADABLE);
	readable = true;
	disconnect_client ();
}

static uint32_t start (uint32_t high, uint32_t low)
{
	started_title = 1;
	ask_two (REQUEST_START_TITLE, high, low);
	CHECK (receive (0xa6) == 4);
	uint32_t status = get_u32 (got);
	/* The title starts after the reply, and before the next one */
	ask (REQUEST_HELLO, NULL, 0);
	receive (0xa0);
	return status;
}

static void test_starting (void)
{
	connect_client ();
	CHECK (start (0x00050000, 3) == START_OK && started_title == 0x0005000000000003);
	CHECK (start (0, 0) == START_OK && started_title == 0);
	CHECK (start (0x00050000, 77) == START_NOT_INSTALLED && started_title == 1);
	CHECK (start (0x00050000, 19) == START_WII && started_title == 1);
	readable = false;
	CHECK (start (0x00050000, 3) == START_UNREADABLE && started_title == 1);
	readable = true;

	/* A covered program would crash */
	in_front = false;
	CHECK (start (0x00050000, 3) == START_COVERED && started_title == 1);
	CHECK (start (0, 0) == START_COVERED && started_title == 1);
	ask (REQUEST_START_FILE, (const uint8_t *) "a.wuhb", 6);
	CHECK (receive (0xa7) == 4 && get_u32 (got) == START_COVERED && !started_path[0]);
	in_front = true;
	/* The same when it is covered while the reply is sent */
	looks_until_covered = 1;
	CHECK (start (0, 0) == START_OK && started_title == 1);
	in_front = true;
	looks_until_covered = 1;
	ask (REQUEST_START_FILE, (const uint8_t *) "a.wuhb", 6);
	CHECK (receive (0xa7) == 4 && get_u32 (got) == START_OK);
	ask (REQUEST_HELLO, NULL, 0);
	receive (0xa0);
	CHECK (!started_path[0]);
	in_front = true;

	static uint8_t path[PROGRAM_PATH_SIZE];
	memset (path, 'a', sizeof path);
	ask (REQUEST_START_FILE, path, sizeof path);
	CHECK (receive (0xa7) == 4 && get_u32 (got) == START_REFUSED);
	ask (REQUEST_START_FILE, NULL, 0);
	CHECK (receive (0xa7) == 4 && get_u32 (got) == START_REFUSED);
	ask (REQUEST_START_FILE, (const uint8_t *) "a\0b", 3);
	CHECK (receive (0xa7) == 4 && get_u32 (got) == START_REFUSED && !started_path[0]);
	ask (REQUEST_START_FILE, (const uint8_t *) "wiiu/apps/b.wuhb", 16);
	CHECK (receive (0xa7) == 4 && get_u32 (got) == START_OK);
	disconnect_client ();
	CHECK (!strcmp (started_path, "wiiu/apps/b.wuhb"));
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
	test_program ();
	test_titles ();
	test_starting ();
	test_disconnect_releases ();
	test_starts_after_a_program_that_did_not_stop_it ();
	puts ("server-test: ok");
	return 0;
}
