#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "render.h"

static const char memory_cause[] =
	"00;36;18;546: Core1: Instruction at 0x01032314 (from SRR0) invalid access of 0xE2800000 (value from DAR)\r";
static const char context[] =
	"00;36;18;547: --Proc15-Core1--------- OSContext 0x100457E0 ----\r"
	"00;36;18;547: SRR0  = 0x01032314 coreinit.rpl|__OSClearCopyData+0x20\r";

static int check (const char *text, ReportKind kind, uint32_t address)
{
	CrashReport report;
	parse_report (text, strlen (text), &report);
	if (report.kind != kind || report.address != address) {
		fprintf (stderr, "expected kind %u address %08x; got kind %u address %08x (%s)\n",
			 kind, address, report.kind, report.address, report.message);
		return 1;
	}
	return 0;
}

static int check_message (const char *text, const char *message)
{
	CrashReport report;
	parse_report (text, strlen (text), &report);
	if (report.kind != REPORT_ABORT || strcmp (report.message, message)) {
		fprintf (stderr, "expected an abort with \"%s\"; got kind %u \"%s\"\n", message, report.kind,
			 report.message);
		return 1;
	}
	return 0;
}

/* An abort's message is the line above the panic only when it was logged with it */
static int check_panic_messages (void)
{
	static const char abort_called[] = "00;02;35;287: Abort called.\r"
					   "00;02;35;287: \r"
					   "OSPanic in \"OSFatal.c\" at line 103 on thread = 0x12414420.\r"
					   "00;02;35;287: --Proc15-Core1--------- OSContext 0x12414420 ----\r";
	static const char assertion[] =
		"00;20;34;584: OSPanic in \"D:/home/Cafe/Barista_SdkUpdate/Library/Sead/engine/library/modules/src/"
		"basis/cafe/seadAssertCafe.cpp\" at line 23 o\r"
		"00;20;34;584: --Proc2-Core1--------- OSContext 0x100457E0 --------------------\r"
		"AppPanic 0x00060000 OSPanic in \"D:/home/Cafe/.../seadAssertCafe.cpp\" at line 23 o\r";
	/* In the Wii U Menu log the two entries arrived without a line break. */
	static const char *const previous[] = {
		"00;19;52;429: ProcUI: Received Acquire Foreground message",
		"00;19;52;429: ProcUI: Received Acquire Foreground message\r",
		"00;20;34;583: ProcUI: Releasing foreground\r",
		"00;20;34;583: FSA: Data buffer is not aligned\r",
		"00;20;33;001: Finished loading the course\r",
	};
	for (uint32_t i = 0; i < sizeof previous / sizeof previous[0]; i++) {
		char text[sizeof assertion + LINE_LENGTH];
		snprintf (text, sizeof text, "%s%s", previous[i], assertion);
		if (check_message (text, "OSPanic in seadAssertCafe.cpp at line 23"))
			return 1;
	}
	return check_message (abort_called, "Abort called.");
}

/* The log screen with a font whose every glyph is a full block: each pixel is written, the newest line
 * wraps into the bottom rows, and drawing over an old frame gives the same frame as drawing on a new one */
#define LOG_WIDTH 64
#define LOG_HEIGHT 48
#define LOG_PITCH 64
#define LOG_BACKGROUND 0x00000000
#define LOG_TEXT 0xc9d1d4ff
#define LOG_TIME 0x7c96a8ff
#define LOG_SOURCE 0x72d8d2ff

static int check_log_screen (void)
{
	static Font font;
	memset (font.glyphs, 0xff, sizeof font.glyphs);
	static uint32_t first[LOG_PITCH * LOG_HEIGHT], second[LOG_PITCH * LOG_HEIGHT];
	for (uint32_t i = 0; i < LOG_PITCH * LOG_HEIGHT; i++)
		first[i] = second[i] = 0x12345678;
	Canvas a = { first, LOG_PITCH, LOG_WIDTH, LOG_HEIGHT }, b = { second, LOG_PITCH, LOG_WIDTH, LOG_HEIGHT };
	static const char text[] = "cut\nolder\nsecond line\n";
	draw_log_screen (&a, &font, text, strlen (text), 0);
	static const char other[] = "\nsomething else entirely\n";
	draw_log_screen (&b, &font, other, strlen (other), 0);
	draw_log_screen (&b, &font, text, strlen (text), 0);
	for (uint32_t i = 0; i < LOG_PITCH * LOG_HEIGHT; i++)
		if (first[i] != LOG_BACKGROUND && first[i] != LOG_TEXT) {
			fprintf (stderr, "log pixel %u not written: %08x\n", i, first[i]);
			return 1;
		}
	if (memcmp (first, second, sizeof first)) {
		fprintf (stderr, "the log screen depends on the frame under it\n");
		return 1;
	}
	/* Two margin pixels and seven columns. "second " wraps to "line" on the bottom row. */
	uint32_t bottom = 26 * LOG_PITCH, top = 6 * LOG_PITCH;
	if (first[bottom + 2] != LOG_TEXT || first[bottom + 2 + 4 * 8] != LOG_BACKGROUND
	    || first[top + 2 + 6 * 8] != LOG_TEXT || first[0] != LOG_BACKGROUND) {
		fprintf (stderr, "the log screen's rows are not where expected\n");
		return 1;
	}
	/* Forty full rows and a single Z. A 255-byte prefix would lose the newest text. */
	char long_line[281];
	memset (long_line, 'x', sizeof long_line);
	long_line[280] = 'Z';
	memset (font.glyphs, 0, sizeof font.glyphs);
	memset (font.glyphs['Z' - 0x20], 0xff, GLYPH_HEIGHT);
	draw_log_screen (&a, &font, long_line, sizeof long_line, 0);
	if (first[bottom + 2] != LOG_TEXT || first[top + 2] != LOG_BACKGROUND) {
		fprintf (stderr, "the tail of a long boot log entry was dropped\n");
		return 1;
	}
	return 0;
}

/* Timestamp and a well formed bracketed source have distinct colors. Malformed source text stays ordinary
 * message text, and scanline rendering never touches the pitch padding. */
static int check_log_colors_and_padding (void)
{
	static Font font;
	memset (font.glyphs, 0xff, sizeof font.glyphs);
	enum { width = 320,
	       pitch = 328,
	       height = 96 };
	uint32_t pixels[pitch * height];
	for (uint32_t i = 0; i < pitch * height; i++)
		pixels[i] = 0x12345678;
	Canvas canvas = { pixels, pitch, width, height };
	static const char text[] = "00:00:00:001: [FS] message\n00:00:00:002: [broken message\n";
	draw_log_screen (&canvas, &font, text, sizeof text - 1, 0);
	/* The newest row is the malformed one; its bracket remains message-colored. */
	uint32_t y = height - 5 - 20;
	if (pixels[y * pitch + 5] != LOG_TIME || pixels[y * pitch + 5 + 14 * 8] != LOG_TEXT) {
		fprintf (stderr, "malformed log source was not rendered as message text\n");
		return 1;
	}
	/* The older row is directly above it and has [FS] colored separately. */
	y -= 20;
	if (pixels[y * pitch + 5] != LOG_TIME || pixels[y * pitch + 5 + 14 * 8] != LOG_SOURCE
	    || pixels[y * pitch + 5 + 18 * 8] != LOG_TEXT) {
		fprintf (stderr, "log timestamp, source or message color is incorrect\n");
		return 1;
	}
	for (uint32_t row = 0; row < height; row++)
		for (uint32_t x = width; x < pitch; x++)
			if (pixels[row * pitch + x] != 0x12345678) {
				fprintf (stderr, "log renderer wrote into pitch padding\n");
				return 1;
			}
	memset (pixels, 0x56, sizeof pixels);
	static const char single[] = "00:00:00:003: [MCP] final message";
	draw_log_screen (&canvas, &font, single, sizeof single - 1, 0);
	y = height - 5 - 20;
	if (pixels[y * pitch + 5 + 20 * 8] != LOG_TEXT) {
		fprintf (stderr, "single unterminated log line was dropped\n");
		return 1;
	}
	memset (pixels, 0x56, sizeof pixels);
	static const char bare[] = "00:00:00:004: MCP: hello";
	draw_log_screen (&canvas, &font, bare, sizeof bare - 1, 0);
	if (pixels[y * pitch + 5 + 14 * 8] != LOG_SOURCE || pixels[y * pitch + 5 + 19 * 8] != LOG_TEXT) {
		fprintf (stderr, "bare module prefix was not colored as the log source\n");
		return 1;
	}
	return 0;
}

static uint32_t hash_pixels (const Canvas *canvas)
{
	uint32_t hash = 2166136261u;
	for (uint32_t i = 0; i < canvas->pitch * canvas->height; i++)
		hash = (hash ^ canvas->pixels[i]) * 16777619u;
	return hash;
}

static uint32_t draw_fault (Canvas *canvas, const Font *font, const FaultReport *report)
{
	memset (canvas->pixels, 0, canvas->pitch * canvas->height * 4);
	draw_fault_screen (canvas, font, 0, report);
	return hash_pixels (canvas);
}

static const uint32_t sizes[][2] = { { 1920, 1080 }, { 1280, 720 }, { 854, 480 } };

/* A font whose every glyph looks different */
static void number_glyphs (Font *font)
{
	for (uint32_t i = 0; i < sizeof font->glyphs; i++)
		font->glyphs[i / GLYPH_HEIGHT][i % GLYPH_HEIGHT] = i / GLYPH_HEIGHT + 0x20;
}

/* Every register of the kernel's report is on the crash screen at each display's size */
static int check_registers (void)
{
	static const char *const names[] = { "CR", "CTR", "LR", "SRR0", "SRR1", "r0", "r15", "r16", "r31" };
	static const uint32_t count = sizeof names / sizeof names[0];
	static Font font;
	number_glyphs (&font);
	for (uint32_t size = 0; size < 3; size++) {
		Canvas canvas = { 0, 1920, sizes[size][0], sizes[size][1] };
		canvas.pixels = malloc (canvas.pitch * canvas.height * 4);
		uint32_t plain = 0;
		for (uint32_t changed = count; changed <= count; changed--) {
			char text[1024];
			int used = snprintf (text, sizeof text, "%s00;36;18;547: --Proc15-Core1--- OSContext 0x100457E0 ----\r",
					     memory_cause);
			for (uint32_t i = 0; i < count; i++)
				used += snprintf (text + used, sizeof text - used, "00;36;18;547: %-5s = 0x0123456%c\r", names[i],
						  i == changed ? '8' : '7');
			CrashReport report;
			parse_report (text, used, &report);
			/* The stack trace shows the crash's address too */
			report.frame_count = report.frame_total = 0;
			report.has_crash = 0;
			memset (canvas.pixels, 0, canvas.pitch * canvas.height * 4);
			draw_crash_screen (&canvas, &font, 0, &report);
			uint32_t hash = hash_pixels (&canvas);
			if (changed == count)
				plain = hash;
			else if (hash == plain) {
				fprintf (stderr, "%s is not on the %u line crash screen\n", names[changed], canvas.height);
				return 1;
			}
		}
		free (canvas.pixels);
	}
	return 0;
}

/* The IOSU fault screen: every value is on it at each display's size, the last register row included, and
 * its log lines name the process and hold every register within FAULT_TEXT */
static int check_fault_screen (void)
{
	static Font font;
	number_glyphs (&font);
	const FaultReport fault = { .process = 5, .thread = 42, .stopped = 1 };
	for (uint32_t size = 0; size < 3; size++) {
		Canvas canvas = { 0, 1920, sizes[size][0], sizes[size][1] };
		canvas.pixels = malloc (canvas.pitch * canvas.height * 4);
		uint32_t plain = draw_fault (&canvas, &font, &fault);
		for (uint32_t i = 0; i < FAULT_REGISTERS + 7; i++) {
			FaultReport other = fault;
			if (i < FAULT_REGISTERS)
				other.registers[i] = 1;
			else if (i == FAULT_REGISTERS)
				other.process = 14;
			else if (i == FAULT_REGISTERS + 1)
				other.stopped = 3;
			else if (i == FAULT_REGISTERS + 2)
				other.illegal = 1;
			else if (i == FAULT_REGISTERS + 3)
				other.agent_thread = "Cafe Debug's server thread";
			else if (i == FAULT_REGISTERS + 4)
				other.no_buttons = 1;
			else if (i == FAULT_REGISTERS + 5)
				other.in_kernel = 1;
			else
				other.panicked = 1;
			if (draw_fault (&canvas, &font, &other) == plain) {
				fprintf (stderr, "value %u is not on the %u line fault screen\n", i, canvas.height);
				return 1;
			}
		}
		/* The end of the longest panic message */
		FaultReport panic = fault;
		panic.panicked = 1;
		memset (panic.message, 'x', PANIC_MESSAGE - 1);
		plain = draw_fault (&canvas, &font, &panic);
		panic.message[PANIC_MESSAGE - 2] = 'y';
		if (draw_fault (&canvas, &font, &panic) == plain) {
			fprintf (stderr, "a long message is cut on the %u line fault screen\n", canvas.height);
			return 1;
		}
		free (canvas.pixels);
	}

	/* The longest report */
	FaultReport longest = { .process = 11, .thread = 179, .illegal = 1, .instruction = 0xe2000000, .stopped = 180 };
	longest.agent_thread = "Cafe Debug's server thread";
	longest.in_kernel = 1;
	for (uint32_t i = 0; i < FAULT_REGISTERS; i++)
		longest.registers[i] = 0xf0000000 + i;
	char text[FAULT_TEXT + 1];
	uint32_t length = write_fault_text (&longest, text);
	if (length > FAULT_TEXT)
		return 1;
	text[length] = 0;
	static const char expected[] =
		"\ncafe-debug: IOSU fault: IOS-NIM-BOSS thread 179 stopped in the kernel: illegal instruction at 0xe2000000, "
		"pid 11, Cafe Debug's server thread, other stopped threads: 179\n"
		"cafe-debug: pc f0000000 lr f0000001 sp f0000002 r0 f0000003\n"
		"cafe-debug: r1 f0000004 r2 f0000005 r3 f0000006 r4 f0000007\n"
		"cafe-debug: r5 f0000008 r6 f0000009 r7 f000000a r8 f000000b\n"
		"cafe-debug: r9 f000000c r10 f000000d r11 f000000e r12 f000000f\n";
	if (strcmp (text, expected)) {
		fprintf (stderr, "unexpected fault text: %s\n", text);
		return 1;
	}

	longest.illegal = longest.in_kernel = 0;
	longest.panicked = 1;
	memset (longest.message, 'x', PANIC_MESSAGE - 1);
	length = write_fault_text (&longest, text);
	if (length > FAULT_TEXT)
		return 1;
	text[length] = 0;
	char panic[FAULT_TEXT + 1];
	snprintf (panic, sizeof panic,
		  "\ncafe-debug: IOSU panic: IOS-NIM-BOSS thread 179 panicked, pid 11, Cafe Debug's server thread, "
		  "other stopped threads: 179\ncafe-debug: message: %s%s",
		  longest.message, strstr (expected, "\ncafe-debug: pc"));
	if (strcmp (text, panic)) {
		fprintf (stderr, "unexpected panic text: %s\n", text);
		return 1;
	}
	return 0;
}

int main (int argc, char **argv)
{
	if (check_log_screen () || check_log_colors_and_padding () || check_registers () || check_fault_screen ()
	    || check_panic_messages ())
		return 1;
	char text[4096];
	snprintf (text, sizeof text, "%s%s%s", memory_cause,
		  "00;36;18;547: ***\r"
		  "00;36;18;547: *** Illegal access of Foreground Bucket (0xE0000000 - 0xE4000000)\r"
		  "00;36;18;547: *** while current process is in Background.\r"
		  "00;36;18;547: ***\r",
		  context);
	if (check (text, REPORT_MEMORY, 0xe2800000))
		return 1;
	snprintf (text, sizeof text, "%s%sunclassified failure\r%s", memory_cause, context, context);
	if (check (text, REPORT_CRASHED, 0))
		return 1;
	snprintf (text, sizeof text, "%s00;36;18;548: COS encountered unrecoverable error\r"
				     "unclassified failure\r%s",
		  memory_cause, context);
	/* The first marker ends the report, so a following context is not part of it. */
	if (check (text, REPORT_STOPPED, 0))
		return 1;
	if (argc == 2) {
		FILE *file = fopen (argv[1], "rb");
		if (!file)
			return 1;
		fseek (file, 0, SEEK_END);
		long length = ftell (file);
		rewind (file);
		if (length < 0 || length > 0x100000)
			return 1;
		char *capture = calloc ((size_t) length + 1, 1);
		if (!capture || fread (capture, 1, length, file) != (size_t) length)
			return 1;
		fclose (file);
		int result = check (capture, REPORT_MEMORY, 0xe2800000);
		free (capture);
		if (result)
			return result;
	}
	puts ("crash cause diagnostics, panic messages, registers, log screen and IOSU fault screen passed");
	return 0;
}
