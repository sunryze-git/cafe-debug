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

/* The log screen with a font whose every glyph is a full block: each pixel is written, the newest line
 * wraps into the bottom rows, and drawing over an old frame gives the same frame as drawing on a new one */
#define LOG_WIDTH 64
#define LOG_HEIGHT 48
#define LOG_PITCH 64
#define LOG_BACKGROUND 0x0e1113ff
#define LOG_TEXT 0xc9d1d4ff

static int check_log_screen (void)
{
	static Fonts fonts;
	memset (fonts.small, 0xff, sizeof fonts.small);
	static uint32_t first[LOG_PITCH * LOG_HEIGHT], second[LOG_PITCH * LOG_HEIGHT];
	for (uint32_t i = 0; i < LOG_PITCH * LOG_HEIGHT; i++)
		first[i] = second[i] = 0x12345678;
	Canvas a = { first, LOG_PITCH, LOG_WIDTH, LOG_HEIGHT }, b = { second, LOG_PITCH, LOG_WIDTH, LOG_HEIGHT };
	static const char text[] = "cut\nolder\nsecond line\n";
	draw_log_screen (&a, &fonts, text, strlen (text));
	static const char other[] = "\nsomething else entirely\n";
	draw_log_screen (&b, &fonts, other, strlen (other));
	draw_log_screen (&b, &fonts, text, strlen (text));
	for (uint32_t i = 0; i < LOG_PITCH * LOG_HEIGHT; i++)
		if (first[i] != LOG_BACKGROUND && first[i] != LOG_TEXT) {
			fprintf (stderr, "log pixel %u not written: %08x\n", i, first[i]);
			return 1;
		}
	if (memcmp (first, second, sizeof first)) {
		fprintf (stderr, "the log screen depends on the frame under it\n");
		return 1;
	}
	/* One margin pixel; 7 columns and 2 rows at y 15 and 31: "second " above, "line" below, so x = 1 + 4 * 8
	 * is empty */
	uint32_t bottom = (LOG_HEIGHT - 2) * LOG_PITCH, top = 16 * LOG_PITCH;
	if (first[bottom + 1] != LOG_TEXT || first[bottom + 1 + 4 * 8] != LOG_BACKGROUND
	    || first[top + 1 + 6 * 8] != LOG_TEXT || first[0] != LOG_BACKGROUND) {
		fprintf (stderr, "the log screen's rows are not where expected\n");
		return 1;
	}
	return 0;
}

int main (int argc, char **argv)
{
	if (check_log_screen ())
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
	puts ("crash cause diagnostics and log screen passed");
	return 0;
}
