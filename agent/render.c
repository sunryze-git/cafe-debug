/* The crash screen: a sad cat, what happened, the registers and the stack trace. Integer only and
 * without library calls, since the IOS-MCP build links nothing: divisions are by constants, or go
 * through divide(). At -Os, GCC still calls __aeabi_idiv for some constant divisors (/7, /40 in a
 * loop), so the IOS-MCP link fails when one appears. Shapes are smoothed by testing 4x4 points per
 * pixel, in 1/8 pixel units. */
#include "render.h"

#define RGB(r, g, b) (((uint32_t) (r) << 24) | ((uint32_t) (g) << 16) | ((uint32_t) (b) << 8) | 0xff)

#define BACKGROUND_TOP RGB (0x33, 0x25, 0x52)
#define BACKGROUND_BOTTOM RGB (0x1a, 0x13, 0x2e)
#define PANEL RGB (0x3d, 0x2f, 0x63)
#define CAT RGB (0xff, 0xdc, 0xb0)
#define INK RGB (0x2b, 0x1f, 0x45)
#define NOSE RGB (0xff, 0x8f, 0xab)
#define TITLE RGB (0xff, 0xf3, 0xf7)
#define TEXT RGB (0xf1, 0xea, 0xff)
#define MUTED RGB (0xb6, 0xa6, 0xd8)
#define HEADING RGB (0xff, 0x9e, 0xb8)
#define VALUE RGB (0xff, 0xd8, 0x6e)

/* Coordinates are designed for 1080 lines and scaled to the canvas */
#define S(n) ((uint32_t) (n) * canvas->height / 1080)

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

static uint32_t isqrt (uint32_t n)
{
	uint32_t root = 0;
	for (uint32_t bit = 1u << 30; bit; bit >>= 2)
		if (n >= root + bit) {
			n -= root + bit;
			root = (root >> 1) + bit;
		} else {
			root >>= 1;
		}
	return root;
}

static uint32_t blend (uint32_t under, uint32_t over, uint32_t coverage)
{
	if (coverage >= 16)
		return over;
	uint32_t result = 0xff;
	for (int shift = 8; shift < 32; shift += 8) {
		uint32_t a = (under >> shift) & 0xff, b = (over >> shift) & 0xff;
		result |= ((a * (16 - coverage) + b * coverage) >> 4) << shift;
	}
	return result;
}

static void fill_rect (const Canvas *canvas, int32_t x0, int32_t y0, int32_t x1, int32_t y1, uint32_t color)
{
	if (x0 < 0)
		x0 = 0;
	if (y0 < 0)
		y0 = 0;
	if (x1 > (int32_t) canvas->width)
		x1 = canvas->width;
	if (y1 > (int32_t) canvas->height)
		y1 = canvas->height;
	for (int32_t y = y0; y < y1; y++) {
		uint32_t *row = canvas->pixels + y * canvas->pitch;
		for (int32_t x = x0; x < x1; x++)
			row[x] = color;
	}
}

static void fill_gradient (const Canvas *canvas, uint32_t top, uint32_t bottom)
{
	uint32_t step = divide (16 << 12, canvas->height);
	for (uint32_t y = 0; y < canvas->height; y++) {
		uint32_t color = blend (top, bottom, (y * step) >> 12);
		uint32_t *row = canvas->pixels + y * canvas->pitch;
		for (uint32_t x = 0; x < canvas->width; x++)
			row[x] = color;
	}
}

/* A shape answers whether a point in 1/8 pixel units is inside it */
typedef int (*Inside) (const void *shape, int32_t x, int32_t y);

static void fill_shape (const Canvas *canvas, int32_t x0, int32_t y0, int32_t x1, int32_t y1, Inside inside,
	const void *shape, uint32_t color)
{
	if (x0 < 0)
		x0 = 0;
	if (y0 < 0)
		y0 = 0;
	if (x1 > (int32_t) canvas->width)
		x1 = canvas->width;
	if (y1 > (int32_t) canvas->height)
		y1 = canvas->height;
	for (int32_t y = y0; y < y1; y++) {
		uint32_t *row = canvas->pixels + y * canvas->pitch;
		for (int32_t x = x0; x < x1; x++) {
			uint32_t coverage = 0;
			for (int32_t sy = 1; sy < 8; sy += 2)
				for (int32_t sx = 1; sx < 8; sx += 2)
					coverage += inside (shape, x * 8 + sx, y * 8 + sy);
			if (coverage)
				row[x] = blend (row[x], color, coverage);
		}
	}
}

typedef struct {
	int32_t cx, cy, rx, ry;
} Ellipse;

static int inside_ellipse (const void *shape, int32_t x, int32_t y)
{
	const Ellipse *e = shape;
	int64_t dx = x - e->cx, dy = y - e->cy, rx = e->rx, ry = e->ry;
	return dx * dx * ry * ry + dy * dy * rx * rx <= rx * rx * ry * ry;
}

static void fill_ellipse (const Canvas *canvas, int32_t cx, int32_t cy, int32_t rx, int32_t ry, uint32_t color)
{
	Ellipse e = { cx * 8, cy * 8, rx * 8, ry * 8 };
	fill_shape (canvas, cx - rx - 1, cy - ry - 1, cx + rx + 2, cy + ry + 2, inside_ellipse, &e, color);
}

/* The upper part of a ring, down to y_max: a frown */
typedef struct {
	int32_t cx, cy, outer, inner, y_max;
} Arc;

static int inside_arc (const void *shape, int32_t x, int32_t y)
{
	const Arc *a = shape;
	int64_t dx = x - a->cx, dy = y - a->cy, d = dx * dx + dy * dy;
	return y <= a->y_max && d <= (int64_t) a->outer * a->outer && d >= (int64_t) a->inner * a->inner;
}

static void draw_frown (const Canvas *canvas, int32_t cx, int32_t cy, int32_t radius, int32_t thickness,
	int32_t depth, uint32_t color)
{
	int32_t outer = radius + thickness / 2, inner = radius - thickness / 2, y_max = cy - depth;
	Arc arc = { cx * 8, cy * 8, outer * 8, inner * 8, y_max * 8 };
	fill_shape (canvas, cx - outer - 1, cy - outer - 1, cx + outer + 2, y_max + 1, inside_arc, &arc, color);
	int32_t reach = isqrt (radius * radius - depth * depth);
	fill_ellipse (canvas, cx - reach, y_max, thickness / 2, thickness / 2, color);
	fill_ellipse (canvas, cx + reach, y_max, thickness / 2, thickness / 2, color);
}

typedef struct {
	int32_t x[3], y[3];
} Triangle;

static int64_t edge (const Triangle *t, int a, int b, int32_t x, int32_t y)
{
	return (int64_t) (t->x[b] - t->x[a]) * (y - t->y[a]) - (int64_t) (t->y[b] - t->y[a]) * (x - t->x[a]);
}

static int inside_triangle (const void *shape, int32_t x, int32_t y)
{
	const Triangle *t = shape;
	int64_t e0 = edge (t, 0, 1, x, y), e1 = edge (t, 1, 2, x, y), e2 = edge (t, 2, 0, x, y);
	return (e0 >= 0 && e1 >= 0 && e2 >= 0) || (e0 <= 0 && e1 <= 0 && e2 <= 0);
}

static void fill_triangle (const Canvas *canvas, int32_t x0, int32_t y0, int32_t x1, int32_t y1, int32_t x2,
	int32_t y2, uint32_t color)
{
	Triangle t = { { x0 * 8, x1 * 8, x2 * 8 }, { y0 * 8, y1 * 8, y2 * 8 } };
	int32_t left = x0 < x1 ? x0 : x1, right = x0 > x1 ? x0 : x1, top = y0 < y1 ? y0 : y1, bottom = y0 > y1 ? y0 : y1;
	left = left < x2 ? left : x2;
	right = right > x2 ? right : x2;
	top = top < y2 ? top : y2;
	bottom = bottom > y2 ? bottom : y2;
	fill_shape (canvas, left - 1, top - 1, right + 2, bottom + 2, inside_triangle, &t, color);
}

typedef struct {
	int32_t cx, cy, r;
	int right, bottom;
} Corner;

static int inside_corner (const void *shape, int32_t x, int32_t y)
{
	const Corner *c = shape;
	int32_t dx = x - c->cx, dy = y - c->cy;
	if ((c->right ? dx < 0 : dx > 0) || (c->bottom ? dy < 0 : dy > 0))
		return 1;
	return (int64_t) dx * dx + (int64_t) dy * dy <= (int64_t) c->r * c->r;
}

static void fill_rounded (const Canvas *canvas, int32_t x0, int32_t y0, int32_t x1, int32_t y1, int32_t r,
	uint32_t color)
{
	fill_rect (canvas, x0 + r, y0, x1 - r, y1, color);
	fill_rect (canvas, x0, y0 + r, x0 + r, y1 - r, color);
	fill_rect (canvas, x1 - r, y0 + r, x1, y1 - r, color);
	for (int corner = 0; corner < 4; corner++) {
		int right = corner & 1, bottom = corner >> 1;
		int32_t cx = right ? x1 - r : x0 + r, cy = bottom ? y1 - r : y0 + r;
		Corner c = { cx * 8, cy * 8, r * 8, right, bottom };
		int32_t bx = right ? cx : x0, by = bottom ? cy : y0;
		fill_shape (canvas, bx, by, bx + r, by + r, inside_corner, &c, color);
	}
}

static void draw_sad_cat (const Canvas *canvas, int32_t cx, int32_t cy, int32_t r)
{
	for (int side = -1; side <= 1; side += 2)
		fill_triangle (canvas, cx + side * r * 19 / 20, cy - r / 5, cx + side * r * 3 / 4, cy - r * 23 / 20,
			cx + side * r / 6, cy - r * 3 / 4, CAT);
	fill_ellipse (canvas, cx, cy, r, r * 17 / 20, CAT);
	int32_t whisker = r / 32 > 1 ? r / 32 : 1, eye = r * 2 / 5, inner = r * 11 / 20, outer = r * 23 / 20;
	int32_t whisker_y[2] = { cy + r / 4, cy + r / 4 + r * 5 / 32 };
	for (int side = -1; side <= 1; side += 2) {
		fill_ellipse (canvas, cx + side * eye, cy - r / 10, r / 12, r / 9, INK);
		for (int i = 0; i < 2; i++)
			fill_rect (canvas, side < 0 ? cx - outer : cx + inner, whisker_y[i], side < 0 ? cx - inner : cx + outer,
				whisker_y[i] + whisker, INK);
	}
	fill_triangle (canvas, cx - r / 12, cy + r / 6, cx + r / 12, cy + r / 6, cx, cy + r / 4, NOSE);
	draw_frown (canvas, cx, cy + r * 3 / 5, r / 5, r / 20, r / 12, INK);
}

typedef struct {
	const uint8_t *glyphs;
	uint32_t width, height, row_bytes, scale;
} Style;

static uint32_t glyph_width (const Style *style)
{
	return style->width * style->scale;
}

static uint32_t line_height (const Style *style)
{
	return style->height * style->scale;
}

static void draw_glyph (const Canvas *canvas, const Style *style, int32_t x, int32_t y, char c, uint32_t color)
{
	if (c < 0x20 || c > 0x7e)
		c = '?';
	const uint8_t *glyph = style->glyphs + (c - 0x20) * style->height * style->row_bytes;
	for (uint32_t row = 0; row < style->height; row++) {
		uint32_t bits = glyph[row * style->row_bytes];
		if (style->row_bytes == 2)
			bits = (bits << 8) | glyph[row * 2 + 1];
		for (uint32_t column = 0; column < style->width; column++)
			if (bits & (1u << (style->width - 1 - column)))
				fill_rect (canvas, x + column * style->scale, y + row * style->scale,
					x + (column + 1) * style->scale, y + (row + 1) * style->scale, color);
	}
}

static uint32_t string_length (const char *text)
{
	uint32_t n = 0;
	while (text[n])
		n++;
	return n;
}

/* Draws text wrapped at spaces within max_x, returns the y below it; draw 0 only measures */
static int32_t draw_text (const Canvas *canvas, const Style *style, int32_t x, int32_t y, int32_t max_x,
	const char *text, uint32_t color, int draw)
{
	uint32_t columns = divide (max_x - x, glyph_width (style));
	uint32_t total = string_length (text), start = 0;
	while (start < total) {
		uint32_t end = start + columns;
		if (end >= total) {
			end = total;
		} else {
			uint32_t space = end;
			while (space > start && text[space] != ' ')
				space--;
			if (space > start)
				end = space;
		}
		for (uint32_t i = start; draw && i < end; i++)
			draw_glyph (canvas, style, x + (i - start) * glyph_width (style), y, text[i], color);
		y += line_height (style);
		start = end;
		while (start < total && text[start] == ' ')
			start++;
	}
	return y;
}

static void hex (char *out, uint32_t value)
{
	for (int i = 0; i < 8; i++)
		out[i] = "0123456789abcdef"[(value >> (28 - 4 * i)) & 0xf];
	out[8] = 0;
}

typedef struct {
	const Canvas *canvas;
	Style title, body;
	int32_t x, right, bottom, padding, gap;
	int32_t y;
} Layout;

/* A panel with a heading; the content draws itself twice, measuring first */
typedef int32_t (*Content) (Layout *layout, int32_t y, int draw, const void *data);

static void panel (Layout *layout, const char *heading, Content content, const void *data)
{
	const Canvas *canvas = layout->canvas;
	int32_t top = layout->y, inner = layout->x + layout->padding;
	int32_t first = top + layout->padding + line_height (&layout->body) + layout->gap / 2;
	int32_t end = content (layout, first, 0, data) + layout->padding;
	if (end > layout->bottom)
		return;
	fill_rounded (canvas, layout->x, top, layout->right, end, layout->padding, PANEL);
	draw_text (canvas, &layout->body, inner, top + layout->padding, layout->right, heading, HEADING, 1);
	content (layout, first, 1, data);
	layout->y = end + layout->gap;
}

/* "at   0x0C000758 ..." and "from 0x0C000758 ..." name the same place when LR equals SRR0 */
static int same_place (const char *srr0, const char *lr)
{
	const char *a = srr0 + 5, *b = lr + 5;
	if (!*srr0 || !*lr)
		return 0;
	while (*a && *a == *b) {
		a++;
		b++;
	}
	return *a == *b;
}

static int32_t what_happened (Layout *layout, int32_t y, int draw, const void *data)
{
	const CrashReport *report = data;
	const Canvas *canvas = layout->canvas;
	int32_t x = layout->x + layout->padding, right = layout->right - layout->padding;
	if (!report->raw_count) {
		y = draw_text (canvas, &layout->body, x, y, right, report->cause, TEXT, draw);
		y = draw_text (canvas, &layout->body, x, y, right, report->process, MUTED, draw);
		y = draw_text (canvas, &layout->body, x, y, right, report->srr0, VALUE, draw);
		if (!same_place (report->srr0, report->lr))
			y = draw_text (canvas, &layout->body, x, y, right, report->lr, VALUE, draw);
		return y;
	}
	for (int i = 0; i < report->raw_count; i++)
		y = draw_text (canvas, &layout->body, x, y, right, report->raw[i], TEXT, draw);
	return y;
}

/* "r31 0c000758" and a space */
#define REGISTER_COLUMN 13

static int32_t registers (Layout *layout, int32_t y, int draw, const void *data)
{
	const CrashReport *report = data;
	const Canvas *canvas = layout->canvas;
	uint32_t column_width = glyph_width (&layout->body) * REGISTER_COLUMN;
	uint32_t columns = divide (layout->right - layout->x - 2 * layout->padding, column_width);
	if (columns > 4)
		columns = 4;
	uint32_t rows = columns == 4 ? 8 : columns == 3 ? 11 : 16;
	for (uint32_t row = 0; row < rows; row++) {
		for (uint32_t column = 0; column < columns; column++) {
			uint32_t n = column * rows + row;
			if (n >= 32)
				continue;
			char name[4] = { 'r', n < 10 ? '0' + n : '0' + n / 10, n < 10 ? 0 : '0' + n % 10, 0 };
			char value[9];
			hex (value, report->registers[n]);
			int32_t x = layout->x + layout->padding + column * column_width;
			draw_text (canvas, &layout->body, x, y, layout->right, name, MUTED, draw);
			draw_text (canvas, &layout->body, x + glyph_width (&layout->body) * 4, y, layout->right, value, TEXT,
				draw);
		}
		y += line_height (&layout->body);
	}
	return y;
}

static int32_t stack_trace (Layout *layout, int32_t y, int draw, const void *data)
{
	const CrashReport *report = data;
	for (int i = 0; i < report->stack_count; i++)
		y = draw_text (layout->canvas, &layout->body, layout->x + layout->padding, y,
			layout->right - layout->padding, report->stack[i], i ? TEXT : VALUE, draw);
	return y;
}

void draw_crash_screen (const Canvas *canvas, const Fonts *fonts, const CrashReport *report)
{
	fill_gradient (canvas, BACKGROUND_TOP, BACKGROUND_BOTTOM);

	int32_t cat_x = S (330), cat_y = S (320), cat_r = S (160);
	draw_sad_cat (canvas, cat_x, cat_y, cat_r);

	Style large = { fonts->large, 16, 32, 2, 1 }, small = { fonts->small, 8, 16, 1, 1 };
	Layout layout = { canvas, large, small, S (640), canvas->width - S (80), canvas->height - S (60), S (28),
		S (24), S (110) };
	if (canvas->height >= 1000) {
		layout.title.scale = 2;
		layout.body = large;
	}

	if (report->has_registers) {
		Layout left = { canvas, large, small, S (90), S (580), canvas->height - S (60), S (20), S (16),
			cat_y + cat_r + S (70) };
		panel (&left, "Registers", registers, report);
	}

	layout.y = draw_text (canvas, &layout.title, layout.x, layout.y, layout.right, "Oh no, the PowerPC crashed!",
		TITLE, 1);
	layout.y += layout.gap * 2;

	panel (&layout, "What happened", what_happened, report);
	if (report->stack_count)
		panel (&layout, "Stack trace", stack_trace, report);
}

/* Parsing the kernel's report */

static int starts_with (const char *text, uint32_t length, const char *prefix)
{
	uint32_t i = 0;
	for (; prefix[i]; i++)
		if (i >= length || text[i] != prefix[i])
			return 0;
	return 1;
}

static int32_t find_last (const char *text, uint32_t length, const char *needle, uint32_t before)
{
	uint32_t n = 0;
	while (needle[n])
		n++;
	for (int32_t i = (int32_t) before - (int32_t) n; i >= 0; i--)
		if (starts_with (text + i, length - i, needle))
			return i;
	(void) length;
	return -1;
}

static int is_digit (char c)
{
	return c >= '0' && c <= '9';
}

/* Skips the "00;00;55;914: " uptime that starts most syslog lines */
static void strip_uptime (const char **line, uint32_t *length)
{
	const char *l = *line;
	if (*length >= 13 && is_digit (l[0]) && is_digit (l[1]) && is_digit (l[3]) && is_digit (l[6]) && is_digit (l[9])
	    && l[12] == ':') {
		uint32_t skip = *length > 13 && l[13] == ' ' ? 14 : 13;
		*line += skip;
		*length -= skip;
	}
}

static void copy (char *out, uint32_t capacity, const char *text, uint32_t length)
{
	uint32_t i = 0;
	for (; i < length && i + 1 < capacity; i++)
		out[i] = text[i] >= 0x20 && text[i] <= 0x7e ? text[i] : '?';
	out[i] = 0;
}

static void append (char *out, uint32_t capacity, const char *prefix, const char *text, uint32_t length)
{
	uint32_t n = 0;
	while (prefix[n] && n + 1 < capacity) {
		out[n] = prefix[n];
		n++;
	}
	copy (out + n, capacity - n, text, length);
}

static uint32_t hex_digit (char c)
{
	if (is_digit (c))
		return c - '0';
	if (c >= 'a' && c <= 'f')
		return c - 'a' + 10;
	if (c >= 'A' && c <= 'F')
		return c - 'A' + 10;
	return 16;
}

static uint32_t parse_hex (const char *text, uint32_t length, uint32_t *i)
{
	uint32_t value = 0;
	for (; *i < length; (*i)++) {
		uint32_t digit = hex_digit (text[*i]);
		if (digit == 16)
			break;
		value = value << 4 | digit;
	}
	return value;
}

static void parse_registers (const char *line, uint32_t length, CrashReport *report)
{
	for (uint32_t i = 0; i + 1 < length; i++) {
		if (line[i] != 'r' || !is_digit (line[i + 1]) || (i && line[i - 1] != ' '))
			continue;
		uint32_t n = 0;
		for (i++; i < length && is_digit (line[i]); i++)
			n = n * 10 + line[i] - '0';
		while (i < length && (line[i] == ' ' || line[i] == '='))
			i++;
		if (i + 2 < length && line[i] == '0' && line[i + 1] == 'x' && n < 32) {
			i += 2;
			report->registers[n] = parse_hex (line, length, &i);
			report->has_registers = 1;
		}
	}
}

/* "0x1052ea88:   0x1052ead8    0x0c000758 safe|main+0x66c": the third field on */
static void parse_stack_line (const char *line, uint32_t length, CrashReport *report)
{
	uint32_t i = 0;
	for (int field = 0; field < 2; field++) {
		while (i < length && line[i] != ' ')
			i++;
		while (i < length && line[i] == ' ')
			i++;
	}
	if (i < length && report->stack_count < STACK_LINES)
		copy (report->stack[report->stack_count++], LINE_LENGTH, line + i, length - i);
}

typedef struct {
	const char *text;
	uint32_t length, position;
} Lines;

static int next_line (Lines *lines, const char **line, uint32_t *length)
{
	while (lines->position < lines->length
	       && (lines->text[lines->position] == '\n' || lines->text[lines->position] == '\r'))
		lines->position++;
	if (lines->position >= lines->length)
		return 0;
	uint32_t start = lines->position;
	while (lines->position < lines->length && lines->text[lines->position] != '\n'
	       && lines->text[lines->position] != '\r')
		lines->position++;
	*line = lines->text + start;
	*length = lines->position - start;
	strip_uptime (line, length);
	return 1;
}

/* The last non-empty line that ends before position */
static int line_before (const char *text, uint32_t position, const char **line, uint32_t *length)
{
	int32_t end = (int32_t) position;
	while (end > 0) {
		while (end > 0 && (text[end - 1] == '\n' || text[end - 1] == '\r'))
			end--;
		int32_t start = end;
		while (start > 0 && text[start - 1] != '\n' && text[start - 1] != '\r')
			start--;
		const char *l = text + start;
		uint32_t n = end - start;
		strip_uptime (&l, &n);
		while (n && l[n - 1] == ' ')
			n--;
		if (n) {
			*line = l;
			*length = n;
			return 1;
		}
		end = start;
	}
	return 0;
}

static void parse_context (const char *text, uint32_t length, uint32_t context, uint32_t end, CrashReport *report)
{
	const char *line;
	uint32_t n;
	if (line_before (text, context, &line, &n))
		copy (report->cause, sizeof report->cause, line, n);

	Lines lines = { text, end, context };
	int in_stack = 0;
	while (next_line (&lines, &line, &n)) {
		if (starts_with (line, n, "--Proc")) {
			uint32_t i = 6, process_start = i;
			while (i < n && is_digit (line[i]))
				i++;
			char process[LINE_LENGTH];
			append (process, sizeof process, "Process ", line + process_start, i - process_start);
			uint32_t core = i + 5;
			if (starts_with (line + i, n - i, "-Core") && core < n) {
				uint32_t p = 0;
				while (process[p])
					p++;
				append (process + p, sizeof process - p, ", core ", line + core, 1);
			}
			copy (report->process, sizeof report->process, process, string_length (process));
		} else if (starts_with (line, n, "SRR0")) {
			uint32_t i = 4;
			while (i < n && (line[i] == ' ' || line[i] == '='))
				i++;
			append (report->srr0, sizeof report->srr0, "at   ", line + i, n - i);
		} else if (starts_with (line, n, "LR ")) {
			uint32_t i = 2;
			while (i < n && (line[i] == ' ' || line[i] == '='))
				i++;
			append (report->lr, sizeof report->lr, "from ", line + i, n - i);
		} else if (line[0] == 'r' && n > 1 && is_digit (line[1])) {
			parse_registers (line, n, report);
		} else if (starts_with (line, n, "Address:")) {
			in_stack = 1;
		} else if (in_stack && starts_with (line, n, "0x")) {
			parse_stack_line (line, n, report);
		} else if (in_stack) {
			break;
		}
	}
	(void) length;
}

static void parse_raw (const char *text, uint32_t end, CrashReport *report)
{
	uint32_t position = end;
	const char *line;
	uint32_t n;
	int count = 0;
	char lines[RAW_LINES][LINE_LENGTH];
	while (count < RAW_LINES && line_before (text, position, &line, &n)) {
		position = line - text;
		if (starts_with (line, n, "KiCbl") || starts_with (line, n, "Pending") || starts_with (line, n, "INFO"))
			continue;
		copy (lines[count++], LINE_LENGTH, line, n);
	}
	for (int i = 0; i < count; i++)
		copy (report->raw[i], LINE_LENGTH, lines[count - 1 - i], string_length (lines[count - 1 - i]));
	report->raw_count = count;
}

void parse_report (const char *text, uint32_t length, CrashReport *report)
{
	uint8_t *bytes = (uint8_t *) report;
	for (uint32_t i = 0; i < sizeof *report; i++)
		bytes[i] = 0;

	int32_t end = find_last (text, length, "COS encountered unrecoverable", length);
	if (end < 0)
		end = length;
	int32_t context = find_last (text, length, "--Proc", end);
	if (context >= 0 && end - context < 8192)
		parse_context (text, length, context, end, report);
	else
		parse_raw (text, end, report);
}
