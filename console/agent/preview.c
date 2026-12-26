/* Renders the crash screen on the PC: preview [--log|--fault|--panic] <font.bin> <syslog text> <width> <height> <out.ppm>.
 * Like the agent, it parses only the last REPORT_TEXT bytes of the text. --log renders the transition
 * screen's log instead, and --fault and --panic the screen of a made-up fault or panic in IOS-FS, without using the text.
 * With WIIU_FONT set to a copy of the console's CafeStd.ttf it uses that font, as the agent does on the console. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "block.h"

/* The display controller's pitch is a multiple of 32 pixels */
#define PITCH_ALIGNMENT 32

static void *read_file (const char *path, long *size)
{
	FILE *file = fopen (path, "rb");
	if (!file)
		return NULL;
	fseek (file, 0, SEEK_END);
	*size = ftell (file);
	fseek (file, 0, SEEK_SET);
	void *data = malloc (*size);
	if (fread (data, 1, *size, file) != (size_t) *size)
		return NULL;
	fclose (file);
	return data;
}

int main (int argc, char **argv)
{
	int log = argc == 7 && !strcmp (argv[1], "--log");
	int fault = argc == 7 && !strcmp (argv[1], "--fault");
	int panic = argc == 7 && !strcmp (argv[1], "--panic");
	if (log || fault || panic) {
		argv++;
		argc--;
	}
	if (argc != 6) {
		fprintf (stderr, "usage: %s [--log|--fault|--panic] font.bin syslog.txt width height out.ppm\n", argv[0]);
		return 1;
	}
	long font_size, text_size;
	Font *font = read_file (argv[1], &font_size);
	char *text = read_file (argv[2], &text_size);
	if (!font || !text)
		return 1;
	static TrueType console_font;
	TrueType *outlines = 0;
	if (getenv ("WIIU_FONT")) {
		long length;
		uint8_t *data = read_file (getenv ("WIIU_FONT"), &length);
		if (!data || !truetype_open (&console_font, data, length)) {
			fprintf (stderr, "WIIU_FONT is not a usable TrueType font\n");
			return 1;
		}
		static uint32_t letters[0x3c000 / 4];
		truetype_cache (&console_font, letters, sizeof letters);
		outlines = &console_font;
	}
	if (text_size > REPORT_TEXT) {
		text += text_size - REPORT_TEXT;
		text_size = REPORT_TEXT;
	}
	Canvas canvas = { 0, 0, atoi (argv[3]), atoi (argv[4]) };
	canvas.pitch = (canvas.width + PITCH_ALIGNMENT - 1) / PITCH_ALIGNMENT * PITCH_ALIGNMENT;
	canvas.pixels = calloc (canvas.pitch * canvas.height, 4);

	if (log) {
		draw_log_screen (&canvas, font, text, text_size);
	} else if (fault || panic) {
		static FaultReport report = {
			.process = 5,
			.thread = 42,
			.registers = { 0x107f1a2c, 0x107f19f8, 0x1083e2d8, 0x00000000, 0x0505a000, 0x00000200, 0x00000200,
				       0x10834120, 0x00000000, 0x1083e340, 0x00000005, 0x10835a00, 0x00000001, 0x11f01000,
				       0x1083e30c, 0x1083e2f0 },
			.stopped = 3,
		};
		if (panic) {
			report.panicked = 1;
			strcpy (report.message, "FSA: made-up panic at line 1234 of a source file with a rather long name, "
						"to show how the message wraps on each screen");
		}
		draw_fault_screen (&canvas, font, outlines, &report);
	} else {
		static CrashReport report;
		parse_report (text, text_size, &report);
		draw_crash_screen (&canvas, font, outlines, &report);
	}

	FILE *out = fopen (argv[5], "wb");
	fprintf (out, "P6\n%u %u\n255\n", canvas.width, canvas.height);
	for (uint32_t y = 0; y < canvas.height; y++)
		for (uint32_t x = 0; x < canvas.width; x++) {
			uint32_t p = canvas.pixels[y * canvas.pitch + x];
			fputc (p >> 24, out);
			fputc (p >> 16, out);
			fputc (p >> 8, out);
		}
	fclose (out);
	return 0;
}
