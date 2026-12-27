#include "truetype.h"

#define SHARED_ADDRESS 0xf8000000
#define SHARED_ENTRIES 4
#define SHARED_ENTRY_SIZE 0x1c
#define SHARED_LATIN_FONT 0xffcafe03

#define MOST_TABLES 64
#define MOST_POINTS 128
#define MOST_CONTOURS 8
#define MOST_ROW_EDGES 128
#define MOST_CROSSINGS 32
/* A letter may reach this many times its size away from its origin */
#define MOST_REACH 2
/* The straight pieces a curve is drawn in, as a power of two */
#define CURVE_BITS 2
/* Positions are in 1/64 pixel, and each row of pixels is looked at along four lines */
#define ONE_PIXEL 64
#define LINES 4

static uint32_t divide (uint32_t n, uint32_t d)
{
	uint32_t q = 0;
	for (int bit = 31; bit >= 0; bit--)
		if ((n >> bit) >= d) {
			n -= d << bit;
			q |= 1u << bit;
		}
	return q;
}

/* Bytes outside the font read as 0 */
static uint32_t read8 (const uint8_t *data, uint32_t length, uint32_t at)
{
	return at < length ? data[at] : 0;
}

static uint32_t read16 (const uint8_t *data, uint32_t length, uint32_t at)
{
	return read8 (data, length, at) << 8 | read8 (data, length, at + 1);
}

static uint32_t read32 (const uint8_t *data, uint32_t length, uint32_t at)
{
	return read16 (data, length, at) << 16 | read16 (data, length, at + 2);
}

/* The offset of a table, or 0 */
static uint32_t find_table (const uint8_t *data, uint32_t length, uint32_t tag)
{
	uint32_t count = read16 (data, length, 4);
	for (uint32_t i = 0; i < count && i < MOST_TABLES; i++) {
		uint32_t at = 12 + i * 16;
		if (read32 (data, length, at) == tag) {
			uint32_t offset = read32 (data, length, at + 8);
			return offset < length ? offset : 0;
		}
	}
	return 0;
}

/* The Unicode character map in segments (platform 3, encoding 1, format 4), or 0 */
static uint32_t find_map (const uint8_t *data, uint32_t length, uint32_t cmap)
{
	uint32_t count = read16 (data, length, cmap + 2);
	for (uint32_t i = 0; i < count && i < MOST_TABLES; i++) {
		uint32_t at = cmap + 4 + i * 8, map = cmap + read32 (data, length, at + 4);
		if (read32 (data, length, at) == 0x00030001 && map > cmap && map < length && read16 (data, length, map) == 4)
			return map;
	}
	return 0;
}

static uint32_t find_glyph (const uint8_t *data, uint32_t length, uint32_t map, uint32_t character)
{
	uint32_t doubled = read16 (data, length, map + 6) & ~1u;
	for (uint32_t i = 0; i < doubled; i += 2) {
		uint32_t end = map + 14 + i, start = end + doubled + 2, delta = start + doubled, range = delta + doubled;
		if (character > read16 (data, length, end))
			continue;
		uint32_t first = read16 (data, length, start), skip = read16 (data, length, range);
		if (character < first)
			return 0;
		uint32_t glyph = skip ? read16 (data, length, range + skip + 2 * (character - first)) : character;
		return glyph ? (glyph + read16 (data, length, delta)) & 0xffff : 0;
	}
	return 0;
}

int truetype_open (TrueType *font, const uint8_t *data, uint32_t length)
{
	uint32_t head = find_table (data, length, 0x68656164), cmap = find_table (data, length, 0x636d6170);
	uint32_t hhea = find_table (data, length, 0x68686561), hmtx = find_table (data, length, 0x686d7478);
	uint32_t loca = find_table (data, length, 0x6c6f6361), glyf = find_table (data, length, 0x676c7966);
	if (!head || !cmap || !hhea || !hmtx || !loca || !glyf)
		return 0;
	uint32_t map = find_map (data, length, cmap), advances = read16 (data, length, hhea + 34);
	uint32_t wide = read16 (data, length, head + 50);
	font->data = data;
	font->length = length;
	font->units = read16 (data, length, head + 18);
	font->cache = 0;
	if (!map || !advances || font->units < 16 || font->units > 16384)
		return 0;
	font->per_unit = divide ((1 << 20) + font->units / 2, font->units);
	for (uint32_t i = 0; i < TRUETYPE_LETTERS; i++) {
		uint32_t glyph = find_glyph (data, length, map, TRUETYPE_FIRST + i);
		uint32_t at = loca + glyph * (wide ? 4 : 2);
		uint32_t start = wide ? read32 (data, length, at) : 2 * read16 (data, length, at);
		uint32_t end = wide ? read32 (data, length, at + 4) : 2 * read16 (data, length, at + 2);
		if (!glyph || start > end || end > length - glyf || end - start > 0xffff)
			return 0;
		font->outlines[i] = glyf + start;
		font->lengths[i] = end - start;
		font->advances[i] = read16 (data, length, hmtx + 4 * (glyph < advances ? glyph : advances - 1));
		LetterBox box;
		if (font->advances[i] > MOST_REACH * font->units
		    || !truetype_letter (font, TRUETYPE_FIRST + i, TRUETYPE_MOST_SIZE, &box) || (i && !box.width))
			return 0;
	}
	return 1;
}

int truetype_open_shared (TrueType *font, const uint8_t *shared, uint32_t length)
{
	for (uint32_t i = 0; i < SHARED_ENTRIES; i++) {
		uint32_t entry = i * SHARED_ENTRY_SIZE;
		if (read32 (shared, length, entry) != SHARED_LATIN_FONT)
			continue;
		uint32_t offset = read32 (shared, length, entry + 12) - SHARED_ADDRESS;
		uint32_t size = read32 (shared, length, entry + 16);
		return offset < length && size <= length - offset && truetype_open (font, shared + offset, size);
	}
	return 0;
}

uint32_t truetype_advance (const TrueType *font, char c, uint32_t size)
{
	uint32_t i = (uint8_t) c - TRUETYPE_FIRST;
	return i < TRUETYPE_LETTERS ? (font->advances[i] * size * font->per_unit + (1 << 19)) >> 20 : 0;
}

typedef struct {
	int32_t x, y;
} Point;

static int add_edge (TrueType *font, Point from, Point to)
{
	if (from.y == to.y)
		return 1;
	if (font->edge_count == TRUETYPE_MOST_EDGES)
		return 0;
	int down = to.y > from.y;
	Point upper = down ? from : to, lower = down ? to : from;
	int32_t across = lower.x - upper.x;
	int32_t slope = divide ((uint32_t) (across < 0 ? -across : across) << 16, lower.y - upper.y);
	font->edges[font->edge_count++] = (TrueTypeEdge) { upper.y, lower.y, upper.x, down ? 1 : -1, across < 0 ? -slope : slope };
	return 1;
}

/* A curve from one point to another, pulled towards control */
static int add_curve (TrueType *font, Point from, Point control, Point to)
{
	int32_t steps = 1 << CURVE_BITS, half = 1 << (2 * CURVE_BITS - 1);
	Point last = from;
	for (int32_t t = 1; t <= steps; t++) {
		int32_t a = (steps - t) * (steps - t), b = 2 * t * (steps - t), c = t * t;
		Point next = { (a * from.x + b * control.x + c * to.x + half) >> (2 * CURVE_BITS),
			       (a * from.y + b * control.y + c * to.y + half) >> (2 * CURVE_BITS) };
		if (!add_edge (font, last, next))
			return 0;
		last = next;
	}
	return 1;
}

static Point middle (Point a, Point b)
{
	return (Point) { (a.x + b.x) >> 1, (a.y + b.y) >> 1 };
}

/* A closed contour. Two control points in a row have a point of the outline halfway between them. */
static int add_contour (TrueType *font, const Point *points, const uint8_t *on, uint32_t count)
{
	Point start = on[0] ? points[0] : (on[count - 1] ? points[count - 1] : middle (points[0], points[count - 1]));
	Point at = start, control = start;
	int curved = 0;
	for (uint32_t i = 0; i < count; i++) {
		if (on[i]) {
			if (!(curved ? add_curve (font, at, control, points[i]) : add_edge (font, at, points[i])))
				return 0;
			at = points[i];
			curved = 0;
			continue;
		}
		if (curved) {
			Point between = middle (control, points[i]);
			if (!add_curve (font, at, control, between))
				return 0;
			at = between;
		}
		control = points[i];
		curved = 1;
	}
	return curved ? add_curve (font, at, control, start) : add_edge (font, at, start);
}

/* Reads one axis of the points, each as a step from the last one. Returns the offset after them, or 0. */
static uint32_t read_axis (const uint8_t *data, uint32_t length, uint32_t at, const uint8_t *flags, uint32_t count,
			   uint32_t is_short, uint32_t is_same, int32_t *out, int32_t reach)
{
	int32_t value = 0;
	for (uint32_t i = 0; i < count; i++) {
		if (flags[i] & is_short) {
			int32_t step = read8 (data, length, at++);
			value += flags[i] & is_same ? step : -step;
		} else if (!(flags[i] & is_same)) {
			value += (int16_t) read16 (data, length, at);
			at += 2;
		}
		if (value > reach || value < -reach)
			return 0;
		out[2 * i] = value;
	}
	return at;
}

int truetype_letter (TrueType *font, char c, uint32_t size, LetterBox *box)
{
	*box = (LetterBox) { 0, 0, 0, 0 };
	font->edge_count = 0;
	uint32_t letter = (uint8_t) c - TRUETYPE_FIRST;
	if (letter >= TRUETYPE_LETTERS || !size || size > TRUETYPE_MOST_SIZE)
		return 0;
	const uint8_t *data = font->data + font->outlines[letter];
	uint32_t length = font->lengths[letter];
	if (!length)
		return 1;
	uint32_t contours = read16 (data, length, 0), at = 10 + 2 * contours;
	if (!contours || contours > MOST_CONTOURS)
		return 0;
	uint32_t count = read16 (data, length, at - 2) + 1;
	if (count > MOST_POINTS)
		return 0;
	at += 2 + read16 (data, length, at);

	uint8_t flags[MOST_POINTS];
	for (uint32_t i = 0; i < count;) {
		uint32_t flag = read8 (data, length, at++), times = flag & 8 ? read8 (data, length, at++) + 1 : 1;
		while (times-- && i < count)
			flags[i++] = flag;
	}
	Point points[MOST_POINTS];
	int32_t reach = MOST_REACH * font->units;
	at = read_axis (data, length, at, flags, count, 2, 16, &points[0].x, reach);
	if (!at || !(at = read_axis (data, length, at, flags, count, 4, 32, &points[0].y, reach)) || at > length)
		return 0;

	int32_t scale = (size * font->per_unit) << 2, half = 1 << 15;
	int32_t left = 0x7fffffff, right = -left, top = left, bottom = -left;
	for (uint32_t i = 0; i < count; i++) {
		int32_t x = (points[i].x * scale + half) >> 16, y = -((points[i].y * scale + half) >> 16);
		points[i] = (Point) { x, y };
		flags[i] &= 1;
		left = x < left ? x : left;
		right = x > right ? x : right;
		top = y < top ? y : top;
		bottom = y > bottom ? y : bottom;
	}
	box->left = left >> 6;
	box->top = top >> 6;
	box->width = ((right + ONE_PIXEL - 1) >> 6) - box->left;
	box->height = ((bottom + ONE_PIXEL - 1) >> 6) - box->top;
	if (box->width > TRUETYPE_MOST_WIDTH)
		return 0;

	for (uint32_t i = 0, first = 0; i < contours; i++) {
		uint32_t end = read16 (data, length, 10 + 2 * i) + 1;
		if (end <= first || end > count || !add_contour (font, points + first, flags + first, end - first))
			return 0;
		first = end;
	}
	return 1;
}

/* Adds the part of each pixel that lies between two positions on a line */
static void cover (uint16_t *sums, int32_t from, int32_t to, int32_t width)
{
	from = from < 0 ? 0 : from;
	to = to > width * ONE_PIXEL ? width * ONE_PIXEL : to;
	while (from < to) {
		int32_t pixel = from >> 6, end = (pixel + 1) * ONE_PIXEL;
		end = end < to ? end : to;
		sums[pixel] += end - from;
		from = end;
	}
}

void truetype_row (const TrueType *font, const LetterBox *box, int32_t row, uint8_t coverage[TRUETYPE_MOST_WIDTH])
{
	uint16_t sums[TRUETYPE_MOST_WIDTH];
	for (int32_t i = 0; i < box->width; i++)
		sums[i] = 0;
	int32_t top = (box->top + row) * ONE_PIXEL;
	const TrueTypeEdge *here[MOST_ROW_EDGES];
	uint32_t edges_here = 0;
	for (uint32_t i = 0; i < font->edge_count && edges_here < MOST_ROW_EDGES; i++)
		if (font->edges[i].top < top + ONE_PIXEL && font->edges[i].bottom > top)
			here[edges_here++] = &font->edges[i];
	for (int32_t line = 0; line < LINES; line++) {
		int32_t y = top + (2 * line + 1) * ONE_PIXEL / (2 * LINES);
		struct {
			int32_t x, direction;
		} crossings[MOST_CROSSINGS];
		uint32_t count = 0;
		for (uint32_t i = 0; i < edges_here && count < MOST_CROSSINGS; i++) {
			const TrueTypeEdge *edge = here[i];
			if (y < edge->top || y >= edge->bottom)
				continue;
			int32_t x = edge->x + (((y - edge->top) * edge->slope) >> 16) - box->left * ONE_PIXEL;
			uint32_t k = count++;
			for (; k && crossings[k - 1].x > x; k--)
				crossings[k] = crossings[k - 1];
			crossings[k].x = x;
			crossings[k].direction = edge->direction;
		}
		int32_t inside = 0;
		for (uint32_t i = 0; i + 1 < count; i++) {
			inside += crossings[i].direction;
			if (inside)
				cover (sums, crossings[i].x, crossings[i + 1].x, box->width);
		}
	}
	/* A pixel that is all inside sums up to 256 */
	for (int32_t i = 0; i < box->width; i++)
		coverage[i] = sums[i] - (sums[i] >> 8);
}

struct CachedLetter {
	uint32_t size, pixels;
	LetterBox box;
};

void truetype_cache (TrueType *font, void *memory, uint32_t length)
{
	uint32_t letters = TRUETYPE_LETTERS * sizeof (struct CachedLetter);
	font->cache = length >= letters ? memory : 0;
	font->cache_length = length;
	font->cached = letters;
	for (uint32_t i = 0; font->cache && i < TRUETYPE_LETTERS; i++)
		font->cache[i].size = 0;
}

const uint8_t *truetype_cached (TrueType *font, char c, uint32_t size, LetterBox *box)
{
	uint32_t i = (uint8_t) c - TRUETYPE_FIRST;
	if (!font->cache || i >= TRUETYPE_LETTERS)
		return 0;
	struct CachedLetter *letter = &font->cache[i];
	uint8_t *memory = (uint8_t *) font->cache;
	if (letter->size == size) {
		*box = letter->box;
		return memory + letter->pixels;
	}
	if (!truetype_letter (font, c, size, box)
	    || (uint32_t) (box->width * box->height) > font->cache_length - font->cached)
		return 0;
	uint8_t row[TRUETYPE_MOST_WIDTH], *out = memory + font->cached;
	*letter = (struct CachedLetter) { size, font->cached, *box };
	for (int32_t y = 0; y < box->height; y++) {
		truetype_row (font, box, y, row);
		for (int32_t x = 0; x < box->width; x++)
			*out++ = row[x];
	}
	font->cached = out - memory;
	return memory + letter->pixels;
}
