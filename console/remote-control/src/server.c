#include "server.h"

#include <stdbool.h>
#include <stdint.h>
#include <string.h>

#include <arpa/inet.h>
#include <netinet/in.h>
#include <sys/select.h>
#include <sys/socket.h>
#include <unistd.h>

#include <coreinit/debug.h>
#include <coreinit/spinlock.h>
#include <coreinit/thread.h>
#include <coreinit/time.h>
#include <coreinit/title.h>
#include <vpad/input.h>
#include <wups.h>

#include "capture.h"
#include "input.h"
#include "titles.h"
#include "wire.h"

#define STACK_SIZE 0x4000
/* Mostly asleep, so it must run even when the program keeps every core busy */
#define PRIORITY 10
/* How soon a wait notices that the program is about to end */
#define WAIT_MS 100
#define IDLE_MS 30000
#define MAX_CAPTURE_MS 10000
#define INPUT_POLL_MS 10
/* A program that has not read the GamePad for this long gets no more input */
#define INPUT_STALL_MS 3000
/* Without a real sample for this long, the GamePad counts as absent and samples are made up */
#define ABSENT_MS 100
#define BYTES_PER_PIXEL 3

static const char name[] = "cafe-debug remote-control";

static OSThread thread __attribute__ ((aligned (16)));
static uint8_t stack[STACK_SIZE] __attribute__ ((aligned (16)));
static bool running;
static volatile bool stop;

static uint8_t request[FRAME_MAX_PAYLOAD];
static uint8_t reply[FRAME_HEADER + FRAME_MAX_PAYLOAD];
static Capture frame;

/* Guards input, which the program's threads and the server share */
static OSSpinLock input_lock;
static InputState input;
static uint64_t last_real_ms;
static volatile uint32_t pad_reads;
static uint64_t program_start_ms;
/* Read when the program starts: RPXLoader names the next one as soon as its start is asked for */
static char sd_path[PROGRAM_PATH_SIZE];

static uint64_t now_ms (void)
{
	return OSTicksToMilliseconds (OSGetTime ());
}

static bool gamepad_absent (int32_t count, VPADReadError error, uint64_t now)
{
	return count <= 0 && (error == VPAD_READ_INVALID_CONTROLLER || now - last_real_ms > ABSENT_MS);
}

DECL_FUNCTION (int32_t, VPADRead, VPADChan channel, VPADStatus *samples, uint32_t size, VPADReadError *error)
{
	VPADReadError result = VPAD_READ_SUCCESS;
	int32_t count = real_VPADRead (channel, samples, size, &result);
	if (channel == VPAD_CHAN_0 && samples && size) {
		uint64_t now = now_ms ();
		OSUninterruptibleSpinLock_Acquire (&input_lock);
		pad_reads++;
		if (count > 0)
			last_real_ms = now;
		if (input_pending (&input)) {
			if (gamepad_absent (count, result, now)) {
				input_blank (samples);
				count = 1;
				result = VPAD_READ_SUCCESS;
			}
			if (count > 0)
				input_apply (&input, now, samples, count);
		}
		OSUninterruptibleSpinLock_Release (&input_lock);
	}
	if (error)
		*error = result;
	return count;
}

WUPS_MUST_REPLACE (VPADRead, WUPS_LOADER_LIBRARY_VPAD, VPADRead);

/* 1 when the socket is ready, 0 after timeout_ms, negative on an error */
static int wait_socket (int socket, bool to_write, uint32_t timeout_ms)
{
	fd_set set;
	FD_ZERO (&set);
	FD_SET (socket, &set);
	struct timeval timeout = { timeout_ms / 1000, timeout_ms % 1000 * 1000 };
	return select (socket + 1, to_write ? NULL : &set, to_write ? &set : NULL, NULL, &timeout);
}

/* Moves length bytes, unless the peer leaves, stays silent for IDLE_MS or the program is about to end */
static bool transfer (int client, uint8_t *bytes, uint32_t length, bool to_write)
{
	uint32_t waited = 0;
	while (length) {
		if (stop || waited >= IDLE_MS)
			return false;
		int ready = wait_socket (client, to_write, WAIT_MS);
		if (ready < 0)
			return false;
		if (!ready) {
			waited += WAIT_MS;
			continue;
		}
		ssize_t moved = to_write ? send (client, bytes, length, MSG_DONTWAIT)
					 : recv (client, bytes, length, MSG_DONTWAIT);
		if (moved <= 0)
			return false;
		waited = 0;
		bytes += moved;
		length -= moved;
	}
	return true;
}

/* Sends the length payload bytes already in reply after the header */
static bool send_reply (int client, uint8_t type, uint32_t length)
{
	reply[0] = FRAME_MAGIC >> 8;
	reply[1] = FRAME_MAGIC & 0xff;
	reply[2] = FRAME_VERSION;
	reply[3] = type;
	put_u32 (reply + 4, length);
	return transfer (client, reply, FRAME_HEADER + length, true);
}

static bool send_error (int client, uint32_t code)
{
	put_u32 (reply + FRAME_HEADER, code);
	return send_reply (client, REPLY_ERROR, 4);
}

static bool answer_hello (int client)
{
	uint8_t *out = reply + FRAME_HEADER;
	uint64_t title = OSGetTitleID ();
	put_u32 (out, REMOTE_VERSION);
	put_u32 (out + 4, title >> 32);
	put_u32 (out + 8, title);
	put_u32 (out + 12, pad_reads);
	put_u32 (out + 16, capture_frames[SCREEN_INDEX_TV]);
	put_u32 (out + 20, capture_frames[SCREEN_INDEX_GAMEPAD]);
	memcpy (out + 24, name, sizeof name - 1);
	return send_reply (client, REQUEST_HELLO | REPLY_BIT, 24 + sizeof name - 1);
}

static bool answer_capture (int client)
{
	uint32_t screen = get_u32 (request), timeout_ms = get_u32 (request + 4);
	uint32_t status = CAPTURE_REFUSED;
	capture_free (&frame);
	if (screen < SCREEN_COUNT && timeout_ms <= MAX_CAPTURE_MS)
		status = capture_take (screen, timeout_ms, &stop, &frame);
	uint8_t *out = reply + FRAME_HEADER;
	put_u32 (out, status);
	put_u32 (out + 4, frame.width);
	put_u32 (out + 8, frame.height);
	put_u32 (out + 12, frame.linear);
	return send_reply (client, REQUEST_CAPTURE | REPLY_BIT, 16);
}

static bool answer_rows (int client)
{
	uint32_t first = get_u32 (request), count = get_u32 (request + 4);
	uint8_t *out = reply + FRAME_HEADER;
	if (!frame.pixels || first >= frame.height || count < 1 || count > frame.height - first
	    || count > (FRAME_MAX_PAYLOAD - 4) / (frame.width * BYTES_PER_PIXEL)) {
		put_u32 (out, CAPTURE_REFUSED);
		return send_reply (client, REQUEST_CAPTURE_ROWS | REPLY_BIT, 4);
	}
	put_u32 (out, CAPTURE_OK);
	uint8_t *rgb = out + 4;
	for (uint32_t y = first; y < first + count; y++) {
		const uint32_t *row = frame.pixels + y * frame.pitch;
		for (uint32_t x = 0; x < frame.width; x++) {
			*rgb++ = row[x] >> 24;
			*rgb++ = row[x] >> 16;
			*rgb++ = row[x] >> 8;
		}
	}
	return send_reply (client, REQUEST_CAPTURE_ROWS | REPLY_BIT, rgb - out);
}

/* Turns touch positions from GamePad pixels into what the digitizer would report. A program can change the
 * calibration, so it is measured for each request, at two points well inside the screen. */
static bool calibrate (InputStep *steps, uint32_t count)
{
	static const VPADTouchData raw_a = { 1000, 1000, 1, VPAD_VALID }, raw_b = { 3000, 3000, 1, VPAD_VALID };
	VPADTouchData a = { 0 }, b = { 0 };
	bool measured = false;
	TouchAxis x, y;
	for (uint32_t i = 0; i < count; i++) {
		if (!steps[i].touched)
			continue;
		if (!measured) {
			VPADGetTPCalibratedPointEx (VPAD_CHAN_0, VPAD_TP_854X480, &a, &raw_a);
			VPADGetTPCalibratedPointEx (VPAD_CHAN_0, VPAD_TP_854X480, &b, &raw_b);
			measured = touch_axis_fit (raw_a.x, a.x, raw_b.x, b.x, &x)
				   && touch_axis_fit (raw_a.y, a.y, raw_b.y, b.y, &y);
			if (!measured)
				return false;
		}
		steps[i].touch_x = touch_axis_raw (&x, steps[i].touch_x);
		steps[i].touch_y = touch_axis_raw (&y, steps[i].touch_y);
	}
	return true;
}

/* Runs the steps in input.steps and returns an INPUT_ status, or negative when the client left or sent
 * something else, which ends the input at once */
static int run_input (int client, uint32_t count)
{
	OSUninterruptibleSpinLock_Acquire (&input_lock);
	input_start (&input, count, now_ms ());
	OSUninterruptibleSpinLock_Release (&input_lock);
	int status = INPUT_DONE;
	for (;;) {
		bool interrupted = stop || wait_socket (client, false, INPUT_POLL_MS) != 0;
		OSUninterruptibleSpinLock_Acquire (&input_lock);
		bool active = input.active;
		bool stalled = active && now_ms () - input.last_read_ms > INPUT_STALL_MS;
		if (interrupted || stalled)
			input_stop (&input);
		OSUninterruptibleSpinLock_Release (&input_lock);
		if (!active)
			break;
		if (interrupted)
			return -1;
		if (stalled) {
			status = INPUT_NOT_READ;
			break;
		}
	}
	return status;
}

static bool answer_input (int client, uint32_t length)
{
	uint32_t count = length / INPUT_STEP_SIZE;
	int status = INPUT_REFUSED;
	/* No sequence is active here, so the program's threads do not look at the steps */
	input.samples = 0;
	if (length % INPUT_STEP_SIZE == 0 && input_parse (request, count, input.steps))
		status = calibrate (input.steps, count) ? run_input (client, count) : INPUT_NO_CALIBRATION;
	if (status < 0)
		return false;
	put_u32 (reply + FRAME_HEADER, status);
	put_u32 (reply + FRAME_HEADER + 4, input.samples);
	return send_reply (client, REQUEST_INPUT | REPLY_BIT, 8);
}

static uint8_t *put_text (uint8_t *out, const char *text)
{
	size_t length = strnlen (text, UINT8_MAX);
	*out++ = length;
	memcpy (out, text, length);
	return out + length;
}

static bool answer_program (int client)
{
	static char name_text[TITLE_NAME_SIZE];
	/* Homebrew runs inside a system program, whose name would mislead */
	if (sd_path[0])
		name_text[0] = 0;
	else
		title_name (OSGetTitleID (), name_text);
	uint8_t *start = reply + FRAME_HEADER, *out = start;
	put_u32 (out, now_ms () - program_start_ms);
	put_u32 (out + 4, program_in_front ());
	out = put_text (out + 8, name_text);
	out = put_text (out, sd_path);
	return send_reply (client, REQUEST_PROGRAM | REPLY_BIT, out - start);
}

static bool answer_titles (int client)
{
	static char name_text[TITLE_NAME_SIZE];
	uint32_t first = get_u32 (request), limit = get_u32 (request + 4), count = 0;
	uint8_t *start = reply + FRAME_HEADER, *out = start + 12;
	uint32_t status = TITLES_REFUSED;
	TitleList list = { 0 };
	if (limit >= 1 && limit <= TITLES_PER_REPLY)
		status = titles_load (&list) ? TITLES_OK : TITLES_UNREADABLE;
	for (uint32_t i = first; i < list.count && count < limit && !stop; i++, count++) {
		put_u32 (out, list.titles[i].id >> 32);
		put_u32 (out + 4, list.titles[i].id);
		put_u32 (out + 8, list.titles[i].kind);
		title_name (list.titles[i].id, name_text);
		out = put_text (out + 12, name_text);
	}
	put_u32 (start, status);
	put_u32 (start + 4, list.count);
	put_u32 (start + 8, count);
	titles_free (&list);
	return send_reply (client, REQUEST_TITLES | REPLY_BIT, out - start);
}

static uint32_t start_status (uint64_t id)
{
	TitleList list;
	if (!program_in_front ())
		return START_COVERED;
	if (!id)
		return START_OK;
	if (!titles_load (&list))
		return START_UNREADABLE;
	uint32_t status = START_NOT_INSTALLED;
	for (uint32_t i = 0; i < list.count; i++)
		if (list.titles[i].id == id)
			status = list.titles[i].kind == TITLE_KIND_WII ? START_WII : START_OK;
	titles_free (&list);
	return status;
}

/* The reply goes first: starting something ends the running program, and the connection with it */
static bool answer_start_title (int client)
{
	uint64_t id = (uint64_t) get_u32 (request) << 32 | get_u32 (request + 4);
	uint32_t status = start_status (id);
	put_u32 (reply + FRAME_HEADER, status);
	bool sent = send_reply (client, REQUEST_START_TITLE | REPLY_BIT, 4);
	if (sent && status == START_OK && program_in_front ())
		title_start (id);
	return sent;
}

static bool answer_start_file (int client, uint32_t length)
{
	static char path[PROGRAM_PATH_SIZE];
	bool valid = length > 0 && length < sizeof path && !memchr (request, 0, length);
	bool in_front = program_in_front ();
	put_u32 (reply + FRAME_HEADER, !valid ? START_REFUSED : in_front ? START_OK
									 : START_COVERED);
	bool sent = send_reply (client, REQUEST_START_FILE | REPLY_BIT, 4);
	if (sent && valid && in_front && program_in_front ()) {
		memcpy (path, request, length);
		path[length] = 0;
		program_start (path);
	}
	return sent;
}

/* False ends the connection */
static bool answer (int client)
{
	uint8_t header[FRAME_HEADER];
	if (!transfer (client, header, sizeof header, false))
		return false;
	uint32_t length = get_u32 (header + 4);
	if (get_u16 (header) != FRAME_MAGIC || header[2] != FRAME_VERSION || length > sizeof request) {
		send_error (client, ERROR_BAD_HEADER);
		return false;
	}
	if (!transfer (client, request, length, false))
		return false;
	switch (header[3]) {
	case REQUEST_HELLO: return length ? send_error (client, ERROR_BAD_LENGTH) : answer_hello (client);
	case REQUEST_CAPTURE: return length != 8 ? send_error (client, ERROR_BAD_LENGTH) : answer_capture (client);
	case REQUEST_CAPTURE_ROWS: return length != 8 ? send_error (client, ERROR_BAD_LENGTH) : answer_rows (client);
	case REQUEST_INPUT: return answer_input (client, length);
	case REQUEST_PROGRAM: return length ? send_error (client, ERROR_BAD_LENGTH) : answer_program (client);
	case REQUEST_TITLES: return length != 8 ? send_error (client, ERROR_BAD_LENGTH) : answer_titles (client);
	case REQUEST_START_TITLE: return length != 8 ? send_error (client, ERROR_BAD_LENGTH) : answer_start_title (client);
	case REQUEST_START_FILE: return answer_start_file (client, length);
	default: return send_error (client, ERROR_UNKNOWN_TYPE);
	}
}

static int open_listener (void)
{
	int listener = socket (AF_INET, SOCK_STREAM, IPPROTO_TCP);
	if (listener < 0)
		return -1;
	int on = 1;
	setsockopt (listener, SOL_SOCKET, SO_REUSEADDR, &on, sizeof on);
	struct sockaddr_in address = { 0 };
	address.sin_family = AF_INET;
	address.sin_port = htons (REMOTE_PORT);
	address.sin_addr.s_addr = htonl (INADDR_ANY);
	if (bind (listener, (struct sockaddr *) &address, sizeof address) < 0 || listen (listener, 1) < 0) {
		close (listener);
		return -1;
	}
	return listener;
}

static int serve (int argc, const char **argv)
{
	(void) argc;
	(void) argv;
	int listener = -1;
	while (!stop) {
		/* The network may not be up yet, or may have gone away */
		if (listener < 0 && (listener = open_listener ()) < 0) {
			OSSleepTicks (OSMillisecondsToTicks (WAIT_MS));
			continue;
		}
		int ready = wait_socket (listener, false, WAIT_MS);
		int client = ready > 0 ? accept (listener, NULL, NULL) : -1;
		if (ready < 0 || (ready > 0 && client < 0)) {
			close (listener);
			listener = -1;
			continue;
		}
		if (!ready)
			continue;
		while (answer (client))
			;
		close (client);
		capture_free (&frame);
	}
	if (listener >= 0)
		close (listener);
	return 0;
}

void server_start (void)
{
	if (running)
		return;
	stop = false;
	/* Core 2 is the only one that still runs a program's threads while the HOME Menu or a system message covers it */
	if (!OSCreateThread (&thread, serve, 0, NULL, stack + STACK_SIZE, STACK_SIZE, PRIORITY, OS_THREAD_ATTRIB_AFFINITY_CPU2)) {
		OSReport ("remote-control: cannot start the server thread\n");
		return;
	}
	OSSetThreadName (&thread, "remote-control");
	OSResumeThread (&thread);
	running = true;
	OSReport ("remote-control: listening on TCP port %d\n", REMOTE_PORT);
}

void server_stop (void)
{
	if (!running)
		return;
	stop = true;
	OSJoinThread (&thread, NULL);
	running = false;
}

void server_reset (void)
{
	/* The last program may have ended without server_stop, and its threads ended with it */
	running = false;
	OSInitSpinLock (&input_lock);
	input.active = false;
	input.held = 0;
	pad_reads = 0;
	program_start_ms = now_ms ();
	program_path (sd_path);
	capture_reset ();
}
