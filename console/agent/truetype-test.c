/* The font reader, with a made-up font: every letter is a square with a square hole, except "o", a diamond of four
 * curves. With the path of a real font as argument, it also has to open that one, before and after damage. */
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "truetype.h"

#define UNITS 1000
#define SHARED_FONT 0x400
#define SHARED_SIZE 0x3000

static uint8_t font_data[0x2000];
static uint32_t font_length;

static void put16 (uint8_t *at, uint32_t value)
{
	at[0] = value >> 8;
	at[1] = value;
}

static void put32 (uint8_t *at, uint32_t value)
{
	put16 (at, value >> 16);
	put16 (at + 2, value);
}

/* Starts the next table and returns where it goes */
static uint8_t *table (uint32_t index, const char *tag, uint32_t length)
{
	uint8_t *entry = font_data + 12 + index * 16;
	memcpy (entry, tag, 4);
	put32 (entry + 8, font_length);
	put32 (entry + 12, length);
	uint8_t *at = font_data + font_length;
	font_length += (length + 3) & ~3u;
	assert (font_length <= sizeof font_data);
	return at;
}

/* Points as x, y, on the curve; every coordinate in two bytes */
static uint32_t put_outline (uint8_t *at, const int (*points)[3], uint32_t count, uint32_t contours)
{
	put16 (at, contours);
	uint8_t *p = at + 10;
	for (uint32_t i = 1; i <= contours; i++, p += 2)
		put16 (p, i * count / contours - 1);
	put16 (p, 0);
	p += 2;
	for (uint32_t i = 0; i < count; i++)
		*p++ = points[i][2];
	for (uint32_t axis = 0; axis < 2; axis++)
		for (uint32_t i = 0; i < count; i++, p += 2)
			put16 (p, points[i][axis] - (i ? points[i - 1][axis] : 0));
	return (p - at + 1) & ~1u;
}

static void build_font (void)
{
	/* The hole runs the other way */
	static const int box[][3] = { { 0, 0, 1 }, { 0, 800, 1 }, { 800, 800, 1 }, { 800, 0, 1 }, { 200, 200, 1 }, { 600, 200, 1 }, { 600, 600, 1 }, { 200, 600, 1 } };
	/* Only control points: the outline passes halfway between them */
	static const int round[][3] = { { 0, 0, 0 }, { 0, 800, 0 }, { 800, 800, 0 }, { 800, 0, 0 } };
	memset (font_data, 0, sizeof font_data);
	put32 (font_data, 0x00010000);
	put16 (font_data + 4, 6);
	font_length = 12 + 6 * 16;
	uint8_t *head = table (0, "head", 54);
	put16 (head + 18, UNITS);
	uint8_t *hhea = table (1, "hhea", 36);
	/* Every glyph after the second has its advance */
	put16 (hhea + 34, 2);
	uint8_t *hmtx = table (2, "hmtx", 8);
	put16 (hmtx + 4, 900);
	/* Glyphs 1 to 95 are the letters; the space is empty */
	uint8_t *cmap = table (3, "cmap", 12 + 32);
	put16 (cmap + 2, 1);
	put32 (cmap + 4, 0x00030001);
	put32 (cmap + 8, 12);
	uint8_t *map = cmap + 12;
	put16 (map, 4);
	put16 (map + 6, 4);
	put16 (map + 14, 0x7e);
	put16 (map + 16, 0xffff);
	put16 (map + 20, 0x20);
	put16 (map + 22, 0xffff);
	put16 (map + 24, 0x10000 + 1 - 0x20);
	put16 (map + 26, 1);
	uint8_t *loca = table (4, "loca", 2 * 97), *glyf = table (5, "glyf", 95 * 56);
	uint32_t at = 0;
	for (uint32_t glyph = 0; glyph < 97; glyph++) {
		put16 (loca + 2 * glyph, at / 2);
		if (glyph == 1 + 'o' - 0x20)
			at += put_outline (glyf + at, round, 4, 1);
		else if (glyph > 1 && glyph <= 95)
			at += put_outline (glyf + at, box, 8, 2);
	}
	assert (at <= 95 * 56);
}

static uint32_t area (TrueType *font, char c, uint32_t size, LetterBox *box)
{
	uint8_t row[TRUETYPE_MOST_WIDTH];
	uint32_t sum = 0;
	assert (truetype_letter (font, c, size, box));
	for (int32_t y = 0; y < box->height; y++) {
		truetype_row (font, box, y, row);
		for (int32_t x = 0; x < box->width; x++) {
			sum += row[x];
		}
	}
	return sum;
}

/* Kept letters are the ones that would be drawn, at every size, and never outside the memory */
static void cache (TrueType *font)
{
	for (uint32_t length = 0; length < 60000; length += 4999) {
		uint8_t *memory = malloc (length + 1);
		uint32_t kept = 0;
		truetype_cache (font, memory, length);
		for (uint32_t i = 0; i < 6 * TRUETYPE_LETTERS; i++) {
			char c = TRUETYPE_FIRST + i % TRUETYPE_LETTERS;
			uint32_t size = i / TRUETYPE_LETTERS % 3 == 2 ? 28 : 14;
			LetterBox box, expected;
			const uint8_t *pixels = truetype_cached (font, c, size, &box);
			if (!pixels)
				continue;
			kept++;
			assert (truetype_letter (font, c, size, &expected) && !memcmp (&box, &expected, sizeof box));
			for (int32_t y = 0; y < box.height; y++) {
				uint8_t row[TRUETYPE_MOST_WIDTH];
				truetype_row (font, &box, y, row);
				assert (!memcmp (row, pixels + y * box.width, box.width));
			}
		}
		assert (length < 40000 ? kept < 6 * TRUETYPE_LETTERS : kept > 2 * TRUETYPE_LETTERS);
		free (memory);
	}
	truetype_cache (font, 0, 0);
}

static void letters (void)
{
	static TrueType font;
	assert (truetype_open (&font, font_data, font_length));
	assert (truetype_advance (&font, 'A', 20) == 18 && truetype_advance (&font, '~', 20) == 18);
	LetterBox box;
	/* 16 pixels wide less a hole of 8, on the baseline */
	assert (area (&font, 'A', 20, &box) == (16 * 16 - 8 * 8) * 255);
	assert (box.left == 0 && box.top == -16 && box.width == 16 && box.height == 16);
	uint8_t row[TRUETYPE_MOST_WIDTH];
	truetype_row (&font, &box, 8, row);
	assert (row[3] == 255 && row[4] == 0 && row[11] == 0 && row[12] == 255);
	/* Half a pixel at the right edge and at the top */
	assert (truetype_letter (&font, 'A', 10, &box) && box.width == 8);
	/* The curves cover 5/6 of the square around them, and the four straight pieces of each 1/48 less */
	uint32_t round = area (&font, 'o', 60, &box);
	assert (round > 48 * 48 * 255 * 81 / 100 && round < 48 * 48 * 255 * 815 / 1000);
	assert (area (&font, ' ', 20, &box) == 0 && !box.width);
	assert (!truetype_letter (&font, 0x7f, 20, &box) && !truetype_letter (&font, (char) 0xe9, 20, &box));
	assert (!truetype_letter (&font, 'A', TRUETYPE_MOST_SIZE + 1, &box));
	cache (&font);
}

/* Cafe OS's table, with the Latin font third */
static void shared (void)
{
	static TrueType font;
	uint8_t *data = calloc (1, SHARED_SIZE);
	assert (font_length <= SHARED_SIZE - SHARED_FONT);
	assert (!truetype_open_shared (&font, data, SHARED_SIZE));
	for (uint32_t i = 0; i < 4; i++)
		put32 (data + i * 0x1c, 0xffcafe01 + i);
	uint8_t *entry = data + 2 * 0x1c;
	put32 (entry + 12, 0xf8000000 + SHARED_FONT);
	put32 (entry + 16, font_length);
	memcpy (data + SHARED_FONT, font_data, font_length);
	assert (truetype_open_shared (&font, data, SHARED_SIZE) && font.data == data + SHARED_FONT);
	/* An address or size outside the shared data */
	put32 (entry + 16, SHARED_SIZE - SHARED_FONT + 1);
	assert (!truetype_open_shared (&font, data, SHARED_SIZE));
	put32 (entry + 16, font_length);
	put32 (entry + 12, 0xf8000000 + SHARED_SIZE);
	assert (!truetype_open_shared (&font, data, SHARED_SIZE));
	put32 (entry + 12, 0x10000000);
	assert (!truetype_open_shared (&font, data, SHARED_SIZE));
	free (data);
}

/* Damaged fonts open or not, but nothing is read or written outside them: run under AddressSanitizer */
static void damage (const uint8_t *original, uint32_t length, uint32_t rounds)
{
	static TrueType font;
	uint32_t random = 1, opened = 0;
	uint8_t *data = malloc (length);
	for (uint32_t i = 0; i < rounds; i++) {
		memcpy (data, original, length);
		uint32_t changes = 1 + i % 4;
		for (uint32_t k = 0; k < changes; k++) {
			random = random * 1103515245 + 12345;
			uint32_t at = (random >> 8) % (i % 2 ? length : (length < 400 ? length : 400));
			random = random * 1103515245 + 12345;
			data[at] = random >> 16;
		}
		uint32_t cut = i % 8 == 7 ? (random >> 4) % length : length;
		uint8_t *exact = malloc (cut ? cut : 1);
		memcpy (exact, data, cut);
		if (truetype_open (&font, exact, cut)) {
			LetterBox box;
			opened++;
			for (char c = TRUETYPE_FIRST; c < TRUETYPE_LAST; c++)
				if (truetype_letter (&font, c, 14 + i % 50, &box))
					area (&font, c, 14 + i % 50, &box);
		}
		free (exact);
	}
	free (data);
	assert (opened && opened < rounds);
}

int main (int argc, char **argv)
{
	build_font ();
	letters ();
	shared ();
	damage (font_data, font_length, 5000);
	if (argc > 1) {
		FILE *file = fopen (argv[1], "rb");
		assert (file);
		static uint8_t real[4 << 20];
		uint32_t length = fread (real, 1, sizeof real, file);
		fclose (file);
		static TrueType font;
		assert (truetype_open (&font, real, length));
		LetterBox box;
		for (char c = TRUETYPE_FIRST; c <= TRUETYPE_LAST; c++)
			for (uint32_t size = 12; size <= TRUETYPE_MOST_SIZE; size++)
				area (&font, c, size, &box);
		cache (&font);
		damage (real, length, 60);
	}
	puts ("TrueType: letters, holes, curves, kept letters, the shared font table and damaged fonts passed");
	return 0;
}
