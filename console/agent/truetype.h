/* Reads letters out of a TrueType font in memory, without copying it: the console keeps its own font loaded for
 * every program. Every read is checked, since a fault here would be one in IOS-MCP. Integer only and without
 * library calls, as render.c. */
#pragma once
#include <stdint.h>

#define TRUETYPE_FIRST 0x20
#define TRUETYPE_LAST 0x7e
#define TRUETYPE_LETTERS (TRUETYPE_LAST - TRUETYPE_FIRST + 1)
/* The largest letter size in pixels, and the widest letter at that size */
#define TRUETYPE_MOST_SIZE 64
#define TRUETYPE_MOST_WIDTH 96

/* The most lines a letter's outline is made of; the console's font has up to 307 */
#define TRUETYPE_MOST_EDGES 320

/* A line of an outline that crosses rows, from its upper end, in 1/64 pixel */
typedef struct {
	int16_t top, bottom, x, direction;
	int32_t slope;
} TrueTypeEdge;

typedef struct {
	const uint8_t *data;
	uint32_t length, units;
	/* Where each letter's outline is, 0 bytes long for an empty letter, and its advance in font units */
	uint32_t outlines[TRUETYPE_LETTERS];
	uint16_t lengths[TRUETYPE_LETTERS], advances[TRUETYPE_LETTERS];
	/* 1 / units, in 1/2^20 */
	uint32_t per_unit;
	/* Letters already drawn, and the bytes used and there in all */
	struct CachedLetter *cache;
	uint32_t cached, cache_length;
	/* The outline of the last letter */
	TrueTypeEdge edges[TRUETYPE_MOST_EDGES];
	uint32_t edge_count;
} TrueType;

/* Reads the font, and returns 0 unless it has every printable ASCII character as a plain outline */
int truetype_open (TrueType *font, const uint8_t *data, uint32_t length);

/* Finds the console's Latin font in the data that Cafe OS shares with every program */
int truetype_open_shared (TrueType *font, const uint8_t *shared, uint32_t length);

/* In pixels, for letters of the given size */
uint32_t truetype_advance (const TrueType *font, char c, uint32_t size);

/* Finds the pixels a letter covers, from its origin on the baseline, y downwards. Holds until the next call. Returns 0 for one that
 * cannot be drawn. */
typedef struct {
	int32_t left, top, width, height;
} LetterBox;
int truetype_letter (TrueType *font, char c, uint32_t size, LetterBox *box);

/* How much of each pixel in a row of the letter, from box.left on, is inside it, from 0 to 255 */
void truetype_row (const TrueType *font, const LetterBox *box, int32_t row, uint8_t coverage[TRUETYPE_MOST_WIDTH]);

/* Keeps letters in memory, word aligned, to draw each only once. Forgets those of before. */
void truetype_cache (TrueType *font, void *memory, uint32_t length);

/* The rows of a letter one after the other, box.width bytes each, or 0 when it cannot be drawn or kept */
const uint8_t *truetype_cached (TrueType *font, char c, uint32_t size, LetterBox *box);
