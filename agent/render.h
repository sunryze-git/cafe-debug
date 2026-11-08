/* The crash screen's drawing, free of any console call so that it runs both in IOS-MCP (screen.c)
 * and on the PC (preview.c). Pixels are 32-bit RGBX values. */
#pragma once
#include <stdint.h>

typedef struct {
	uint32_t *pixels;
	uint32_t pitch, width, height;
} Canvas;

/* fonts.py: glyphs 0x20 to 0x7e, rows of 1 (8x16) or 2 (16x32) bytes, most significant bit left */
typedef struct {
	uint32_t magic, length;
	uint8_t small[95 * 16];
	uint8_t large[95 * 32 * 2];
} Fonts;
#define FONTS_MAGIC 0x464e5431

#define STACK_LINES 8
#define RAW_LINES 12
#define LINE_LENGTH 96

typedef struct {
	char cause[LINE_LENGTH * 2];
	char process[LINE_LENGTH];
	char srr0[LINE_LENGTH];
	char lr[LINE_LENGTH];
	uint32_t registers[32];
	int has_registers;
	char stack[STACK_LINES][LINE_LENGTH];
	int stack_count;
	/* For reports without a thread context: the last lines before the fatal error */
	char raw[RAW_LINES][LINE_LENGTH];
	int raw_count;
} CrashReport;

/* Parses the kernel's report from syslog text that ends at "COS encountered unrecoverable error" */
void parse_report (const char *text, uint32_t length, CrashReport *report);

void draw_crash_screen (const Canvas *canvas, const Fonts *fonts, const CrashReport *report);
