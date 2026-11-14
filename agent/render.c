/* The crash screen: a sad cat, what happened, the stack trace and the registers. Integer only and
 * without library calls, since the IOS-MCP build links nothing: divisions are by constants, or go
 * through divide(). At -Os, GCC still calls __aeabi_idiv for some constant divisors (/7, /40 in a
 * loop), so the IOS-MCP link fails when one appears. Shapes are smoothed by testing 4x4 points per
 * pixel, in 1/8 pixel units. */
#include "render.h"
#include "demangle.h"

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

static int same_text (const char *a, const char *b)
{
	while (*a && *a == *b) {
		a++;
		b++;
	}
	return *a == *b;
}

static void copy_bytes (void *to, const void *from, uint32_t length)
{
	for (uint32_t i = 0; i < length; i++)
		((uint8_t *) to)[i] = ((const uint8_t *) from)[i];
}

/* A line of text being put together */
#define LINE_CAPACITY 256

typedef struct {
	char data[LINE_CAPACITY];
	uint32_t length;
} Line;

static void line_clear (Line *line)
{
	line->length = 0;
	line->data[0] = 0;
}

static void line_add_char (Line *line, char c)
{
	if (line->length + 1 < LINE_CAPACITY) {
		line->data[line->length++] = c;
		line->data[line->length] = 0;
	}
}

static void line_add (Line *line, const char *text)
{
	for (; *text; text++)
		line_add_char (line, *text);
}

/* Adds text, or its start and "..." when it is longer than max_chars */
static void line_add_fitted (Line *line, const char *text, uint32_t max_chars)
{
	uint32_t length = string_length (text);
	uint32_t kept = length <= max_chars ? length : max_chars > 3 ? max_chars - 3 : 0;
	for (uint32_t i = 0; i < kept; i++)
		line_add_char (line, text[i]);
	if (length > max_chars)
		for (uint32_t i = 0; i < max_chars && i < 3; i++)
			line_add_char (line, '.');
}

/* Lowercase, with at least min_digits digits */
static void line_add_hex (Line *line, uint32_t value, uint32_t min_digits)
{
	int started = 0;
	for (int digit = 7; digit >= 0; digit--) {
		uint32_t nibble = (value >> (4 * digit)) & 0xf;
		if (nibble || (uint32_t) digit < min_digits)
			started = 1;
		if (started)
			line_add_char (line, "0123456789abcdef"[nibble]);
	}
}

static void line_add_address (Line *line, uint32_t value)
{
	line_add (line, "0x");
	line_add_hex (line, value, 8);
}

static void line_add_decimal (Line *line, uint32_t value)
{
	char digits[10];
	int count = 0;
	do {
		uint32_t next = divide (value, 10);
		digits[count++] = '0' + (value - next * 10);
		value = next;
	} while (value);
	while (count)
		line_add_char (line, digits[--count]);
}

static void draw_string (const Canvas *canvas, const Style *style, int32_t x, int32_t y, const char *text,
	uint32_t color)
{
	for (uint32_t i = 0; text[i]; i++)
		draw_glyph (canvas, style, x + i * glyph_width (style), y, text[i], color);
}

static uint32_t columns_between (const Style *style, int32_t x, int32_t right)
{
	return right > x ? divide (right - x, glyph_width (style)) : 0;
}

/* One line, shortened with "..." when it does not fit */
static void draw_text (const Canvas *canvas, const Style *style, int32_t x, int32_t y, int32_t right,
	const char *text, uint32_t color)
{
	Line fitted;
	line_clear (&fitted);
	line_add_fitted (&fitted, text, columns_between (style, x, right));
	draw_string (canvas, style, x, y, fitted.data, color);
}

typedef struct {
	const Canvas *canvas;
	Style title, body;
	int32_t margin, padding, gap;
} Layout;

typedef struct {
	int32_t x0, y0, x1, y1;
} Box;

/* Draws the panel and its heading, returns the y of the first line below the heading */
static int32_t draw_panel (const Layout *layout, Box box, const char *heading)
{
	const Canvas *canvas = layout->canvas;
	fill_rounded (canvas, box.x0, box.y0, box.x1, box.y1, layout->padding, PANEL);
	draw_text (canvas, &layout->body, box.x0 + layout->padding, box.y0 + layout->padding,
		box.x1 - layout->padding, heading, HEADING);
	return box.y0 + layout->padding + line_height (&layout->body) + layout->gap / 2;
}

static uint32_t rows_below (const Layout *layout, Box box, int32_t first)
{
	int32_t room = box.y1 - layout->padding - first;
	return room > 0 ? divide (room, line_height (&layout->body)) : 0;
}

/* "<function> +0x84" within columns, the function shortened first */
static void frame_label (Line *label, const Frame *frame, uint32_t columns)
{
	Line offset;
	line_clear (&offset);
	if (frame->has_offset) {
		line_add (&offset, " +0x");
		line_add_hex (&offset, frame->offset, 1);
	}
	line_add_fitted (label, frame->function, columns > offset.length ? columns - offset.length : 0);
	line_add (label, offset.data);
}

/* Width of "r0  0c000284   r16 00000000" */
#define REGISTER_CHARS 27
#define REGISTER_ROWS 16
#define REGISTER_SECOND_COLUMN 15
/* Room left of a stack frame for the marker of the first program frame */
#define FRAME_GUTTER 2

static void draw_registers (const Layout *layout, Box box, const CrashReport *report)
{
	const Canvas *canvas = layout->canvas;
	const Style *body = &layout->body;
	int32_t y = draw_panel (layout, box, "Registers");
	for (uint32_t row = 0; row < REGISTER_ROWS; row++)
		for (uint32_t column = 0; column < 2; column++) {
			uint32_t n = column * REGISTER_ROWS + row;
			Line name, value;
			line_clear (&name);
			line_clear (&value);
			line_add (&name, "r");
			line_add_decimal (&name, n);
			line_add_hex (&value, report->registers[n], 8);
			int32_t x = box.x0 + layout->padding + column * REGISTER_SECOND_COLUMN * glyph_width (body);
			draw_string (canvas, body, x, y + row * line_height (body), name.data, MUTED);
			draw_string (canvas, body, x + 4 * glyph_width (body), y + row * line_height (body), value.data, TEXT);
		}
}

/* The module column starts after the longest function, so that the eye does not travel across the panel */
typedef struct {
	uint32_t label, module;
} FrameColumns;

static FrameColumns measure_frames (const CrashReport *report, uint32_t shown, uint32_t columns)
{
	FrameColumns widths = { 0, 0 };
	uint32_t module_limit = (columns * 3) >> 3;
	for (uint32_t i = 0; i < shown; i++) {
		Line label;
		line_clear (&label);
		frame_label (&label, &report->frames[i], LINE_CAPACITY);
		uint32_t module = string_length (report->frames[i].module);
		if (label.length > widths.label)
			widths.label = label.length;
		if (module > widths.module)
			widths.module = module < module_limit ? module : module_limit;
	}
	uint32_t reserved = FRAME_GUTTER + widths.module + 2;
	uint32_t room = columns > reserved ? columns - reserved : 0;
	if (widths.label > room)
		widths.label = room;
	return widths;
}

static void draw_frame_row (const Layout *layout, int32_t x, int32_t y, const Frame *frame, int highlighted,
	FrameColumns widths)
{
	const Canvas *canvas = layout->canvas;
	const Style *body = &layout->body;
	Line label, module;
	line_clear (&label);
	line_clear (&module);
	frame_label (&label, frame, widths.label);
	line_add_fitted (&module, frame->module, widths.module);
	if (highlighted)
		draw_string (canvas, body, x, y, ">", VALUE);
	draw_string (canvas, body, x + FRAME_GUTTER * glyph_width (body), y, label.data,
		highlighted ? VALUE : frame->system ? MUTED : TEXT);
	draw_string (canvas, body, x + (FRAME_GUTTER + widths.label + 2) * glyph_width (body), y, module.data, MUTED);
}

static void draw_more (const Layout *layout, int32_t x, int32_t y, uint32_t count, const char *noun)
{
	Line line;
	line_clear (&line);
	line_add (&line, "+ ");
	line_add_decimal (&line, count);
	line_add (&line, noun);
	draw_string (layout->canvas, &layout->body, x, y, line.data, MUTED);
}

static int first_program_frame (const CrashReport *report)
{
	for (int i = 0; i < report->frame_count; i++)
		if (!report->frames[i].system)
			return i;
	return -1;
}

static void draw_stack (const Layout *layout, Box box, const CrashReport *report)
{
	const Style *body = &layout->body;
	int32_t x = box.x0 + layout->padding, right = box.x1 - layout->padding;
	int32_t y = draw_panel (layout, box, "Stack trace");
	if (!report->frame_total) {
		draw_text (layout->canvas, body, x, y, right, "No stack trace", MUTED);
		return;
	}
	uint32_t rows = rows_below (layout, box, y), stored = report->frame_count;
	uint32_t shown = stored < rows ? stored : rows;
	if (shown < report->frame_total && shown >= rows && rows)
		shown = rows - 1;
	int highlighted = first_program_frame (report);
	FrameColumns widths = measure_frames (report, shown, columns_between (body, x, right));
	for (uint32_t i = 0; i < shown; i++)
		draw_frame_row (layout, x, y + i * line_height (body), &report->frames[i], (int) i == highlighted, widths);
	if (shown < report->frame_total && rows)
		draw_more (layout, x + FRAME_GUTTER * glyph_width (body), y + shown * line_height (body),
			report->frame_total - shown, " more");
}

static void draw_raw (const Layout *layout, Box box, const CrashReport *report)
{
	const Style *body = &layout->body;
	int32_t x = box.x0 + layout->padding, right = box.x1 - layout->padding;
	int32_t y = draw_panel (layout, box, "Log");
	uint32_t rows = rows_below (layout, box, y), hidden = 0;
	if (report->raw_count > (int) rows && rows) {
		hidden = report->raw_count - (rows - 1);
		draw_more (layout, x, y, hidden, " earlier");
		y += line_height (body);
	}
	for (int i = hidden; i < report->raw_count; i++, y += line_height (body))
		draw_text (layout->canvas, body, x, y, right, report->raw[i], TEXT);
}

static const char *title_text (ReportKind kind)
{
	switch (kind) {
	case REPORT_MEMORY:
		return "Invalid memory access";
	case REPORT_ILLEGAL:
		return "Illegal instruction";
	case REPORT_ABORT:
		return "Abort";
	case REPORT_CRASHED:
		return "Exception";
	default:
		return "Fatal error";
	}
}

/* Four bytes of letters, digits or punctuation: a string used as a pointer */
static int looks_like_text (uint32_t value)
{
	for (int shift = 0; shift < 32; shift += 8) {
		uint32_t c = (value >> shift) & 0xff;
		if (c < 0x21 || c > 0x7e)
			return 0;
	}
	return 1;
}

#define NULL_POINTER_RANGE 0x10000

static void describe_memory_access (Line *line, uint32_t address)
{
	line_add (line, "Address ");
	line_add_address (line, address);
	if (address < NULL_POINTER_RANGE) {
		line_add (line, " (null");
		if (address) {
			line_add (line, " + 0x");
			line_add_hex (line, address, 1);
		}
		line_add (line, ")");
	} else if (looks_like_text (address)) {
		line_add (line, " (\"");
		for (int shift = 24; shift >= 0; shift -= 8)
			line_add_char (line, (address >> shift) & 0xff);
		line_add (line, "\")");
	}
}

static void describe_detail (Line *line, const CrashReport *report)
{
	line_clear (line);
	switch (report->kind) {
	case REPORT_MEMORY:
		describe_memory_access (line, report->address);
		break;
	case REPORT_ILLEGAL:
		line_add (line, "Address ");
		line_add_address (line, report->address);
		break;
	default:
		line_add (line, report->message);
	}
}

static void line_add_fact (Line *line, const char *text)
{
	if (line->length)
		line_add (line, ", ");
	line_add (line, text);
}

/* Program, core and pid, uptime */
static void describe_facts (Line *line, const CrashReport *report)
{
	line_clear (line);
	if (report->program[0])
		line_add_fact (line, report->program);
	if (report->kind != REPORT_STOPPED) {
		line_add_fact (line, "core ");
		line_add_decimal (line, report->core);
		line_add (line, ", pid ");
		line_add_decimal (line, report->process);
	}
	if (report->uptime[0]) {
		line_add_fact (line, "uptime ");
		line_add (line, report->uptime);
	}
}

#define CAT_WIDTH_PERCENT 230

/* Cat on the left, the title and what is known about the crash to its right. Returns the y below. */
static int32_t draw_header (const Layout *layout, const CrashReport *report)
{
	const Canvas *canvas = layout->canvas;
	const Style *title = &layout->title, *body = &layout->body;
	Line detail, facts;
	describe_detail (&detail, report);
	describe_facts (&facts, report);
	int has_place = report->has_crash && report->kind != REPORT_STOPPED;
	int program_frame = report->kind == REPORT_ABORT ? first_program_frame (report) : -1;
	const Frame *place = program_frame >= 0 ? &report->frames[program_frame] : &report->crash;
	uint32_t body_lines = (detail.length ? 1 : 0) + (has_place ? 1 : 0) + (facts.length ? 1 : 0);

	int32_t cat_r = S (100), cat_h = cat_r * 2, top = S (40), line_gap = S (6), title_gap = S (10);
	int32_t text_h = line_height (title) + (body_lines ? title_gap + body_lines * line_height (body) + (body_lines - 1) * line_gap : 0);
	int32_t height = text_h > cat_h ? text_h : cat_h;

	draw_sad_cat (canvas, layout->margin + cat_r * CAT_WIDTH_PERCENT / 200, top + (height - cat_h) / 2 + cat_r * 23 / 20, cat_r);

	int32_t x = layout->margin + cat_r * CAT_WIDTH_PERCENT / 100 + S (36), right = canvas->width - layout->margin;
	int32_t y = top + (height - text_h) / 2;
	draw_text (canvas, title, x, y, right, title_text (report->kind), TITLE);
	y += line_height (title) + title_gap;
	if (detail.length) {
		draw_text (canvas, body, x, y, right, detail.data, VALUE);
		y += line_height (body) + line_gap;
	}
	if (has_place) {
		Line module, label;
		line_clear (&module);
		line_clear (&label);
		uint32_t columns = columns_between (body, x, right);
		line_add_fitted (&module, place->module, columns >> 2);
		line_add (&label, "in ");
		uint32_t reserved = 3 + module.length + 2;
		frame_label (&label, place, columns > reserved ? columns - reserved : 0);
		draw_string (canvas, body, x, y, label.data, TEXT);
		draw_string (canvas, body, x + (label.length + 2) * glyph_width (body), y, module.data, MUTED);
		y += line_height (body) + line_gap;
	}
	if (facts.length)
		draw_text (canvas, body, x, y, right, facts.data, MUTED);
	return top + height;
}

static void describe_footer (Line *line, const CrashReport *report)
{
	line_clear (line);
	if (report->crash_count[0]) {
		line_add (line, "Crash #");
		line_add (line, report->crash_count);
	}
}

void draw_crash_screen (const Canvas *canvas, const Fonts *fonts, const CrashReport *report)
{
	Style large = { fonts->large, 16, 32, 2, 1 }, small = { fonts->small, 8, 16, 1, 1 };
	Layout layout = { canvas, large, small, S (60), S (24), S (24) };
	if (canvas->height >= 1000) {
		layout.title.scale = 2;
		layout.body = large;
	}
	const Style *body = &layout.body;
	fill_gradient (canvas, BACKGROUND_TOP, BACKGROUND_BOTTOM);

	int32_t left = layout.margin, right = canvas->width - layout.margin;
	int32_t panels_top = draw_header (&layout, report) + S (28);

	Line footer;
	describe_footer (&footer, report);
	int32_t footer_top = canvas->height - S (36) - line_height (body);
	draw_text (canvas, body, left, footer_top, right, footer.data, MUTED);

	int32_t panels_bottom = footer_top - S (22);
	if (report->kind == REPORT_STOPPED) {
		Box box = { left, panels_top, right, panels_bottom };
		draw_raw (&layout, box, report);
		return;
	}
	int32_t registers_width = REGISTER_CHARS * glyph_width (body) + 2 * layout.padding;
	Box stack = { left, panels_top, right, panels_bottom };
	if (report->has_registers) {
		Box registers = { right - registers_width, panels_top, right, panels_bottom };
		stack.x1 = registers.x0 - layout.gap;
		draw_registers (&layout, registers, report);
	}
	draw_stack (&layout, stack, report);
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
	int32_t n = string_length (needle);
	for (int32_t i = (int32_t) before - n; i >= 0; i--)
		if (starts_with (text + i, length - i, needle))
			return i;
	return -1;
}

/* The index just after the first occurrence of needle, or -1 */
static int32_t find_after (const char *text, uint32_t length, const char *needle)
{
	uint32_t n = string_length (needle);
	for (uint32_t i = 0; i + n <= length; i++)
		if (starts_with (text + i, length - i, needle))
			return i + n;
	return -1;
}

static int is_digit (char c)
{
	return c >= '0' && c <= '9';
}

static int has_uptime (const char *l, uint32_t length)
{
	return length >= 13 && is_digit (l[0]) && is_digit (l[1]) && is_digit (l[3]) && is_digit (l[6]) && is_digit (l[9])
		&& l[12] == ':';
}

/* Skips the "00;00;55;914: " uptime that starts most syslog lines */
static void strip_uptime (const char **line, uint32_t *length)
{
	if (has_uptime (*line, *length)) {
		uint32_t skip = *length > 13 && (*line)[13] == ' ' ? 14 : 13;
		*line += skip;
		*length -= skip;
	}
}

/* Printable characters only, without ANSI escape sequences; text that does not fit ends in "..." */
static void copy (char *out, uint32_t capacity, const char *text, uint32_t length)
{
	uint32_t i = 0, j = 0;
	for (; j < length && i + 1 < capacity; j++) {
		if (text[j] == 0x1b && j + 1 < length && text[j + 1] == '[') {
			for (j += 2; j < length && (text[j] < 0x40 || text[j] > 0x7e); j++)
				;
			continue;
		}
		out[i++] = text[j] >= 0x20 && text[j] <= 0x7e ? text[j] : '?';
	}
	out[i] = 0;
	if (j < length && capacity > 4)
		for (uint32_t dot = 1; dot <= 3; dot++)
			out[i - dot] = '.';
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

static uint32_t parse_decimal (const char *text, uint32_t length, uint32_t *i)
{
	uint32_t value = 0;
	for (; *i < length && is_digit (text[*i]); (*i)++)
		value = value * 10 + text[*i] - '0';
	return value;
}

static int ends_with (const char *text, const char *suffix)
{
	uint32_t n = string_length (text), s = string_length (suffix);
	return n >= s && same_text (text + n - s, suffix);
}

/* "safe|main+0x198", "coreinit.rpl|$TEXT+0x170" or "<unknown>+0x0" */
static void parse_frame (const char *location, uint32_t length, uint32_t address, Frame *frame)
{
	int32_t bar = -1, plus = -1;
	for (uint32_t i = 0; i < length; i++) {
		if (location[i] == '|' && bar < 0)
			bar = i;
		if (location[i] == '+' && starts_with (location + i + 1, length - i - 1, "0x"))
			plus = i;
	}
	uint32_t module_end = bar >= 0 ? (uint32_t) bar : plus >= 0 ? (uint32_t) plus : length;
	uint32_t function_end = plus >= 0 ? (uint32_t) plus : length;
	frame->address = address;
	frame->has_offset = 0;
	frame->offset = 0;
	copy (frame->module, sizeof frame->module, location, module_end);

	char name[NAME_LENGTH];
	name[0] = 0;
	if (bar >= 0)
		copy (name, sizeof name, location + bar + 1, function_end - bar - 1);
	if (name[0]) {
		demangle (name, frame->function, sizeof frame->function);
		if (plus >= 0) {
			uint32_t i = plus + 3;
			frame->offset = parse_hex (location, length, &i);
			frame->has_offset = 1;
		}
	} else {
		Line unnamed;
		line_clear (&unnamed);
		line_add_address (&unnamed, address);
		copy (frame->function, sizeof frame->function, unnamed.data, unnamed.length);
	}
	frame->system = !frame->module[0] || same_text (frame->module, "<unknown>") || ends_with (frame->module, ".rpl");
}

static void add_frame (CrashReport *report, const Frame *frame)
{
	if (report->frame_count < FRAME_COUNT)
		copy_bytes (&report->frames[report->frame_count++], frame, sizeof *frame);
	report->frame_total++;
}

/* "0x1052ccb0:   0x1052ccd8    0x0c000284 safe|main+0x198": the third field on */
static void parse_stack_line (const char *line, uint32_t length, CrashReport *report, int first)
{
	uint32_t i = 0;
	for (int field = 0; field < 2; field++) {
		while (i < length && line[i] != ' ')
			i++;
		while (i < length && line[i] == ' ')
			i++;
	}
	if (!starts_with (line + i, length - i, "0x"))
		return;
	i += 2;
	uint32_t address = parse_hex (line, length, &i);
	while (i < length && line[i] == ' ')
		i++;
	if (!address)
		return;
	Frame frame;
	parse_frame (line + i, length - i, address, &frame);
	if (first && report->has_crash && same_text (frame.module, report->crash.module)
	    && same_text (frame.function, report->crash.function))
		return;
	add_frame (report, &frame);
}

static void parse_registers (const char *line, uint32_t length, CrashReport *report)
{
	for (uint32_t i = 0; i + 1 < length; i++) {
		if (line[i] != 'r' || !is_digit (line[i + 1]) || (i && line[i - 1] != ' '))
			continue;
		i++;
		uint32_t n = parse_decimal (line, length, &i);
		while (i < length && (line[i] == ' ' || line[i] == '='))
			i++;
		if (i + 2 < length && line[i] == '0' && line[i + 1] == 'x' && n < 32) {
			i += 2;
			report->registers[n] = parse_hex (line, length, &i);
			report->has_registers = 1;
		}
	}
}

/* "SRR0  = 0x0C000C18 safe|run_core2+0x6C" */
static void parse_crash_site (const char *line, uint32_t length, CrashReport *report)
{
	uint32_t i = 4;
	while (i < length && (line[i] == ' ' || line[i] == '='))
		i++;
	if (!starts_with (line + i, length - i, "0x"))
		return;
	i += 2;
	uint32_t address = parse_hex (line, length, &i);
	while (i < length && line[i] == ' ')
		i++;
	parse_frame (line + i, length - i, address, &report->crash);
	report->has_crash = 1;
	add_frame (report, &report->crash);
}

/* "--Proc15-Core2--------- OSContext 0x10507DA0 ----" */
static void parse_thread (const char *line, uint32_t length, CrashReport *report)
{
	uint32_t i = 6;
	report->process = parse_decimal (line, length, &i);
	if (starts_with (line + i, length - i, "-Core")) {
		i += 5;
		report->core = parse_decimal (line, length, &i);
	}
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

/* The kernel's line above the context: what kind of crash it is */
static void parse_cause (const char *text, const char *line, uint32_t length, CrashReport *report)
{
	report->kind = REPORT_CRASHED;
	copy (report->message, sizeof report->message, line, length);
	int32_t at = find_after (line, length, "invalid access of 0x");
	if (at >= 0) {
		uint32_t i = at;
		report->kind = REPORT_MEMORY;
		report->address = parse_hex (line, length, &i);
		return;
	}
	at = find_after (line, length, "Illegal instruction/operation at or around 0x");
	if (at >= 0) {
		uint32_t i = at;
		report->kind = REPORT_ILLEGAL;
		report->address = parse_hex (line, length, &i);
		return;
	}
	if (starts_with (line, length, "OSPanic")) {
		const char *previous;
		uint32_t previous_length;
		report->kind = REPORT_ABORT;
		report->message[0] = 0;
		if (line_before (text, line - text, &previous, &previous_length))
			copy (report->message, sizeof report->message, previous, previous_length);
	}
}

static int is_cause (const char *line, uint32_t length)
{
	if (starts_with (line, length, "OSPanic"))
		return 1;
	if (!starts_with (line, length, "Core") || length < 6 || !is_digit (line[4]))
		return 0;
	uint32_t i = 4;
	while (i < length && is_digit (line[i]))
		i++;
	return i < length && line[i] == ':';
}

static void parse_context (const char *text, uint32_t context, uint32_t end, CrashReport *report)
{
	const char *line;
	uint32_t n;
	if (line_before (text, context, &line, &n)) {
		const char *candidate = line;
		uint32_t candidate_length = n;
		/* The kernel can insert diagnostic banners between the cause and context. */
		for (uint32_t checked = 0; checked < 16; checked++) {
			if (starts_with (candidate, candidate_length, "--Proc")
				|| find_after (candidate, candidate_length, "COS encountered unrecoverable") >= 0)
				break;
			if (is_cause (candidate, candidate_length)) {
				line = candidate;
				n = candidate_length;
				break;
			}
			if (!line_before (text, candidate - text, &candidate, &candidate_length))
				break;
		}
		parse_cause (text, line, n, report);
	} else
		report->kind = REPORT_CRASHED;

	Lines lines = { text, end, context };
	int in_stack = 0, stack_frames = 0;
	while (next_line (&lines, &line, &n)) {
		if (starts_with (line, n, "--Proc")) {
			parse_thread (line, n, report);
		} else if (starts_with (line, n, "SRR0")) {
			parse_crash_site (line, n, report);
		} else if (line[0] == 'r' && n > 1 && is_digit (line[1])) {
			parse_registers (line, n, report);
		} else if (starts_with (line, n, "Address:")) {
			in_stack = 1;
		} else if (in_stack && starts_with (line, n, "0x")) {
			parse_stack_line (line, n, report, !stack_frames++);
		} else if (in_stack && !starts_with (line, n, "INFO")) {
			break;
		}
	}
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

static const char crash_marker[] = "COS encountered unrecoverable";

/* The start of the last line that is MCP's marker with an uptime in front, or -1 */
static int32_t find_marker_line (const char *text, uint32_t length)
{
	uint32_t before = length;
	for (;;) {
		int32_t at = find_last (text, length, crash_marker, before);
		if (at < 0)
			return -1;
		int32_t start = at;
		while (start > 0 && text[start - 1] != '\n' && text[start - 1] != '\r')
			start--;
		if (has_uptime (text + start, length - start))
			return start;
		before = at + sizeof crash_marker - 2;
	}
}

/* "00:01:03:314: ..." gives "00:01:03" */
static void parse_uptime (const char *line, CrashReport *report)
{
	copy (report->uptime, sizeof report->uptime, line, 8);
	for (int i = 0; i < 8; i++)
		if (report->uptime[i] == ';')
			report->uptime[i] = ':';
}

/* MCP prints "MCP: life time number of fatal errors - 286" a few seconds after the marker */
static void parse_crash_count (const char *text, uint32_t length, uint32_t from, CrashReport *report)
{
	static const char prefix[] = "MCP: life time number of fatal errors - ";
	for (uint32_t i = from; i < length; i++) {
		if (!starts_with (text + i, length - i, prefix))
			continue;
		uint32_t digits = i + sizeof prefix - 1, end = digits;
		while (end < length && is_digit (text[end]))
			end++;
		if (end > digits)
			copy (report->crash_count, sizeof report->crash_count, text + digits, end - digits);
	}
}

/* The program that crashed: SRR0's module, or the first module of the stack that is not a system library */
static void name_program (CrashReport *report)
{
	const char *module = "";
	if (report->has_crash && !report->crash.system)
		module = report->crash.module;
	else
		for (int i = 0; i < report->frame_count && !module[0]; i++)
			if (!report->frames[i].system)
				module = report->frames[i].module;
	if (same_text (module, "safe"))
		module = "safe.rpx";
	else if (same_text (module, "hbm"))
		module = "Home Menu";
	copy (report->program, sizeof report->program, module, string_length (module));
}

void parse_report (const char *text, uint32_t length, CrashReport *report)
{
	uint8_t *bytes = (uint8_t *) report;
	for (uint32_t i = 0; i < sizeof *report; i++)
		bytes[i] = 0;

	int32_t marker = find_marker_line (text, length);
	uint32_t end = marker >= 0 ? (uint32_t) marker : length;
	if (marker >= 0) {
		parse_uptime (text + marker, report);
		parse_crash_count (text, length, end, report);
	}
	int32_t context = find_last (text, length, "--Proc", end);
	if (context >= 0) {
		parse_context (text, context, end, report);
		name_program (report);
	} else {
		parse_raw (text, end, report);
	}
}
