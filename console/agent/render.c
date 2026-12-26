/* The crash screen in the toolkit's light theme (docs/design.md): a dotted pale backdrop, a cyan title
 * strip, what is known about the crash, then white panels for the stack trace and the registers. Integer
 * only and without library calls, since the IOS-MCP build links nothing: divisions are by constants,
 * or go through divide(). At -Os, GCC still calls __aeabi_idiv for some constant divisors (/7, /40 in a
 * loop), so the IOS-MCP link fails when one appears. Shapes are smoothed by testing 4x4 points per
 * pixel, in 1/8 pixel units. */
#include "render.h"
#include "demangle.h"

#define RGB(r, g, b) (((uint32_t) (r) << 24) | ((uint32_t) (g) << 16) | ((uint32_t) (b) << 8) | 0xff)

#define BACKGROUND_TOP RGB (0xf7, 0xfa, 0xfb)
#define BACKGROUND_BOTTOM RGB (0xea, 0xf1, 0xf3)
#define DOT RGB (0xcb, 0xdd, 0xe0)
#define STRIP_TOP RGB (0x58, 0xc5, 0xda)
#define STRIP_BOTTOM RGB (0x19, 0x9d, 0xbb)
#define SHADOW RGB (0x62, 0x76, 0x7d)
#define PANEL RGB (0xff, 0xff, 0xff)
#define BORDER RGB (0xd8, 0xe3, 0xe6)
#define HIGHLIGHT RGB (0xe4, 0xf6, 0xfb)
#define WHITE RGB (0xff, 0xff, 0xff)
#define TEXT RGB (0x34, 0x43, 0x4a)
#define MUTED RGB (0x69, 0x7b, 0x82)
#define HEADING RGB (0x00, 0x89, 0xaa)
#define VALUE RGB (0x8a, 0x59, 0x00)

/* Weights of blend() */
#define OPAQUE 256
/* The backdrop's dots and the drop shadows, out of OPAQUE */
#define DOT_OPACITY 128
#define SHADOW_OPACITY 20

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

/* weight runs from 0 (under) to OPAQUE (over) */
static uint32_t blend (uint32_t under, uint32_t over, uint32_t weight)
{
	if (weight >= OPAQUE)
		return over;
	uint32_t result = 0xff;
	for (int shift = 8; shift < 32; shift += 8) {
		uint32_t a = (under >> shift) & 0xff, b = (over >> shift) & 0xff;
		result |= ((a * (OPAQUE - weight) + b * weight) >> 8) << shift;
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

typedef struct {
	int32_t x0, y0, x1, y1;
} Box;

/* How many of a pixel's 16 points lie within r of (cx, cy), all in 1/8 pixel units. The squares fit 32 bits
 * because callers only pass pixels beside the circle. */
static uint32_t circle_coverage (int32_t x, int32_t y, int32_t cx, int32_t cy, int32_t r)
{
	uint32_t coverage = 0;
	for (int32_t sy = 1; sy < 8; sy += 2)
		for (int32_t sx = 1; sx < 8; sx += 2) {
			int32_t dx = x * 8 + sx - cx, dy = y * 8 + sy - cy;
			coverage += dx * dx + dy * dy <= r * r;
		}
	return coverage;
}

/* A box with corners of radius r, shaded from top at shade_top to bottom at its lower edge, and laid over
 * what is there at opacity. Rows from hidden_top to hidden_bottom are left out, for what is drawn over later. */
static void fill_box (const Canvas *canvas, Box box, int32_t r, int32_t shade_top, uint32_t top, uint32_t bottom,
		      uint32_t opacity, int32_t hidden_top, int32_t hidden_bottom)
{
	if (box.x1 <= box.x0 || box.y1 <= box.y0 || box.y1 <= shade_top)
		return;
	uint32_t step = divide (OPAQUE << 12, box.y1 - shade_top);
	int32_t x0 = box.x0 > 0 ? box.x0 : 0, x1 = box.x1 < (int32_t) canvas->width ? box.x1 : (int32_t) canvas->width;
	int32_t y0 = box.y0 > 0 ? box.y0 : 0, y1 = box.y1 < (int32_t) canvas->height ? box.y1 : (int32_t) canvas->height;
	for (int32_t y = y0; y < y1; y++) {
		if (y >= hidden_top && y < hidden_bottom)
			continue;
		uint32_t color = blend (top, bottom, y > shade_top ? ((y - shade_top) * step) >> 12 : 0);
		int corner_row = y < box.y0 + r || y >= box.y1 - r;
		int32_t cy = y < box.y0 + r ? box.y0 + r : box.y1 - r;
		uint32_t *row = canvas->pixels + y * canvas->pitch;
		if (!corner_row && opacity == OPAQUE) {
			for (int32_t x = x0; x < x1; x++)
				row[x] = color;
			continue;
		}
		for (int32_t x = x0; x < x1; x++) {
			uint32_t coverage = 16;
			if (corner_row && (x < box.x0 + r || x >= box.x1 - r)) {
				int32_t cx = x < box.x0 + r ? box.x0 + r : box.x1 - r;
				coverage = circle_coverage (x, y, cx * 8, cy * 8, r * 8);
			}
			if (coverage)
				row[x] = blend (row[x], color, (coverage * opacity) >> 4);
		}
	}
}

static void fill_plain (const Canvas *canvas, Box box, int32_t r, uint32_t color)
{
	fill_box (canvas, box, r, box.y0, color, color, OPAQUE, 0, 0);
}

/* A soft shadow below an opaque box to be drawn next, darkest just under its lower edge. The box covers the
 * shadow's rows between its corners. */
static void draw_shadow (const Canvas *canvas, Box box, int32_t r, int32_t depth)
{
	for (int32_t shift = 2; shift >= 0; shift--) {
		Box shadow = { box.x0, box.y0 + (depth >> shift), box.x1, box.y1 + (depth >> shift) };
		fill_box (canvas, shadow, r, shadow.y0, SHADOW, SHADOW, SHADOW_OPACITY, box.y0 + r, box.y1 - r);
	}
}

/* A white panel with its border and shadow */
static void draw_card (const Canvas *canvas, Box box, int32_t r)
{
	int32_t border = S (2) > 1 ? S (2) : 1;
	draw_shadow (canvas, box, r, S (4));
	fill_plain (canvas, box, r, BORDER);
	Box inside = { box.x0 + border, box.y0 + border, box.x1 - border, box.y1 - border };
	fill_plain (canvas, inside, r - border, PANEL);
}

/* The workspace: a pale gradient with offset rows of dots, as the toolkit's backdrop */
static void draw_backdrop (const Canvas *canvas)
{
	Box all = { 0, 0, canvas->width, canvas->height };
	fill_box (canvas, all, 0, 0, BACKGROUND_TOP, BACKGROUND_BOTTOM, OPAQUE, 0, 0);
	int32_t step = S (32) > 8 ? S (32) : 8, r = S (12) > 6 ? S (12) : 6;
	for (int32_t row = 0, y = step / 2; y < (int32_t) canvas->height; row++, y += step)
		for (int32_t x = (row & 1) ? step : step / 2; x < (int32_t) canvas->width; x += step) {
			int32_t px = x * 8 + 4, py = y * 8 + 4;
			for (int32_t yy = y - 1; yy <= y + 1; yy++) {
				if (yy < 0 || yy >= (int32_t) canvas->height)
					continue;
				uint32_t *line = canvas->pixels + yy * canvas->pitch;
				for (int32_t xx = x - 1; xx <= x + 1; xx++) {
					uint32_t coverage = xx < (int32_t) canvas->width ? circle_coverage (xx, yy, px, py, r) : 0;
					if (coverage)
						line[xx] = blend (line[xx], DOT, (coverage * DOT_OPACITY) >> 4);
				}
			}
		}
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
	uint32_t kept = length <= max_chars ? length : (max_chars > 3 ? max_chars - 3 : 0);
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

/* Spleen has no bold, so text is drawn twice, a pixel apart */
static void draw_bold (const Canvas *canvas, const Style *style, int32_t x, int32_t y, int32_t right,
		       const char *text, uint32_t color)
{
	draw_text (canvas, style, x, y, right - 1, text, color);
	draw_text (canvas, style, x + 1, y, right, text, color);
}

typedef struct {
	const Canvas *canvas;
	Style title, body;
	int32_t margin, padding, gap, radius;
} Layout;

/* Draws the panel and its bold heading, returns the y of the first line below the heading */
static int32_t draw_panel (const Layout *layout, Box box, const char *heading)
{
	const Canvas *canvas = layout->canvas;
	draw_card (canvas, box, layout->radius);
	int32_t x = box.x0 + layout->padding, y = box.y0 + layout->padding, right = box.x1 - layout->padding;
	draw_bold (canvas, &layout->body, x, y, right, heading, HEADING);
	return y + line_height (&layout->body) + layout->gap / 2;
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

static void draw_frame_row (const Layout *layout, Box box, int32_t y, const Frame *frame, int highlighted,
			    FrameColumns widths)
{
	const Canvas *canvas = layout->canvas;
	const Style *body = &layout->body;
	int32_t x = box.x0 + layout->padding;
	Line label, module;
	line_clear (&label);
	line_clear (&module);
	frame_label (&label, frame, widths.label);
	line_add_fitted (&module, frame->module, widths.module);
	if (highlighted)
		draw_string (canvas, body, x, y, ">", VALUE);
	draw_string (canvas, body, x + FRAME_GUTTER * glyph_width (body), y, label.data,
		     highlighted ? VALUE : (frame->system ? MUTED : TEXT));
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
	const Canvas *canvas = layout->canvas;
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
	/* The first program frame sits on a pale cyan band, as a selected row does in the toolkit. The band
	 * reaches into the rows around it, so it goes down before any text. */
	if (highlighted >= 0 && (uint32_t) highlighted < shown) {
		int32_t inset = layout->padding / 2, top = y + highlighted * line_height (body), pad = S (4);
		Box band = { box.x0 + inset, top - pad, box.x1 - inset, top + line_height (body) + pad };
		fill_plain (canvas, band, S (10), HIGHLIGHT);
	}
	FrameColumns widths = measure_frames (report, shown, columns_between (body, x, right));
	for (uint32_t i = 0; i < shown; i++)
		draw_frame_row (layout, box, y + i * line_height (body), &report->frames[i], (int) i == highlighted, widths);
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

/* The cyan strip across the top with the title, as the toolkit's header. Returns its lower edge. */
static int32_t draw_strip (const Layout *layout, const char *text)
{
	const Canvas *canvas = layout->canvas;
	const Style *title = &layout->title;
	int32_t radius = S (40), bottom = S (144), right = canvas->width - layout->margin;
	Box strip = { 0, -radius, canvas->width, bottom };
	draw_shadow (canvas, strip, radius, S (8));
	fill_box (canvas, strip, radius, 0, STRIP_TOP, STRIP_BOTTOM, OPAQUE, 0, 0);
	int32_t x = layout->margin, y = (bottom - (int32_t) line_height (title)) / 2;
	/* Scaled twice, the title is heavy enough already */
	if (title->scale > 1)
		draw_text (canvas, title, x, y, right, text, WHITE);
	else
		draw_bold (canvas, title, x, y, right, text, WHITE);
	return bottom;
}

/* What is known about the crash, below the strip. Returns the y below. */
static int32_t draw_summary (const Layout *layout, const CrashReport *report, int32_t top)
{
	const Canvas *canvas = layout->canvas;
	const Style *body = &layout->body;
	Line detail, facts;
	describe_detail (&detail, report);
	describe_facts (&facts, report);
	int has_place = report->has_crash && report->kind != REPORT_STOPPED;
	int program_frame = report->kind == REPORT_ABORT ? first_program_frame (report) : -1;
	const Frame *place = program_frame >= 0 ? &report->frames[program_frame] : &report->crash;
	int32_t x = layout->margin, right = canvas->width - layout->margin, y = top, line_gap = S (10);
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
	if (facts.length) {
		draw_text (canvas, body, x, y, right, facts.data, MUTED);
		y += line_height (body) + line_gap;
	}
	return y > top ? y - line_gap : top;
}

static Layout make_layout (const Canvas *canvas, const Fonts *fonts)
{
	Style large = { fonts->large, 16, 32, 2, 1 }, small = { fonts->small, 8, 16, 1, 1 };
	Layout layout = { canvas, large, small, S (60), S (28), S (24), S (24) };
	if (canvas->height >= 1000) {
		layout.title.scale = 2;
		layout.body = large;
	}
	return layout;
}

void draw_crash_screen (const Canvas *canvas, const Fonts *fonts, const CrashReport *report)
{
	Layout layout = make_layout (canvas, fonts);
	draw_backdrop (canvas);

	int32_t left = layout.margin, right = canvas->width - layout.margin;
	int32_t summary_top = draw_strip (&layout, title_text (report->kind)) + S (36);
	int32_t panels_top = draw_summary (&layout, report, summary_top) + S (36);
	int32_t panels_bottom = canvas->height - S (48);
	if (report->kind == REPORT_STOPPED) {
		Box box = { left, panels_top, right, panels_bottom };
		draw_raw (&layout, box, report);
		return;
	}
	int32_t registers_width = REGISTER_CHARS * glyph_width (&layout.body) + 2 * layout.padding;
	Box stack = { left, panels_top, right, panels_bottom };
	if (report->has_registers) {
		Box registers = { right - registers_width, panels_top, right, panels_bottom };
		stack.x1 = registers.x0 - layout.gap;
		draw_registers (&layout, registers, report);
	}
	draw_stack (&layout, stack, report);
}

/* The screen for a fault or panic in IOSU */

static const char *process_name (uint32_t process)
{
	static const char *const names[] = { "IOS-KERNEL", "IOS-MCP", "IOS-BSP", "IOS-CRYPTO", "IOS-USB",
					     "IOS-FS", "IOS-PAD", "IOS-NET", "IOS-ACP", "IOS-NSEC",
					     "IOS-AUXIL", "IOS-NIM-BOSS", "IOS-FPD", "IOS-TEST" };
	return process < sizeof names / sizeof names[0] ? names[process] : "Unknown process";
}

/* "IOS-FS thread 42 stopped", and an illegal instruction's address */
static void describe_fault (Line *line, const FaultReport *report)
{
	line_add (line, process_name (report->process));
	line_add (line, " thread ");
	line_add_decimal (line, report->thread);
	line_add (line, report->panicked ? " panicked" : " stopped");
	if (report->in_kernel)
		line_add (line, " in the kernel");
	if (report->illegal) {
		line_add (line, ": illegal instruction at ");
		line_add_address (line, report->instruction);
	}
}

static void describe_fault_facts (Line *line, const FaultReport *report)
{
	line_add (line, "pid ");
	line_add_decimal (line, report->process);
	if (report->agent_thread)
		line_add_fact (line, report->agent_thread);
	if (report->stopped > 1) {
		line_add (line, ", other stopped threads: ");
		line_add_decimal (line, report->stopped - 1);
	}
}

static const char fault_registers[FAULT_REGISTERS][4] = { "pc", "lr", "sp", "r0", "r1", "r2", "r3", "r4",
							  "r5", "r6", "r7", "r8", "r9", "r10", "r11", "r12" };
/* Width of "r12 0502038c" */
#define FAULT_REGISTER_CHARS 12

static void draw_fault_registers (const Layout *layout, Box box, const FaultReport *report)
{
	const Style *body = &layout->body;
	int32_t x = box.x0 + layout->padding, y = draw_panel (layout, box, "Registers");
	for (uint32_t i = 0; i < FAULT_REGISTERS; i++, y += line_height (body)) {
		Line value;
		line_clear (&value);
		line_add_hex (&value, report->registers[i], 8);
		draw_string (layout->canvas, body, x, y, fault_registers[i], MUTED);
		draw_string (layout->canvas, body, x + 4 * glyph_width (body), y, value.data, TEXT);
	}
}

/* Text over as many lines as it needs, returns the y below them */
static int32_t draw_wrapped (const Layout *layout, int32_t x, int32_t y, int32_t right, const char *text, uint32_t color)
{
	uint32_t columns = columns_between (&layout->body, x, right);
	while (*text && columns) {
		Line line;
		line_clear (&line);
		while (*text && line.length < columns)
			line_add_char (&line, *text++);
		draw_string (layout->canvas, &layout->body, x, y, line.data, color);
		y += line_height (&layout->body);
	}
	return y;
}

/* What the registers do not say, in lines of at most 80 characters to fit the GamePad */
static void draw_fault_notes (const Layout *layout, Box box, const FaultReport *report)
{
	const char *const notes[] = {
		report->panicked  ? "The thread called IOS_Panic, which a process does on purpose."
		: report->illegal ? "pc is just past the instruction."
				  : "IOSU did not record what kind of fault this was, or its address.",
		report->panicked  ? "The registers are from that call."
		: report->illegal ? ""
				  : "pc is past the instruction: 8 bytes after a bad data access, 4 after a bad jump.",
		report->in_kernel ? "It was in a system call, so the kernel's own data may be damaged now."
				  : "The running program was stopped. The rest of IOSU is still running.",
		report->no_buttons ? "IOS-BSP stopped, so hold POWER to turn the console off."
				   : "Press POWER to turn the console off, or EJECT to restart it.",
	};
	int32_t x = box.x0 + layout->padding, right = box.x1 - layout->padding;
	int32_t y = draw_panel (layout, box, "What happened");
	if (report->panicked) {
		const char *message = report->message[0] ? report->message : "No message";
		y = draw_wrapped (layout, x, y, right, message, VALUE) + layout->gap / 2;
	}
	for (uint32_t i = 0; i < sizeof notes / sizeof notes[0]; i++, y += line_height (&layout->body))
		draw_text (layout->canvas, &layout->body, x, y, right, notes[i], TEXT);
}

void draw_fault_screen (const Canvas *canvas, const Fonts *fonts, const FaultReport *report)
{
	Layout layout = make_layout (canvas, fonts);
	const Style *body = &layout.body;
	draw_backdrop (canvas);

	int32_t left = layout.margin, right = canvas->width - layout.margin;
	int32_t y = draw_strip (&layout, report->panicked ? "IOSU panic" : "IOSU fault") + S (36);
	Line line;
	line_clear (&line);
	describe_fault (&line, report);
	draw_text (canvas, body, left, y, right, line.data, VALUE);
	y += line_height (body) + S (10);
	line_clear (&line);
	describe_fault_facts (&line, report);
	draw_text (canvas, body, left, y, right, line.data, MUTED);
	y += line_height (body) + S (36);

	int32_t bottom = canvas->height - S (48);
	int32_t split = right - FAULT_REGISTER_CHARS * glyph_width (body) - 2 * layout.padding;
	draw_fault_notes (&layout, (Box) { left, y, split - layout.gap, bottom }, report);
	draw_fault_registers (&layout, (Box) { split, y, right, bottom }, report);
}

/* Adds the line to out and empties it, and returns out's new length */
static uint32_t flush_line (Line *line, char *out, uint32_t length)
{
	copy_bytes (out + length, line->data, line->length);
	length += line->length;
	line_clear (line);
	return length;
}

uint32_t write_fault_text (const FaultReport *report, char *out)
{
	uint32_t length = 0;
	Line line;
	line_clear (&line);
	/* The log before it may end inside a line */
	line_add (&line, report->panicked ? "\ncafe-debug: IOSU panic: " : "\ncafe-debug: IOSU fault: ");
	describe_fault (&line, report);
	line_add (&line, ", ");
	describe_fault_facts (&line, report);
	if (report->panicked) {
		length = flush_line (&line, out, length);
		line_add (&line, "\ncafe-debug: message: ");
		line_add (&line, report->message);
		length = flush_line (&line, out, length);
	}
	for (uint32_t i = 0; i < FAULT_REGISTERS; i++) {
		if (i & 3)
			line_add_char (&line, ' ');
		else
			line_add (&line, "\ncafe-debug: ");
		line_add (&line, fault_registers[i]);
		line_add_char (&line, ' ');
		line_add_hex (&line, report->registers[i], 8);
		if ((i & 3) == 3)
			length = flush_line (&line, out, length);
	}
	out[length++] = '\n';
	return length;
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
	uint32_t module_end = bar >= 0 ? (uint32_t) bar : (plus >= 0 ? (uint32_t) plus : length);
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
	if (marker >= 0)
		parse_uptime (text + marker, report);
	int32_t context = find_last (text, length, "--Proc", end);
	if (context >= 0) {
		parse_context (text, context, end, report);
		name_program (report);
	} else {
		parse_raw (text, end, report);
	}
}

/* The log screen shown over root's splash during a title switch */

#define LOG_BACKGROUND RGB (0x0e, 0x11, 0x13)
#define LOG_TEXT RGB (0xc9, 0xd1, 0xd4)
#define LOG_TIME RGB (0x5f, 0x73, 0x7a)
#define LOG_MAX_LINES 128
#define LOG_LINE_CAPACITY 256
#define UPTIME_CHARS 13

/* A syslog line ends at a line break, or where another entry's uptime starts without one */
static int next_log_line (Lines *lines, const char **line, uint32_t *length)
{
	while (lines->position < lines->length
	       && (lines->text[lines->position] == '\n' || lines->text[lines->position] == '\r'))
		lines->position++;
	if (lines->position >= lines->length)
		return 0;
	uint32_t start = lines->position++;
	while (lines->position < lines->length && lines->text[lines->position] != '\n'
	       && lines->text[lines->position] != '\r'
	       && !(has_uptime (lines->text + lines->position, lines->length - lines->position)
		    && !is_digit (lines->text[lines->position - 1])))
		lines->position++;
	*line = lines->text + start;
	*length = lines->position - start;
	return 1;
}

/* The screen's text rows, top to bottom: which kept line each shows, and which of its wrapped parts */
#define LOG_MAX_ROWS 68
#define NO_LINE 0xffff

typedef struct {
	uint16_t line, part;
} LogRow;

/* Writes one scanline of a text row: the background, and the glyphs' pixels of their row glyph_row */
static void draw_log_scanline (const Canvas *canvas, const Style *style, uint32_t *pixels, int32_t left,
			       const char *text, uint32_t count, uint32_t time, uint32_t glyph_row)
{
	uint32_t x = 0;
	for (; x < (uint32_t) left && x < canvas->width; x++)
		pixels[x] = LOG_BACKGROUND;
	for (uint32_t i = 0; i < count; i++) {
		const uint8_t *glyph = style->glyphs + ((text[i] >= 0x20 && text[i] <= 0x7e ? text[i] : '?') - 0x20) * style->height * style->row_bytes;
		uint32_t bits = glyph[glyph_row * style->row_bytes];
		uint32_t color = i < time ? LOG_TIME : LOG_TEXT;
		for (uint32_t column = 0; column < style->width; column++)
			for (uint32_t k = 0; k < style->scale && x < canvas->width; k++, x++)
				pixels[x] = bits & (1u << (style->width - 1 - column)) ? color : LOG_BACKGROUND;
	}
	for (; x < canvas->width; x++)
		pixels[x] = LOG_BACKGROUND;
}

/* Every pixel is written once, with its final value, from the top: the screen shows this buffer while it
 * is drawn, and clearing it first would flash */
void draw_log_screen (const Canvas *canvas, const Fonts *fonts, const char *text, uint32_t length)
{
	Style style = { fonts->small, 8, 16, 1, canvas->height >= 1000 ? 2 : 1 };
	int32_t margin = S (24);
	uint32_t columns = columns_between (&style, margin, canvas->width - margin);
	uint32_t height = line_height (&style);
	uint32_t rows = canvas->height > 2 * (uint32_t) margin ? divide (canvas->height - 2 * margin, height) : 0;
	if (rows > LOG_MAX_ROWS)
		rows = LOG_MAX_ROWS;

	/* The text may start inside a line: skip to the first complete one */
	Lines lines = { text, length, 0 };
	while (lines.position < length && text[lines.position] != '\n' && text[lines.position] != '\r')
		lines.position++;
	static const char *starts[LOG_MAX_LINES];
	static uint32_t lengths[LOG_MAX_LINES];
	uint32_t count = 0;
	const char *line;
	uint32_t n;
	while (next_log_line (&lines, &line, &n)) {
		starts[count % LOG_MAX_LINES] = line;
		lengths[count % LOG_MAX_LINES] = n;
		count++;
	}

	/* Newest line at the bottom, each wrapped into as many rows as it needs */
	static LogRow slots[LOG_MAX_ROWS];
	char clean[LOG_LINE_CAPACITY];
	uint32_t kept = count < LOG_MAX_LINES ? count : LOG_MAX_LINES;
	uint32_t free_rows = columns ? rows : 0;
	for (uint32_t i = 0; i < rows; i++)
		slots[i].line = NO_LINE;
	for (uint32_t i = 0; i < kept && free_rows; i++) {
		uint32_t index = (count - 1 - i) % LOG_MAX_LINES;
		copy (clean, sizeof clean, starts[index], lengths[index]);
		uint32_t total = string_length (clean);
		uint32_t parts = total ? divide (total + columns - 1, columns) : 1;
		for (uint32_t part = parts; part-- > 0 && free_rows;) {
			free_rows--;
			slots[free_rows] = (LogRow) { index, part };
		}
	}

	/* The rows sit at the bottom margin; the space above them is background */
	int32_t top = canvas->height - margin - rows * height;
	uint32_t cleaned = rows, total = 0;
	for (uint32_t y = 0; y < canvas->height; y++) {
		uint32_t *pixels = canvas->pixels + y * canvas->pitch;
		int32_t offset = (int32_t) y - top;
		uint32_t slot = offset >= 0 ? divide (offset, height) : rows;
		if (slot >= rows || slots[slot].line == NO_LINE) {
			for (uint32_t x = 0; x < canvas->width; x++)
				pixels[x] = LOG_BACKGROUND;
			continue;
		}
		const LogRow *row = &slots[slot];
		if (slot != cleaned) {
			copy (clean, sizeof clean, starts[row->line], lengths[row->line]);
			total = string_length (clean);
			cleaned = slot;
		}
		uint32_t first = row->part * columns;
		uint32_t shown = total > first ? total - first : 0;
		if (shown > columns)
			shown = columns;
		uint32_t time = has_uptime (clean, total) ? UPTIME_CHARS : 0;
		uint32_t glyph_row = divide (offset - slot * height, style.scale);
		draw_log_scanline (canvas, &style, pixels, margin, clean + first, shown, time > first ? time - first : 0,
				   glyph_row);
	}
}
