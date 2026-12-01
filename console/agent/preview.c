/* Renders the crash screen on the PC: preview [--log] <fonts.bin> <syslog text> <width> <height> <out.ppm>.
 * Like the agent, it parses only the last REPORT_TEXT bytes of the text. --log renders the transition
 * screen's log instead. */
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
	if (log) {
		argv++;
		argc--;
	}
	if (argc != 6) {
		fprintf (stderr, "usage: %s [--log] fonts.bin syslog.txt width height out.ppm\n", argv[0]);
		return 1;
	}
	long font_size, text_size;
	Fonts *fonts = read_file (argv[1], &font_size);
	char *text = read_file (argv[2], &text_size);
	if (!fonts || !text)
		return 1;
	if (text_size > REPORT_TEXT) {
		text += text_size - REPORT_TEXT;
		text_size = REPORT_TEXT;
	}
	Canvas canvas = { 0, 0, atoi (argv[3]), atoi (argv[4]) };
	canvas.pitch = (canvas.width + PITCH_ALIGNMENT - 1) / PITCH_ALIGNMENT * PITCH_ALIGNMENT;
	canvas.pixels = calloc (canvas.pitch * canvas.height, 4);

	if (log) {
		draw_log_screen (&canvas, fonts, text, text_size);
	} else {
		static CrashReport report;
		parse_report (text, text_size, &report);
		draw_crash_screen (&canvas, fonts, &report);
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
